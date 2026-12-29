use crate::{
    app::{App, FocusPanel},
    open_chats::Row,
    pty::PtyManager,
    theme::Theme,
};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Layout},
    widgets::{Block, List, ListState, Paragraph},
};

pub struct Panel {
    id: String,
    message: String,
    pending_g: bool,
    full_width: bool,
}

impl Panel {
    pub fn rebind(&mut self, old: &str, new: &str) {
        if self.id == old {
            self.id = new.into();
        }
    }

    pub fn open(chats: &PtyManager) -> Option<Self> {
        let id = chats
            .active_id()
            .map(str::to_owned)
            .or_else(|| chats.running_ids().into_iter().next())?;
        Some(Self {
            id,
            message: String::new(),
            pending_g: false,
            full_width: false,
        })
    }

    // Previewing never switches the active PTY or its notes.
    pub fn key(
        &mut self,
        key: KeyEvent,
        chats: &mut PtyManager,
        tools: &PtyManager,
        app: &mut App,
    ) -> bool {
        if key.kind == KeyEventKind::Release {
            return false;
        }
        let pending_g = std::mem::take(&mut self.pending_g);
        let code = match key.code {
            KeyCode::Char(c)
                if App::shortcut_character(c) == 'g'
                    && (key.modifiers == KeyModifiers::SHIFT
                        || (key.modifiers.is_empty() && c.is_uppercase())) =>
            {
                KeyCode::End
            }
            KeyCode::Char(c) if key.modifiers == KeyModifiers::CONTROL => {
                match App::shortcut_character(c) {
                    'd' => KeyCode::PageDown,
                    'u' => KeyCode::PageUp,
                    _ => return false,
                }
            }
            _ if !key.modifiers.is_empty() => return false,
            KeyCode::Char(c) => KeyCode::Char(App::shortcut_character(c)),
            other => other,
        };
        if matches!(code, KeyCode::Esc | KeyCode::Char('q' | 'h')) {
            return true;
        }
        if code == KeyCode::Char(' ') {
            if key.kind == KeyEventKind::Press {
                self.full_width = !self.full_width;
            }
            return false;
        }
        if code == KeyCode::Char('g') && !pending_g {
            self.pending_g = true;
            return false;
        }
        let ids = chats.running_ids();
        if ids.is_empty() {
            return true;
        }
        let current = ids.iter().position(|id| id == &self.id);
        let last = ids.len() - 1;
        self.message.clear();
        let next = match code {
            KeyCode::Down | KeyCode::Char('j') => current.map_or(0, |i| (i + 1) % ids.len()),
            KeyCode::Up | KeyCode::Char('k') => current.map_or(last, |i| (i + last) % ids.len()),
            KeyCode::Home | KeyCode::Char('g') => 0,
            KeyCode::End => last,
            KeyCode::PageUp | KeyCode::Char('u') => current.unwrap_or(0).saturating_sub(10),
            KeyCode::PageDown | KeyCode::Char('d') => (current.unwrap_or(0) + 10).min(last),
            KeyCode::Enter | KeyCode::Char('l') if current.is_some() => {
                chats.select_active(Some(&self.id));
                app.select_session_id(chats.active_id(), chats.active_project_path());
                app.focused_panel = FocusPanel::Dialogue;
                return true;
            }
            KeyCode::Char('x') | KeyCode::Delete if key.kind == KeyEventKind::Press => {
                let Some(i) = current else { return false };
                if tools.is_running(&self.id) {
                    self.message = tr!(
                        "Закройте проект через Alt+P и :qa",
                        "Close the project with Alt+P and :qa"
                    )
                    .into();
                    return false;
                }
                let active = chats.active_id() == Some(&self.id);
                if let Err(e) = chats.close_id(&self.id) {
                    self.message = e.to_string();
                    return false;
                }
                if last == 0 {
                    app.sync_live_sessions(&[]);
                    app.focus_projects();
                    app.selected_session = None;
                    app.status = tr!("Все чаты закрыты", "All chats are closed").into();
                    return true;
                }
                self.id = ids[if i == last { i - 1 } else { i + 1 }].clone();
                if active {
                    chats.select_active(Some(&self.id));
                    app.focused_panel = FocusPanel::Dialogue;
                }
                app.sync_live_sessions(&chats.open_sessions());
                if active {
                    app.select_session_id(chats.active_id(), chats.active_project_path());
                }
                return false;
            }
            _ => return false,
        };
        self.id = ids[next].clone();
        false
    }

    pub fn draw(&self, frame: &mut Frame, chats: &PtyManager, app: &App, theme: Theme) {
        let rows = chats.open_sessions();
        let selected = rows.iter().position(|s| s.id == self.id);
        let [body, footer] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(frame.area());
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(35), Constraint::Percentage(65)])
                .areas(body);
        if !self.full_width {
            let list = crate::open_chats::rows(app, &rows);
            let grouped = matches!(list.first(), Some(Row::Project { .. }));
            let items = list.iter().map(|row| {
                let Row::Chat(index, under_task) = row else {
                    return crate::ui::heading_item(row, theme);
                };
                let s = &rows[*index];
                let label = if grouped {
                    format!(" {}", crate::ui::chat_name(s))
                } else {
                    format!(
                        " {} · {}",
                        crate::ui::project_name(&s.project_path),
                        s.title
                    )
                };
                let indent = match (grouped, under_task) {
                    (false, _) => "",
                    (true, false) => "  ",
                    (true, true) => "    ",
                };
                let marker = if s.active {
                    "●"
                } else if app.activity.unread.contains(&s.id) {
                    "◆"
                } else {
                    " "
                };
                ratatui::widgets::ListItem::new(ratatui::text::Line::from(vec![
                    format!("{indent}{marker} ").into(),
                    crate::ui::agent_icon(crate::codex::is_codex(&s.id)),
                    label.into(),
                ]))
            });
            let title = trf!(
                " Чаты {}/{} ",
                " Chats {}/{} ",
                selected.map_or(0, |i| i + 1),
                rows.len()
            );
            frame.render_stateful_widget(
                List::new(items)
                    .highlight_style(theme.panel_selection(true))
                    .block(
                        Block::bordered()
                            .title(title)
                            .border_style(theme.focused_border(true)),
                    ),
                left,
                &mut ListState::default().with_selected(list.iter().position(
                    |row| matches!(row, Row::Chat(index, _) if Some(*index) == selected),
                )),
            );
        }
        let right = if self.full_width { body } else { right };
        if let Some(i) = selected {
            let lines = chats.session_lines(Some(&self.id));
            let offset = lines
                .len()
                .saturating_sub(right.height.saturating_sub(2) as usize);
            frame.render_widget(
                Paragraph::new(lines)
                    .scroll((offset as u16, 0))
                    .block(Block::bordered().title(rows[i].title.clone())),
                right,
            );
        } else {
            frame.render_widget(
                Paragraph::new(tr!(
                    "Чат завершён · ↑/↓ выбрать другой · Esc назад",
                    "Chat ended · ↑/↓ pick another · Esc back"
                )),
                right,
            );
        }
        let hint = if self.pending_g {
            tr!("g… · ещё g / п в начало", "g… · g again for the top")
        } else if self.message.is_empty() {
            tr!(
                "j/k ↓↑ · gg/G начало/конец · u/d ±10 · l перейти · x закрыть чат · h/q назад · Space ширина",
                "j/k ↓↑ · gg/G first/last · u/d ±10 · l open · x close chat · h/q back · Space width"
            )
        } else {
            &self.message
        };
        frame.render_widget(Paragraph::new(hint).style(theme.project_icon()), footer);
    }
}
