//! Chat-centred search results and a bounded, read-only note preview.
use crate::{
    sessions::Session,
    theme::Theme,
    workspace::{Entry, Popup, Target},
};
use crossterm::event::{KeyCode, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    widgets::{Block, Clear, Paragraph, Row, Table, TableState, Wrap},
};
use std::{collections::HashMap, fs::File, io::Read, path::PathBuf};

#[derive(Clone)]
pub struct ChatRow {
    pub id: String,
    pub project: PathBuf,
    pub title: String,
    pub flow: Option<String>,
    pub note: Option<PathBuf>,
    pub hits: usize,
    pub summary: String,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    Query,
    Scope,
    Results,
    Preview,
}
pub struct Preview {
    title: String,
    text: String,
    scroll: u16,
}
#[derive(Default)]
pub struct State {
    pub all: bool,
    pub group: Option<(PathBuf, String)>,
    pub focus: Focus,
    pub catalog: Vec<ChatRow>,
    pub rows: Vec<ChatRow>,
    pub preview: Option<Preview>,
    table: TableState,
}
#[derive(Clone, Copy, Default)]
pub struct HitBoxes {
    query: Rect,
    scope: Rect,
    rows: Rect,
    preview: Option<Rect>,
    offset: usize,
}
fn clean(text: &str, count: usize) -> String {
    text.chars()
        .take(count)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
impl State {
    pub fn catalog(
        sessions: &[Session],
        titles: impl Fn(&str) -> String,
        notes: Vec<(String, PathBuf)>,
    ) -> Vec<ChatRow> {
        let notes: HashMap<_, _> = notes.into_iter().collect();
        sessions
            .iter()
            .map(|s| ChatRow {
                id: s.id.clone(),
                project: s.project_path.clone(),
                flow: s.flow.clone(),
                title: clean(&titles(&s.id), usize::MAX),
                note: notes.get(&s.id).cloned(),
                hits: 0,
                summary: String::new(),
            })
            .collect()
    }
    pub fn titles(&mut self, query: &str) {
        if let Some((project, slug)) = &self.group {
            self.catalog
                .retain(|r| r.project == *project && r.flow.as_ref() == Some(slug));
        }

        let query = query.trim().to_lowercase();
        self.rows = self
            .catalog
            .iter()
            .filter(|r| r.title.to_lowercase().contains(&query))
            .cloned()
            .collect();
        self.table = TableState::default();
    }
    pub fn merge(&mut self, entries: Vec<Entry>, query: &str) {
        let mut hits: HashMap<String, (usize, String)> = HashMap::new();
        for entry in entries {
            if let Target::Search { id, text, note, .. } = entry.target {
                let hit = hits.entry(id).or_default();
                hit.0 += 1;
                if hit.1.is_empty() {
                    let line = text
                        .lines()
                        .find(|line| line.to_lowercase().contains(&query.to_lowercase()))
                        .unwrap_or(&text);
                    hit.1 = format!(
                        "{} · {}",
                        if note.is_some() {
                            "Заметка"
                        } else {
                            "Сообщение"
                        },
                        clean(line, 180)
                    );
                }
            }
        }
        let query = query.trim().to_lowercase();
        self.rows = self
            .catalog
            .iter()
            .filter_map(|row| {
                let hit = hits.get(&row.id);
                if !row.title.to_lowercase().contains(&query) && hit.is_none() {
                    return None;
                }
                let mut row = row.clone();
                if let Some((count, summary)) = hit {
                    row.hits = *count;
                    row.summary = summary.clone();
                }
                Some(row)
            })
            .collect();
    }
    pub fn close_preview(&mut self) -> bool {
        if self.preview.take().is_some() {
            self.focus = Focus::Results;
            true
        } else {
            false
        }
    }
    fn preview_note(&mut self, selected: usize) {
        let Some(row) = self.rows.get(selected) else {
            return;
        };
        let Some(path) = &row.note else {
            return;
        };
        let text = (|| {
            let mut bytes = Vec::new();
            File::open(path)?
                .take(256 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            let limited = bytes.len() > 256 * 1024;
            bytes.truncate(256 * 1024);
            let mut text: String = String::from_utf8_lossy(&bytes)
                .chars()
                .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
                .collect();
            if limited {
                text.push_str("\n\n… Показаны первые 256 KiB заметки");
            }
            Ok::<_, std::io::Error>(text)
        })()
        .unwrap_or_else(|e| format!("Не удалось прочитать заметку: {e}"));
        self.preview = Some(Preview {
            title: row.title.clone(),
            text,
            scroll: 0,
        });
        self.focus = Focus::Preview;
    }
}
pub fn publish(popup: &mut Popup) {
    if let Some(state) = &popup.search {
        popup.entries = state
            .rows
            .iter()
            .map(|r| Entry {
                label: r.title.clone(),
                target: Target::Chat(r.id.clone(), r.project.clone()),
            })
            .collect();
        popup.selected = popup.selected.min(popup.entries.len().saturating_sub(1));
    }
}
pub fn key(popup: &mut Popup, key: KeyCode) -> Option<Target> {
    let mut state = popup.search.take()?;
    let count = state.rows.len();
    let action = match key {
        KeyCode::Enter => popup.entries.get(popup.selected).map(|e| e.target.clone()),
        KeyCode::Tab | KeyCode::BackTab => {
            state.focus = match state.focus {
                Focus::Query => Focus::Scope,
                Focus::Scope => Focus::Results,
                Focus::Results if state.preview.is_some() => Focus::Preview,
                _ => Focus::Query,
            };
            None
        }
        KeyCode::Char(' ') if state.focus == Focus::Scope => {
            state.all = !state.all;
            state.preview = None;
            None
        }
        KeyCode::Char('n' | 'N' | 'т' | 'Т') if state.focus == Focus::Results => {
            if state
                .rows
                .get(popup.selected)
                .is_some_and(|row| row.note.is_none())
            {
                popup.hint = "У этого чата нет заметки".into();
            }
            state.preview_note(popup.selected);
            None
        }
        KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown
            if state.focus == Focus::Preview =>
        {
            if let Some(preview) = &mut state.preview {
                let amount = if matches!(key, KeyCode::PageUp | KeyCode::PageDown) {
                    10
                } else {
                    1
                };
                if matches!(key, KeyCode::Up | KeyCode::PageUp) {
                    preview.scroll = preview.scroll.saturating_sub(amount);
                } else {
                    preview.scroll = preview.scroll.saturating_add(amount);
                }
            }
            None
        }
        KeyCode::Down | KeyCode::PageDown => {
            state.focus = Focus::Results;
            popup.selected = popup
                .selected
                .saturating_add(if key == KeyCode::PageDown { 10 } else { 1 })
                .min(count.saturating_sub(1));
            None
        }
        KeyCode::Up | KeyCode::PageUp => {
            state.focus = Focus::Results;
            popup.selected =
                popup
                    .selected
                    .saturating_sub(if key == KeyCode::PageUp { 10 } else { 1 });
            None
        }
        KeyCode::Backspace if state.focus != Focus::Preview => {
            state.focus = Focus::Query;
            popup.query.pop();
            popup.selected = 0;
            state.preview = None;
            None
        }
        KeyCode::Char(c) if !c.is_control() && state.focus != Focus::Preview => {
            state.focus = Focus::Query;
            popup.query.push(c);
            popup.selected = 0;
            state.preview = None;
            None
        }
        _ => None,
    };
    popup.search = Some(state);
    action
}
pub fn mouse(popup: &mut Popup, boxes: HitBoxes, mouse: MouseEvent) -> Option<Target> {
    let point = (mouse.column, mouse.row).into();
    if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
        if boxes.scope.contains(point) {
            if let Some(state) = &mut popup.search {
                state.all = !state.all;
                state.focus = Focus::Scope;
                state.preview = None;
            }
        } else if boxes.query.contains(point) {
            if let Some(state) = &mut popup.search {
                state.focus = Focus::Query;
            }
        } else if boxes.rows.contains(point) {
            let index = boxes.offset + usize::from(mouse.row - boxes.rows.y);
            if index < popup.entries.len() {
                popup.selected = index;
                if let Some(state) = &mut popup.search {
                    state.focus = Focus::Results;
                }
                return None;
            }
        } else if boxes.preview.is_some_and(|r| r.contains(point))
            && let Some(state) = &mut popup.search
        {
            state.focus = Focus::Preview;
        }
    }
    if matches!(
        mouse.kind,
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
    ) {
        if let Some(state) = &mut popup.search {
            state.focus = if boxes.preview.is_some_and(|r| r.contains(point)) {
                Focus::Preview
            } else {
                Focus::Results
            };
        }
        return key(
            popup,
            if mouse.kind == MouseEventKind::ScrollDown {
                KeyCode::Down
            } else {
                KeyCode::Up
            },
        );
    }
    None
}
pub fn render(frame: &mut Frame, popup: &mut Popup, area: Rect, theme: Theme) -> HitBoxes {
    frame.render_widget(Clear, area);
    if area.width < 24 || area.height < 9 {
        frame.render_widget(
            Paragraph::new("Поиск: увеличьте окно терминала · Esc закрыть")
                .wrap(Wrap { trim: false }),
            area,
        );
        return HitBoxes::default();
    }
    let outer = Block::bordered()
        .title("Поиск чатов")
        .border_style(theme.focused_border(true));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);
    let parts = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(2),
    ])
    .split(inner);
    let Some(state) = &mut popup.search else {
        return HitBoxes::default();
    };
    let query_style = theme.focused_title(state.focus == Focus::Query);
    let query = format!(
        "{}{}: {}",
        state
            .group
            .as_ref()
            .map(|(_, slug)| format!("[{slug}] "))
            .unwrap_or_default(),
        if state.all {
            "Запрос"
        } else {
            "Название"
        },
        clean(&popup.query, 1000)
    );
    let query_width = ratatui::text::Line::from(query.as_str()).width();
    frame.render_widget(
        Paragraph::new(query)
            .scroll((
                0,
                query_width
                    .saturating_sub(usize::from(parts[0].width))
                    .min(usize::from(u16::MAX)) as u16,
            ))
            .style(query_style),
        parts[0],
    );
    let scope = format!(
        "[{}] По всему содержимому · сообщения и заметки",
        if state.all { "✓" } else { " " }
    );
    frame.render_widget(
        Paragraph::new(scope).style(theme.focused_title(state.focus == Focus::Scope)),
        parts[1],
    );
    let body = if state.preview.is_some() {
        Layout::default()
            .direction(if parts[2].width >= 100 {
                Direction::Horizontal
            } else {
                Direction::Vertical
            })
            .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
            .split(parts[2])
            .to_vec()
    } else {
        vec![parts[2]]
    };
    let table_area = body[0];
    let wide = table_area.width >= 75;
    let medium = table_area.width >= 40;
    let headers: Vec<&str> = if wide {
        vec!["Проект", "Чат", "Совп.", "✎", "Где найдено"]
    } else if medium {
        vec!["Проект", "Чат", "✎"]
    } else {
        vec!["Чат", "✎"]
    };
    let widths: Vec<Constraint> = if wide {
        vec![
            Constraint::Percentage(16),
            Constraint::Percentage(34),
            Constraint::Length(5),
            Constraint::Length(2),
            Constraint::Min(0),
        ]
    } else if medium {
        vec![
            Constraint::Percentage(25),
            Constraint::Min(0),
            Constraint::Length(2),
        ]
    } else {
        vec![Constraint::Min(0), Constraint::Length(2)]
    };
    let rows = state.rows.iter().map(|r| {
        let project = crate::ui::project_name(&r.project);
        let title = r
            .flow
            .as_ref()
            .map_or_else(|| r.title.clone(), |slug| format!("{} · {slug}", r.title));
        let note = if r.note.is_some() { "✎" } else { "—" }.to_owned();
        let cells = if wide {
            vec![
                clean(&project, 120),
                title,
                if r.hits == 0 {
                    "—".into()
                } else {
                    // The search stops counting a chat at the limit.
                    let more = r.hits >= crate::search::MAX_HITS;
                    format!("{}{}", r.hits, if more { "+" } else { "" })
                },
                note,
                r.summary.clone(),
            ]
        } else if medium {
            vec![clean(&project, 120), title, note]
        } else {
            vec![title, note]
        };
        Row::new(cells)
    });
    state
        .table
        .select((!state.rows.is_empty()).then_some(popup.selected));
    let table = Table::new(rows, widths)
        .header(Row::new(headers).style(theme.panel_title()))
        .column_spacing(1)
        .row_highlight_style(theme.selected_row());
    frame.render_stateful_widget(table, table_area, &mut state.table);
    if state.rows.is_empty() {
        frame.render_widget(
            Paragraph::new(if popup.hint.starts_with("Поиск…") {
                "Поиск…"
            } else {
                "Чаты не найдены"
            }),
            Rect {
                y: table_area.y.saturating_add(1),
                height: table_area.height.saturating_sub(1),
                ..table_area
            },
        );
    }
    let preview_area = body.get(1).copied();
    if let Some(preview) = &mut state.preview
        && let Some(area) = preview_area
    {
        let block = Block::bordered()
            .title(format!(
                "✎ {} · сохранённая заметка",
                clean(&preview.title, 80)
            ))
            .border_style(theme.focused_border(state.focus == Focus::Preview));
        let width = usize::from(block.inner(area).width.max(1));
        let lines: usize = preview
            .text
            .lines()
            .map(|l| l.chars().count().max(1).div_ceil(width))
            .sum();
        preview.scroll = preview.scroll.min(
            lines
                .saturating_sub(usize::from(block.inner(area).height))
                .min(usize::from(u16::MAX)) as u16,
        );
        frame.render_widget(
            Paragraph::new(preview.text.as_str())
                .wrap(Wrap { trim: false })
                .scroll((preview.scroll, 0))
                .block(block),
            area,
        );
    }
    frame.render_widget(
        Paragraph::new(format!(
            "{} чатов · {}фокус: {} · {}",
            state.rows.len(),
            state
                .rows
                .get(popup.selected)
                .and_then(|row| row.flow.as_ref())
                .map(|slug| format!("{slug} · "))
                .unwrap_or_default(),
            match state.focus {
                Focus::Query => "запрос",
                Focus::Scope => "галка",
                Focus::Results => "таблица",
                Focus::Preview => "заметка",
            },
            popup.hint
        )),
        parts[3],
    );
    frame.render_widget(
        Paragraph::new(
            "Enter диалог · Т/N заметка · Esc назад\nTab фокус · Space галка · Alt+Space z-flow",
        ),
        parts[4],
    );
    HitBoxes {
        query: parts[0],
        scope: parts[1],
        rows: Rect {
            y: table_area.y.saturating_add(1),
            height: table_area.height.saturating_sub(1),
            ..table_area
        },
        preview: preview_area,
        offset: state.table.offset(),
    }
}

#[test]
fn flow_group_is_project_local() {
    let mut state = State {
        group: Some(("/one".into(), "task".into())),
        catalog: ["/one", "/two", "/one"]
            .into_iter()
            .enumerate()
            .map(|(i, path)| ChatRow {
                id: i.to_string(),
                project: path.into(),
                title: String::new(),
                flow: Some("task".into()),
                note: None,
                hits: 0,
                summary: String::new(),
            })
            .collect(),
        ..State::default()
    };
    state.titles("");
    assert_eq!(
        state.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["0", "2"]
    );
}
