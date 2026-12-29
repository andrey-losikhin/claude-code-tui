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
    style::{Modifier, Style},
    text::{Line, Span},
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
    pub places: Vec<Place>,
}
/// Where a hit is stored.
#[derive(Clone)]
pub struct Place {
    path: PathBuf,
    offset: u64,
    note: bool,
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
    /// Set when the preview shows a hit instead of a whole note.
    hit: Option<Hit>,
}
struct Hit {
    /// Number of the hit among the hits of the chat.
    index: usize,
    /// Position in the text to scroll to on the next frame, in characters.
    target: Option<usize>,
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
                places: Vec::new(),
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
        let mut hits: HashMap<String, (Vec<Place>, String)> = HashMap::new();
        for entry in entries {
            if let Target::Search {
                id,
                text,
                note,
                path,
                offset,
                ..
            } = entry.target
            {
                let hit = hits.entry(id).or_default();
                hit.0.push(Place {
                    path,
                    offset,
                    note: note.is_some(),
                });
                if hit.1.is_empty() {
                    let line = text
                        .lines()
                        .find(|line| line.to_lowercase().contains(&query.to_lowercase()))
                        .unwrap_or(&text);
                    hit.1 = format!(
                        "{} · {}",
                        if note.is_some() {
                            tr!("Заметка", "Note")
                        } else {
                            tr!("Сообщение", "Message")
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
                if let Some((places, summary)) = hit {
                    row.hits = places.len();
                    row.places = places.clone();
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
                text.push_str(tr!(
                    "\n\n… Показаны первые 256 KiB заметки",
                    "\n\n… Only the first 256 KiB of the note are shown"
                ));
            }
            Ok::<_, std::io::Error>(text)
        })()
        .unwrap_or_else(|e| {
            trf!(
                "Не удалось прочитать заметку: {e}",
                "Could not read the note: {e}"
            )
        });
        self.preview = Some(Preview {
            title: row.title.clone(),
            text,
            scroll: 0,
            hit: None,
        });
        self.focus = Focus::Preview;
    }
    /// Shows a hit of the chat with the messages around it.
    fn preview_hit(&mut self, selected: usize, index: usize, query: &str) -> bool {
        let Some((row, place)) = self
            .rows
            .get(selected)
            .and_then(|row| Some((row, row.places.get(index)?)))
        else {
            return false;
        };
        let context = crate::search::context(&place.path, place.offset, place.note, query)
            .unwrap_or_else(|error| crate::search::Context {
                text: trf!(
                    "Не удалось прочитать совпадение: {error}",
                    "Could not read the match: {error}"
                ),
                hit: 0,
            });
        self.preview = Some(Preview {
            title: row.title.clone(),
            text: context.text,
            scroll: 0,
            hit: Some(Hit {
                index,
                target: Some(context.hit),
            }),
        });
        true
    }
    /// Keeps an open preview of hits on the selected row.
    fn follow(&mut self, selected: usize, query: &str) {
        if self.preview.as_ref().is_some_and(|p| p.hit.is_some())
            && !self.preview_hit(selected, 0, query)
        {
            self.preview = None;
        }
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
    // Letters type the query everywhere except the preview.
    let key = match state.focus {
        Focus::Preview => crate::commands::vim_arrow(key).unwrap_or(key),
        _ => key,
    };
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
                popup.hint = tr!("У этого чата нет заметки", "This chat has no note").into();
            }
            state.preview_note(popup.selected);
            None
        }
        KeyCode::Left | KeyCode::Right
            if matches!(state.focus, Focus::Results | Focus::Preview) =>
        {
            let shown = state
                .preview
                .as_ref()
                .and_then(|preview| preview.hit.as_ref())
                .map(|hit| hit.index);
            let index = match (shown, key) {
                (None, KeyCode::Right) => Some(0),
                (Some(index), KeyCode::Right) => Some(index + 1),
                (Some(index), _) => index.checked_sub(1),
                (None, _) => None,
            };
            if let Some(index) = index {
                let opened = state.preview_hit(popup.selected, index, &popup.query);
                if !opened && shown.is_none() {
                    popup.hint = tr!(
                        "Нет совпадений в тексте: включите галку и введите запрос",
                        "No matches in the text: tick the box and type a query"
                    )
                    .into();
                }
            }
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
            state.follow(popup.selected, &popup.query);
            None
        }
        KeyCode::Up | KeyCode::PageUp => {
            state.focus = Focus::Results;
            popup.selected =
                popup
                    .selected
                    .saturating_sub(if key == KeyCode::PageUp { 10 } else { 1 });
            state.follow(popup.selected, &popup.query);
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
/// Ctrl+h/j/k/l is an arrow in search. In the query Ctrl+H stays free: some terminals
/// send it for Backspace.
pub fn control_key(popup: &mut Popup, code: KeyCode) -> Option<Target> {
    let arrow = crate::commands::vim_arrow(code)?;
    let browsing = popup
        .search
        .as_ref()
        .is_some_and(|state| matches!(state.focus, Focus::Results | Focus::Preview));
    if browsing || matches!(arrow, KeyCode::Up | KeyCode::Down) {
        return key(popup, arrow);
    }
    None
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
                    state.follow(index, &popup.query);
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
/// Wraps the text by cells and marks every match. Also returns the row of the position.
fn marked_rows(text: &str, query: &str, width: usize, at: usize) -> (Vec<Line<'static>>, usize) {
    let text: Vec<char> = text.chars().collect();
    let query: Vec<char> = query.to_lowercase().chars().collect();
    let mut marked = vec![false; text.len()];
    let mut index = 0;
    while index < text.len() {
        let size = crate::search::matches_at(&text, index, &query).unwrap_or(0);
        marked[index..index + size].fill(true);
        index += size.max(1);
    }
    let line = |from: usize, to: usize| {
        let mut spans: Vec<Span> = Vec::new();
        let mut start = from;
        for end in from + 1..=to {
            if end == to || marked[end] != marked[start] {
                let part: String = text[start..end].iter().collect();
                spans.push(if marked[start] {
                    Span::styled(part, Style::default().add_modifier(Modifier::REVERSED))
                } else {
                    Span::raw(part)
                });
                start = end;
            }
        }
        Line::from(spans)
    };
    let (mut rows, mut row_of_hit) = (Vec::new(), 0);
    let (mut start, mut space, mut used) = (0, None, 0);
    let mut index = 0;
    while index <= text.len() {
        if index == at {
            row_of_hit = rows.len();
        }
        let Some(c) = text.get(index).filter(|c| **c != '\n') else {
            rows.push(line(start, index));
            index += 1;
            (start, space, used) = (index, None, 0);
            continue;
        };
        let cells = Span::raw(c.to_string()).width();
        if used + cells > width && index > start {
            // Break after the last space, or inside a word longer than the row.
            let end = space.map_or(index, |space| space + 1);
            rows.push(line(start, end));
            (start, space, used, index) = (end, None, 0, end);
            continue;
        }
        if *c == ' ' {
            space = Some(index);
        }
        used += cells;
        index += 1;
    }
    (rows, row_of_hit)
}

pub fn render(frame: &mut Frame, popup: &mut Popup, area: Rect, theme: Theme) -> HitBoxes {
    frame.render_widget(Clear, area);
    if area.width < 24 || area.height < 9 {
        frame.render_widget(
            Paragraph::new(tr!(
                "Поиск: увеличьте окно терминала · Esc закрыть",
                "Search: enlarge the terminal window · Esc close"
            ))
            .wrap(Wrap { trim: false }),
            area,
        );
        return HitBoxes::default();
    }
    let outer = Block::bordered()
        .title(tr!("Поиск чатов", "Chat search"))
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
            tr!("Запрос", "Query")
        } else {
            tr!("Название", "Title")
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
    let scope = trf!(
        "[{}] По всему содержимому · сообщения и заметки",
        "[{}] Full content · messages and notes",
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
        vec![
            tr!("Проект", "Project"),
            tr!("Чат", "Chat"),
            tr!("Совп.", "Hits"),
            "✎",
            tr!("Где найдено", "Found in"),
        ]
    } else if medium {
        vec![tr!("Проект", "Project"), tr!("Чат", "Chat"), "✎"]
    } else {
        vec![tr!("Чат", "Chat"), "✎"]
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
            Paragraph::new(if popup.hint.starts_with(tr!("Поиск…", "Searching…")) {
                tr!("Поиск…", "Searching…")
            } else {
                tr!("Чаты не найдены", "No chats found")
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
        let title = clean(&preview.title, 80);
        let block = Block::bordered()
            .title(match &preview.hit {
                Some(hit) => trf!(
                    "{title} · совпадение {} из {} · ←/→",
                    "{title} · match {} of {} · ←/→",
                    hit.index + 1,
                    state
                        .rows
                        .get(popup.selected)
                        .map_or(0, |row| row.places.len())
                ),
                None => trf!("✎ {title} · сохранённая заметка", "✎ {title} · saved note"),
            })
            .border_style(theme.focused_border(state.focus == Focus::Preview));
        let width = usize::from(block.inner(area).width.max(1));
        let height = usize::from(block.inner(area).height);
        let marked = preview.hit.as_mut().map(|hit| {
            let target = hit.target.take();
            let (rows, row) = marked_rows(
                &preview.text,
                popup.query.trim(),
                width,
                target.unwrap_or(usize::MAX),
            );
            if target.is_some() {
                preview.scroll = row.saturating_sub(height / 3).min(usize::from(u16::MAX)) as u16;
            }
            rows
        });
        let lines: usize = marked.as_ref().map_or_else(
            || {
                preview
                    .text
                    .lines()
                    .map(|l| l.chars().count().max(1).div_ceil(width))
                    .sum()
            },
            Vec::len,
        );
        preview.scroll = preview
            .scroll
            .min(lines.saturating_sub(height).min(usize::from(u16::MAX)) as u16);
        let paragraph = match marked {
            Some(rows) => Paragraph::new(rows),
            None => Paragraph::new(preview.text.as_str()).wrap(Wrap { trim: false }),
        };
        frame.render_widget(paragraph.scroll((preview.scroll, 0)).block(block), area);
    }
    frame.render_widget(
        Paragraph::new(trf!(
            "{} чатов · {}фокус: {} · {}",
            "Chats: {} · {}focus: {} · {}",
            state.rows.len(),
            state
                .rows
                .get(popup.selected)
                .and_then(|row| row.flow.as_ref())
                .map(|slug| format!("{slug} · "))
                .unwrap_or_default(),
            match state.focus {
                Focus::Query => tr!("запрос", "query"),
                Focus::Scope => tr!("галка", "checkbox"),
                Focus::Results => tr!("таблица", "results"),
                Focus::Preview => tr!("просмотр", "preview"),
            },
            popup.hint
        )),
        parts[3],
    );
    frame.render_widget(
        Paragraph::new(
            tr!("Enter диалог · → совпадения · Т/N заметка · Esc назад\nTab фокус · Space галка · Alt+Space z-flow", "Enter dialogue · → matches · N note · Esc back\nTab focus · Space checkbox · Alt+Space z-flow"),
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
fn marked_rows_wrap_exactly_and_find_the_hit() {
    let text = "один два три\n\nдлинноеслово два";
    let at = text.chars().count() - 3;
    let (rows, hit) = marked_rows(text, "ДВА", 9, at);
    let plain: Vec<String> = rows.iter().map(|row| row.to_string()).collect();
    assert_eq!(plain, ["один два ", "три", "", "длинноесл", "ово два"]);
    assert_eq!(hit, 4);
    assert_eq!(rows[4].spans.len(), 2);
    assert!(rows.iter().all(|row| row.width() <= 9));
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
                places: Vec::new(),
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

#[test]
fn control_letters_move_and_plain_letters_type() {
    let mut popup = Popup::new(crate::workspace::Kind::Search, Vec::new());
    let focus = |popup: &Popup| popup.search.as_ref().unwrap().focus;
    popup.key(KeyCode::Char('j'));
    assert_eq!(popup.query, "j");
    // Ctrl+H in the query is not an arrow.
    control_key(&mut popup, KeyCode::Char('h'));
    assert!(focus(&popup) == Focus::Query);
    control_key(&mut popup, KeyCode::Char('о'));
    assert!(focus(&popup) == Focus::Results);
    popup.search.as_mut().unwrap().preview = Some(Preview {
        title: String::new(),
        text: String::new(),
        scroll: 0,
        hit: None,
    });
    popup.search.as_mut().unwrap().focus = Focus::Preview;
    popup.key(KeyCode::Char('j'));
    popup.key(KeyCode::Char('j'));
    popup.key(KeyCode::Char('л'));
    let state = popup.search.as_ref().unwrap();
    assert_eq!(state.preview.as_ref().unwrap().scroll, 1);
    assert_eq!(popup.query, "j");
}
