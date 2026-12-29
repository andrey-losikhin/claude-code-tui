use std::path::Path;

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, List, ListItem, ListState, Paragraph, Wrap};

use crate::app::{App, FocusPanel, SidebarRow};
use crate::new_chat::{NewChatDialog, display_path};
use crate::notes::NotesManager;
use crate::open_chats::Row;
use crate::pty::OpenSession;
use crate::theme::Theme;

#[derive(Default)]
pub struct MouseLayout {
    pub search: Option<crate::chat_search::HitBoxes>,
    pub projects: Rect,
    pub sessions: Rect,
    pub project_offset: usize,
    pub session_offset: usize,
    pub picker: Option<(Rect, usize)>,
    pub popup: Option<(Rect, usize)>,
}

#[cfg(test)]
pub fn dialog_areas(area: Rect, show_note: bool) -> (Rect, Option<Rect>) {
    configured_dialog_areas(area, show_note, &crate::config::LayoutConfig::default())
}
fn columns(area: Rect, config: &crate::config::LayoutConfig) -> [Rect; 2] {
    let body = Rect {
        height: area.height.saturating_sub(1),
        ..area
    };
    let split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(if config.sidebar_hidden {
                0
            } else {
                config.sidebar_percent.clamp(20, 65)
            }),
            Constraint::Min(0),
        ])
        .split(body);
    let mut center = split[1];
    if (config.monitor_visible || config.project_visible) && center.width >= 76 && body.height >= 12
    {
        center.width -= config.right_width.clamp(28, 120).min(center.width - 44);
    }
    [split[0], center]
}
pub fn configured_dialog_areas(
    area: Rect,
    show_note: bool,
    config: &crate::config::LayoutConfig,
) -> (Rect, Option<Rect>) {
    let dialog = columns(area, config)[1];
    if !show_note {
        return (dialog, None);
    }
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage(config.chat_percent.clamp(20, 80)),
            Constraint::Min(0),
        ])
        .split(dialog);
    (split[0], Some(split[1]))
}

fn panel_block(theme: Theme, focused: bool) -> Block<'static> {
    use ratatui::widgets::BorderType;
    Block::bordered()
        .border_type(if focused {
            BorderType::Thick
        } else {
            BorderType::Plain
        })
        .border_style(theme.focused_border(focused))
        .title_style(theme.panel_heading(focused))
}

/// Any use lights at least one cell, and only 100% fills the bar.
fn filled_cells(percent: u8, width: usize) -> usize {
    match percent {
        0 => 0,
        100.. => width,
        _ => ((usize::from(percent) * width + 50) / 100)
            .min(width.saturating_sub(1))
            .max(1)
            .min(width),
    }
}

/// Nine cells: the agent's icon, or its name when the icon font is unavailable.
fn agent_label(codex: bool, window: &str, theme: Theme) -> Vec<Span<'static>> {
    let mut icon = agent_icon(codex);
    icon.style = theme.agent(codex);
    let gap = usize::from(crate::codex::agent_icons());
    let rest = 9 - icon.content.chars().count();
    let text = format!("{:gap$}{window}", "");
    vec![
        icon,
        Span::styled(format!("{text:<rest$}"), theme.agent(codex)),
    ]
}

fn render_limits(
    frame: &mut Frame,
    limits: Rect,
    theme: Theme,
    activity: &crate::events::Activity,
    active: Option<&str>,
) {
    let empty = crate::events::Usage::default();
    let usage = active.and_then(|id| activity.usage(id)).unwrap_or(&empty);
    let now = crate::events::unix_now();
    let agents = [false, true].map(|codex| {
        let stored = activity.limits(codex);
        (stored.effective(now), stored)
    });
    // A short panel has room for one line per agent only.
    let compact = limits.height < 9;
    let divided = limits.height >= 11;
    let mut bars = vec![(
        tr!("Контекст", "Context").to_owned(),
        usage.percentages[0],
        None,
        None,
    )];
    if !compact {
        for (codex, (used, stored)) in [false, true].into_iter().zip(&agents) {
            for (index, window) in [tr!("5ч", "5h"), tr!("7д", "7d")].into_iter().enumerate() {
                let reset = used[index].and(stored.reset(index)).map(|reset| {
                    let left = crate::events::until(reset, now);
                    match crate::events::local_reset(reset).filter(|_| limits.width >= 58) {
                        Some(date) => format!("{left:<7} · {date}"),
                        None => left,
                    }
                });
                bars.push((window.to_owned(), used[index], reset, Some(codex)));
            }
        }
    }
    let show_reset = limits.width >= 33 && bars.iter().any(|(_, _, reset, _)| reset.is_some());
    let prefix = if limits.width >= 42 {
        tr!(" сброс через ", " resets in ")
    } else {
        " ↻ "
    };
    let reserve = if show_reset {
        prefix.chars().count() as u16 + if limits.width >= 58 { 21 } else { 7 }
    } else {
        0
    };
    let width = usize::from(limits.width.saturating_sub(18 + reserve).min(10));
    let value_style = theme.usage_value();
    let mut lines = Vec::new();
    for (label, value) in [
        (tr!(" Модель    ", " Model     "), usage.model.as_deref()),
        (tr!(" Глубина   ", " Effort    "), usage.effort.as_deref()),
    ] {
        let mut line = Line::from(label);
        line.push_span(match value {
            Some(text) => Span::styled(text, value_style),
            None => Span::raw("—"),
        });
        lines.push(line);
    }
    let mut previous = None;
    for (name, percent, reset, agent) in bars {
        if divided && agent != previous {
            let rule = "─".repeat(usize::from(limits.width.saturating_sub(4)));
            lines.push(Line::from(Span::styled(
                format!(" {rule}"),
                theme.empty_bar(),
            )));
        }
        previous = agent;
        let (value_style, bar_style) = match agent {
            Some(codex) => (theme.agent(codex), theme.agent(codex)),
            None => (value_style, theme.project_heading().patch(value_style)),
        };
        let mut line = Line::from(" ");
        match agent {
            Some(codex) => line.extend(agent_label(codex, &name, theme)),
            None => line.push_span(format!("{name:<9}")),
        }
        line.push_span(" ");
        if let Some(value) = percent {
            let filled = filled_cells(value, width);
            line.push_span(Span::styled("▆".repeat(filled), bar_style));
            line.push_span(Span::styled("▆".repeat(width - filled), theme.empty_bar()));
            line.push_span(Span::styled(
                format!(" {value:>3}%"),
                theme.near_limit(value, value_style),
            ));
        } else {
            line.push_span("—");
        }
        if show_reset && let Some(reset) = reset {
            line.push_span(prefix);
            line.push_span(Span::styled(reset, value_style));
        }
        lines.push(line);
    }
    if compact {
        for (codex, (used, _)) in [false, true].into_iter().zip(&agents) {
            let value_style = theme.agent(codex);
            let mut line = Line::from(" ");
            line.extend(agent_label(codex, "", theme));
            line.push_span(" ");
            for (label, value) in [tr!("5ч ", "5h "), tr!(" · 7д ", " · 7d ")]
                .into_iter()
                .zip(used)
            {
                line.push_span(label);
                line.push_span(match value {
                    Some(value) => {
                        Span::styled(format!("{value}%"), theme.near_limit(*value, value_style))
                    }
                    None => Span::raw("—"),
                });
            }
            lines.push(line);
        }
    }
    let known = usage.model.is_some()
        || usage.effort.is_some()
        || usage.percentages.iter().any(Option::is_some)
        || agents
            .iter()
            .any(|(used, _)| used.iter().any(Option::is_some));
    let title = if known {
        tr!("Лимиты · использовано", "Limits · used")
    } else {
        tr!("Лимиты · нет данных CLI", "Limits · no data from the CLI")
    };
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::bordered()
                .border_style(theme.panel_border())
                .title_style(theme.panel_title())
                .title(title),
        ),
        limits,
    );
}

fn render_monitor(
    frame: &mut Frame,
    agents: Rect,
    theme: Theme,
    activity: &crate::events::Activity,
    active: Option<&str>,
    scroll: &mut u16,
) {
    let block = |title: String| {
        Block::bordered()
            .border_style(theme.panel_border())
            .title_style(theme.panel_title())
            .title(title)
    };
    let mut entries: Vec<_> = active
        .into_iter()
        .flat_map(|id| activity.agents(id))
        .map(|(name, secs)| {
            Line::from(vec![
                Span::styled(" ● ", theme.session_icon(true)),
                Span::raw(trf!("{secs}с · {name}", "{secs}s · {name}")),
            ])
        })
        .collect();
    let count = entries.len();
    let capacity = usize::from(agents.height.saturating_sub(2));
    *scroll = (*scroll).min(count.saturating_sub(capacity).min(u16::MAX as usize) as u16);
    if count == 0 {
        entries.push(Line::from(tr!(
            " Нет активных агентов",
            " No active agents"
        )));
    }
    frame.render_widget(
        Paragraph::new(entries)
            .scroll((*scroll, 0))
            .block(block(trf!("Агенты · {count}", "Agents · {count}"))),
        agents,
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "The frame renderer combines existing UI, CLI and editor state"
)]
pub fn render(
    frame: &mut Frame,
    app: &mut App,
    theme: Theme,
    process_lines: &[Line<'static>],
    open_sessions: &[OpenSession],
    active_title: Option<&str>,
    active_cursor: Option<(u16, u16)>,
    notes: &NotesManager,
) -> MouseLayout {
    let theme = theme.with_orange(app.orange_accent());
    let areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(1)])
        .split(frame.area());
    let columns = columns(frame.area(), &app.layout());
    let open_rows = crate::open_chats::rows(app, open_sessions);
    let grouped = matches!(open_rows.first(), Some(Row::Project { .. }));
    // Headings need room, but projects keep at least two thirds of the column.
    let open_height = if grouped {
        (open_rows.len() as u16 + 2).clamp(6, (columns[0].height / 3).max(6))
    } else {
        6
    };
    let mut left_areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints(if app.layout().projects_percent == 0 {
            [Constraint::Min(3), Constraint::Length(open_height)]
        } else {
            [
                Constraint::Percentage(app.layout().projects_percent.clamp(20, 85)),
                Constraint::Min(3),
            ]
        })
        .areas::<2>(columns[0]);
    let active = open_sessions.iter().find(|s| s.active);
    if left_areas[0].height >= 10 && left_areas[0].width >= 20 && crate::config::usage_enabled() {
        let rows = match left_areas[0].height {
            0..20 => 7,
            20..24 => 9,
            _ => 11,
        };
        let [limits, projects] =
            Layout::vertical([Constraint::Length(rows), Constraint::Min(3)]).areas(left_areas[0]);
        render_limits(
            frame,
            limits,
            theme,
            &app.activity,
            active.map(|s| s.id.as_str()),
        );
        left_areas[0] = projects;
    }
    let (chat_area, note_area) = configured_dialog_areas(
        frame.area(),
        notes.is_visible() && !app.maximized,
        &app.layout(),
    );

    let items: Vec<ListItem> = app
        .rows
        .iter()
        .enumerate()
        .map(|(position, row)| match row {
            SidebarRow::Project(path) => {
                let (marker, icon) = if app.collapsed_projects.contains(path) {
                    ("▸", "")
                } else {
                    ("▾", "")
                };
                ListItem::new(Line::from(vec![
                    Span::styled(format!("{marker} "), theme.project_heading()),
                    Span::styled(format!("{icon}  "), theme.project_icon()),
                    Span::styled(project_name(path), theme.project_heading()),
                ]))
            }
            SidebarRow::Flow(path, slug, count) => {
                let marker = if app.search_query.is_empty()
                    && app.folded.contains(&(path.clone(), slug.clone()))
                {
                    "▸"
                } else {
                    "▾"
                };
                ListItem::new(Line::from(Span::styled(
                    flow_row(
                        &format!("    {marker} [{count}] {slug}"),
                        app.stage(path, slug),
                        app.flow_thousands(path, slug),
                        usize::from(left_areas[0].width.saturating_sub(2)),
                    ),
                    theme.project_icon(),
                )))
            }
            SidebarRow::ShowMore(path) => {
                let remaining = app.hidden_chats(path);
                ListItem::new(Line::from(Span::styled(
                    trf!(
                        "    … Показать ещё {} · осталось {remaining}",
                        "    … Show {} more · {remaining} left",
                        remaining.min(10)
                    ),
                    theme.project_icon(),
                )))
            }
            SidebarRow::ShowLess(_) => ListItem::new(Line::from(Span::styled(
                tr!("    ▴ Показать меньше", "    ▴ Show less"),
                theme.project_icon(),
            ))),
            SidebarRow::Session(index) => {
                let session_id = app.sessions.get(*index).map(|session| session.id.as_str());
                let open = open_sessions
                    .iter()
                    .find(|open_session| Some(open_session.id.as_str()) == session_id);
                let icon = if session_id.is_some_and(|id| app.activity.unread.contains(id)) {
                    "◆"
                } else {
                    match open {
                        Some(session) if session.active => "●",
                        Some(session) if session.running => "◉",
                        Some(_) => "×",
                        None => "",
                    }
                };
                let icon_style = match open {
                    Some(session) if session.active || session.running => {
                        theme.session_icon(session.active)
                    }
                    Some(_) => theme.stopped_icon(),
                    None => theme.history_icon(),
                };
                let pinned = if app.is_pinned(*index) { " " } else { "" };
                let note = if session_id.is_some_and(|id| notes.has_note(id)) {
                    "✎ "
                } else {
                    ""
                };
                ListItem::new(Line::from(vec![
                    if app.sessions[*index].flow.is_some() {
                        let more = matches!(app.rows.get(position+1),
                            Some(SidebarRow::Session(next)) if app.sessions[*next].flow.is_some());
                        Span::styled(
                            if more { "    ├─ " } else { "    └─ " },
                            theme.project_icon(),
                        )
                    } else {
                        Span::raw("    ")
                    },
                    Span::styled(format!("{icon} "), icon_style),
                    agent_icon(crate::codex::is_codex(&app.sessions[*index].id)),
                    Span::raw(" "),
                    Span::styled(pinned, theme.project_icon()),
                    Span::styled(note, theme.project_icon()),
                    Span::raw(app.display_title(*index)),
                    Span::styled(
                        if session_id.is_some_and(|id| app.activity.unread.contains(id)) {
                            " ◆"
                        } else {
                            ""
                        },
                        theme.project_icon(),
                    ),
                ]))
            }
        })
        .collect();

    let mut list_state = ListState::default().with_selected(app.selected_row);
    let sidebar_title = if app.renaming {
        trf!("Новое название: {}", "New name: {}", app.input_buffer)
    } else if app.selecting_model {
        trf!(
            "Модель {} (пусто = default): {}",
            "{} model (empty = default): {}",
            if app.editing_codex_model {
                "Codex"
            } else {
                "Claude"
            },
            app.input_buffer
        )
    } else if app.searching || !app.search_query.is_empty() {
        trf!("Поиск: {}", "Search: {}", app.search_query)
    } else {
        tr!(
            "Проекты · f поиск · n новый чат",
            "Projects · f search · n new chat"
        )
        .to_owned()
    };
    let sidebar = List::new(items)
        .highlight_style(theme.panel_selection(app.focused_panel == FocusPanel::Projects))
        .block(
            panel_block(theme, app.focused_panel == FocusPanel::Projects)
                .title(format!("1 · {sidebar_title}")),
        );
    frame.render_stateful_widget(sidebar, left_areas[0], &mut list_state);

    let open_items: Vec<ListItem> = if open_sessions.is_empty() {
        vec![ListItem::new(Line::from(Span::styled(
            tr!("Пока нет открытых чатов", "No open chats yet"),
            theme.history_icon(),
        )))]
    } else {
        open_rows
            .iter()
            .map(|row| {
                let (index, under_task) = match row {
                    Row::Project { .. } | Row::Task(_) => return heading_item(row, theme),
                    Row::Chat(index, under_task) => (*index, *under_task),
                };
                let session = &open_sessions[index];
                let (icon, style) = if app.activity.unread.contains(&session.id) {
                    ("◆", theme.project_icon())
                } else if session.active {
                    ("●", theme.session_icon(true))
                } else if session.running {
                    ("◉", theme.session_icon(false))
                } else {
                    ("×", theme.stopped_icon())
                };
                let label = if grouped {
                    chat_name(session).to_owned()
                } else if session.active {
                    active_tab(session)
                } else {
                    format!(
                        "{} · {}",
                        session.title,
                        project_name(&session.project_path)
                    )
                };
                ListItem::new(Line::from(vec![
                    Span::raw(match (grouped, under_task) {
                        (false, _) => "",
                        (true, false) => "  ",
                        (true, true) => "    ",
                    }),
                    Span::styled(format!("{icon} "), style),
                    agent_icon(crate::codex::is_codex(&session.id)),
                    Span::raw(" "),
                    Span::styled(
                        if notes.has_note(&session.id) {
                            "✎ "
                        } else {
                            ""
                        },
                        theme.project_icon(),
                    ),
                    Span::styled(
                        match app
                            .activity
                            .states
                            .get(&session.id)
                            .copied()
                            .unwrap_or_default()
                        {
                            crate::events::Status::Unknown => "",
                            crate::events::Status::Working => "⟳ ",
                            crate::events::Status::Permission => "? ",
                            crate::events::Status::Input => "… ",
                            crate::events::Status::Ready => "✓ ",
                            crate::events::Status::Error => "! ",
                        },
                        theme.project_icon(),
                    ),
                    Span::raw(label),
                ]))
            })
            .collect()
    };
    let mut open_state = ListState::default().with_selected(
        open_rows
            .iter()
            .position(|row| matches!(row, Row::Chat(index, _) if open_sessions[*index].active)),
    );
    let waiting = open_sessions
        .iter()
        .filter(|session| crate::open_chats::waiting(app, session))
        .count();
    let open_title = if waiting > 0 {
        trf!(
            "3 · Открытые чаты · ждут {waiting}: Alt+W",
            "3 · Open chats · waiting {waiting}: Alt+W"
        )
    } else {
        tr!(
            "3 · Открытые чаты · ↑/↓ выбрать",
            "3 · Open chats · ↑/↓ select"
        )
        .to_owned()
    };
    let open_list = List::new(open_items)
        .highlight_style(theme.panel_selection(app.focused_panel == FocusPanel::OpenSessions))
        .block(panel_block(theme, app.focused_panel == FocusPanel::OpenSessions).title(open_title));
    frame.render_stateful_widget(open_list, left_areas[1], &mut open_state);

    let monitor_width = frame.area().right().saturating_sub(chat_area.right());
    if monitor_width > 0 {
        let area = Rect::new(
            chat_area.right(),
            columns[1].y,
            monitor_width,
            columns[1].height,
        );
        if app.layout().project_visible {
            app.project.draw(frame, area, theme);
        } else {
            render_monitor(
                frame,
                area,
                theme,
                &app.activity,
                active.map(|s| s.id.as_str()),
                &mut app.agent_scroll,
            );
        }
    }
    let chat_text = match app
        .selected_session
        .and_then(|index| app.sessions.get(index).map(|session| (index, session)))
    {
        Some((index, session)) => vec![
            Line::from(Span::styled(app.display_title(index), theme.active_chat())),
            Line::from(trf!(
                "Проект: {}",
                "Project: {}",
                session.project_path.display()
            )),
            Line::from(trf!("Сессия: {}", "Session: {}", session.id)),
            Line::from(format!(
                "Git: {}",
                session.git_branch.as_deref().unwrap_or("—")
            )),
            Line::from(""),
            Line::from(tr!(
                "Нажмите Enter или o, чтобы открыть CLI-сессию.",
                "Press Enter or o to open the CLI session."
            )),
        ],
        None => vec![
            Line::from(if app.sessions.is_empty() {
                tr!(
                    "Нажмите n в списке или Alt+N, чтобы создать новый чат.",
                    "Press n in the list or Alt+N to start a new chat."
                )
            } else {
                tr!(
                    "Выберите чат в списке и нажмите Enter.",
                    "Select a chat in the list and press Enter."
                )
            }),
            Line::from(""),
            Line::from(tr!(
                "Папка выбирается в окне нового чата. Alt+Q - выход.",
                "The new chat window asks for a folder. Alt+Q quits."
            )),
        ],
    };
    let chat_title = active
        .map(|session| {
            format!(
                "{} · {} · {}",
                if crate::codex::is_codex(&session.id) {
                    "Codex"
                } else {
                    "Claude Code"
                },
                app.activity.label(&session.id),
                active_tab(session)
            )
        })
        .unwrap_or_else(|| tr!("Чат", "Chat").to_owned());
    let chat_widget = if active_title.is_some() {
        Paragraph::new(process_lines.to_vec())
    } else {
        Paragraph::new(chat_text)
    };
    let chat = chat_widget.block(
        panel_block(theme, app.focused_panel == FocusPanel::Dialogue)
            .title(format!("2 · {chat_title}"))
            .title_bottom(
                active
                    .map(|s| app.activity.metrics(&s.id))
                    .unwrap_or_default(),
            ),
    );
    frame.render_widget(chat, chat_area);
    if app.focused_panel == FocusPanel::Dialogue
        && !app.help_visible
        && app.popup.is_none()
        && app.new_chat_dialog.is_none()
        && let Some((row, col)) = active_cursor
    {
        set_pty_cursor(frame, chat_area, row, col);
    }
    if let Some(area) = note_area {
        let title = notes
            .active_path()
            .map(|path| {
                let name = path.file_name().map(Path::new).unwrap_or(&path);
                trf!(
                    "✎ Заметка · {} · Alt+↓",
                    "✎ Note · {} · Alt+↓",
                    display_path(name)
                )
            })
            .unwrap_or_else(|| tr!("✎ Заметка · Alt+↓", "✎ Note · Alt+↓").to_owned());
        frame.render_widget(
            Paragraph::new(notes.lines()).block(
                panel_block(theme, app.focused_panel == FocusPanel::Notes)
                    .title(format!("4 · {title}")),
            ),
            area,
        );
        if app.focused_panel == FocusPanel::Notes
            && !app.help_visible
            && app.new_chat_dialog.is_none()
            && let Some((row, col)) = notes.cursor()
        {
            set_pty_cursor(frame, area, row, col);
        }
    }

    let footer = Paragraph::new(format!(
        "{}{}{}  ·  {}",
        crate::flow::footer(app, active.map(|a| a.id.as_str())),
        app.performance,
        app.status,
        crate::help::footer(app)
    ));
    frame.render_widget(footer, areas[1]);

    if app.help_visible {
        let popup = centered_rect(86, 92, frame.area());
        app.help_scroll_limit =
            crate::help::render(frame, popup, app.help_scroll, &app.help_query, theme);
        app.help_scroll = app.help_scroll.min(app.help_scroll_limit);
    }
    let picker = app
        .new_chat_dialog
        .as_ref()
        .map(|dialog| render_new_chat(frame, dialog, theme));
    let mut popup_layout = None;
    let mut search_layout = None;
    if let Some(dialog) = &mut app.popup {
        let popup = centered_rect(88, 80, frame.area());
        if dialog.search.is_some() {
            search_layout = Some(crate::chat_search::render(frame, dialog, popup, theme));
        } else if dialog.kind == crate::workspace::Kind::Message {
            render_message(frame, dialog, popup, theme);
        } else {
            frame.render_widget(Clear, popup);
            let entries = dialog.filtered();
            let items: Vec<ListItem> = entries
                .iter()
                .map(|entry| ListItem::new(entry.label.clone()))
                .collect();
            let mut state = ListState::default()
                .with_selected(Some(dialog.selected.min(entries.len().saturating_sub(1))));
            frame.render_stateful_widget(
                List::new(items)
                    .highlight_style(theme.selected_row())
                    .block(
                        Block::bordered()
                            .border_style(theme.focused_border(true))
                            .title(trf!(
                                "{}: {} · {} · Esc закрыть",
                                "{}: {} · {} · Esc close",
                                dialog.title(),
                                dialog.query,
                                dialog.hint
                            )),
                    ),
                popup,
                &mut state,
            );
            popup_layout = Some((popup, state.offset()));
        }
    }
    MouseLayout {
        search: search_layout,
        projects: left_areas[0],
        sessions: left_areas[1],
        project_offset: list_state.offset(),
        session_offset: open_state.offset(),
        picker,
        popup: popup_layout,
    }
}

// Rows of the message, wrapped by cells so that the cursor position is exact.
fn message_rows(text: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    for line in text.split('\n') {
        let mut row = String::new();
        let mut used = 0;
        for c in line.chars() {
            let cells = Span::raw(c.encode_utf8(&mut [0; 4]) as &str).width();
            if used + cells > width {
                rows.push(std::mem::take(&mut row));
                used = 0;
            }
            row.push(c);
            used += cells;
        }
        rows.push(row);
    }
    rows
}

fn render_message(frame: &mut Frame, dialog: &crate::workspace::Popup, popup: Rect, theme: Theme) {
    let task = dialog.entries.first().map_or("", |e| e.label.as_str());
    let block = Block::bordered()
        .border_style(theme.focused_border(true))
        .title(format!("{}: {task}", dialog.title()))
        .title_bottom(if dialog.hint.is_empty() {
            tr!(
                "Enter запустить · Alt+Enter новая строка · Esc отмена",
                "Enter start · Alt+Enter new line · Esc cancel"
            )
        } else {
            &dialog.hint
        });
    let inner = block.inner(popup);
    frame.render_widget(Clear, popup);
    frame.render_widget(block, popup);
    // One column is kept for the cursor after a full row.
    let width = usize::from(inner.width.saturating_sub(1));
    if width < 2 || inner.height == 0 {
        return;
    }
    let rows = message_rows(&dialog.query, width);
    let skipped = rows.len().saturating_sub(usize::from(inner.height));
    let visible: Vec<Line> = rows[skipped..]
        .iter()
        .map(|r| Line::raw(r.as_str()))
        .collect();
    let column = visible.last().map_or(0, Line::width).min(width);
    let row = visible.len().saturating_sub(1);
    frame.render_widget(Paragraph::new(visible), inner);
    frame.set_cursor_position((inner.x + column as u16, inner.y + row as u16));
}

fn set_pty_cursor(frame: &mut Frame, area: Rect, row: u16, col: u16) {
    if row < area.height.saturating_sub(2) && col < area.width.saturating_sub(2) {
        frame.set_cursor_position((
            area.x.saturating_add(1 + col),
            area.y.saturating_add(1 + row),
        ));
    }
}

/// The agent's icon or name with one trailing cell.
/// Kitty draws the icon two cells wide only when a space is really printed after it. Ratatui
/// skips unchanged blanks, so an en space, which differs from a blank cell, is used.
pub fn agent_icon(codex: bool) -> Span<'static> {
    use ratatui::style::{Color, Style};
    let (text, color) = match (crate::codex::agent_icons(), codex) {
        (true, false) => ("\u{f5000}\u{2002}", Color::Rgb(217, 119, 87)),
        (true, true) => ("\u{f5001}\u{2002}", Color::Rgb(115, 226, 184)),
        (false, true) => ("Codex ", Color::Rgb(115, 226, 184)),
        (false, false) => ("Claude ", Color::Rgb(217, 119, 87)),
    };
    Span::styled(text, Style::default().fg(color))
}

fn render_new_chat(frame: &mut Frame, dialog: &NewChatDialog, theme: Theme) -> (Rect, usize) {
    if dialog.choose_agent {
        let area = frame.area();
        let (w, h) = (area.width.min(44), area.height.min(4));
        let popup = Rect::new(
            area.x + (area.width - w) / 2,
            area.y + (area.height - h) / 2,
            w,
            h,
        );
        let choices: Vec<Line> = [(tr!("D / В", "D"), false), (tr!("X / Ч", "X"), true)]
            .into_iter()
            .map(|(key, codex)| {
                let mut spans = vec![
                    Span::raw(if dialog.codex == codex { " > " } else { "   " }),
                    Span::raw(format!("{key:<8}")),
                    agent_icon(codex),
                ];
                if crate::codex::agent_icons() {
                    spans.push(Span::raw(if codex { " Codex" } else { " Claude" }));
                }
                let line = Line::from(spans);
                if dialog.codex == codex {
                    line.bold()
                } else {
                    line
                }
            })
            .collect();
        frame.render_widget(Clear, popup);
        frame.render_widget(
            Paragraph::new(choices).block(
                Block::bordered()
                    .border_style(theme.panel_border())
                    .title(tr!(
                        "Агент · буква или ↑/↓, Enter · Esc",
                        "Agent · letter or ↑/↓, Enter · Esc"
                    )),
            ),
            popup,
        );
        return (Rect::default(), 0);
    }
    let popup = centered_rect(86, 86, frame.area());
    let block = Block::bordered()
        .title(if dialog.codex {
            tr!("Новый чат · Codex", "New chat · Codex")
        } else if dialog.browser.is_some() {
            tr!("Новый чат · выбор папки", "New chat · choose a folder")
        } else {
            tr!("Новый чат · проекты", "New chat · projects")
        })
        .border_style(theme.focused_border(true))
        .title_style(theme.panel_title());
    let inner = block.inner(popup);
    frame.render_widget(Clear, popup);
    frame.render_widget(block, popup);
    let areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(4),
        ])
        .split(inner);
    let (heading, items, selected, hints) = if let Some(browser) = &dialog.browser {
        let mut items = vec![ListItem::new(tr!(
            "✓  Использовать эту папку и начать чат",
            "✓  Use this folder and start a chat"
        ))];
        if browser.has_parent() {
            items.push(ListItem::new("  .. (на уровень выше)"));
        }
        items.extend(browser.children.iter().map(|path| {
            let name = path.file_name().map(Path::new).unwrap_or(path);
            ListItem::new(Line::from(Span::styled(
                format!("  {}", display_path(name)),
                theme.project_heading(),
            )))
        }));
        (
            display_path(&browser.directory),
            items,
            browser.selected,
            tr!(
                "↑/↓ выбор · Enter/→ открыть · ←/Backspace вверх · Space начать чат · Esc назад",
                "↑/↓ select · Enter/→ open · ←/Backspace up · Space start chat · Esc back"
            ),
        )
    } else {
        let mut items: Vec<_> = dialog
            .projects
            .iter()
            .map(|path| {
                let name = path.file_name().map(Path::new).unwrap_or(path);
                ListItem::new(Line::from(Span::styled(
                    format!("  {} · {}", display_path(name), display_path(path)),
                    theme.project_heading(),
                )))
            })
            .collect();
        items.push(ListItem::new(tr!(
            "+  Выбрать другую папку…",
            "+  Choose another folder…"
        )));
        (
            dialog
                .projects
                .get(dialog.selected)
                .map(|path| {
                    trf!(
                        "Папка нового чата: {}",
                        "New chat folder: {}",
                        display_path(path)
                    )
                })
                .unwrap_or_else(|| {
                    tr!(
                        "Выберите другую папку через браузер каталогов",
                        "Choose another folder in the directory browser"
                    )
                    .to_owned()
                }),
            items,
            dialog.selected,
            tr!(
                "↑/↓ выбор · Enter чат · Alt+W/Ц чат в новом worktree · Tab/→ браузер · Esc отмена",
                "↑/↓ select · Enter chat · Alt+W chat in a new worktree · Tab/→ browser · Esc cancel"
            ),
        )
    };
    frame.render_widget(Paragraph::new(heading).wrap(Wrap { trim: false }), areas[0]);
    let mut state = ListState::default().with_selected(Some(selected));
    frame.render_stateful_widget(
        List::new(items).highlight_style(theme.selected_row()),
        areas[1],
        &mut state,
    );
    let mut footer = vec![Line::from(hints)];
    if let Some(error) = &dialog.error {
        footer.push(Line::from(Span::styled(
            error.clone(),
            theme.stopped_icon(),
        )));
    }
    frame.render_widget(Paragraph::new(footer).wrap(Wrap { trim: false }), areas[2]);
    (areas[1], state.offset())
}

fn text_width(text: &str) -> usize {
    Span::raw(text).width()
}

fn prefix_within(text: &str, width: usize) -> &str {
    let end = text
        .char_indices()
        .map(|(start, c)| start + c.len_utf8())
        .take_while(|&end| text_width(&text[..end]) <= width)
        .last()
        .unwrap_or(0);
    &text[..end]
}

// A narrow sidebar shortens the stage first, then the head; the token count stays.
fn flow_row(head: &str, stage: Option<&str>, thousands: u64, width: usize) -> String {
    let tail = if thousands == 0 {
        String::new()
    } else {
        format!(" · {thousands}k")
    };
    let room = width.saturating_sub(text_width(&tail));
    if text_width(head) > room {
        return match room.checked_sub(1) {
            Some(space) => format!("{}…{tail}", prefix_within(head, space)),
            None => tail,
        };
    }
    let stage = stage.and_then(|stage| {
        let space = room.checked_sub(text_width(head) + text_width(" · "))?;
        if text_width(stage) <= space {
            return Some(format!(" · {stage}"));
        }
        let kept = prefix_within(stage, space.checked_sub(1)?);
        (kept.chars().count() >= 2).then(|| format!(" · {kept}…"))
    });
    format!("{head}{}{tail}", stage.unwrap_or_default())
}

pub fn flow_keys(frame: &mut Frame, app: &App, theme: Theme) {
    let theme = theme.with_orange(app.orange_accent());
    let search = app.popup.as_ref().is_some_and(|p| p.search.is_some());
    let mut keys = if search {
        vec![
            (
                tr!("F / А", "F"),
                tr!("Группа задачи / все чаты", "Task group / all chats"),
            ),
            (tr!("C / С", "C"), tr!("Копировать /z-flow", "Copy /z-flow")),
        ]
    } else {
        vec![
            (
                tr!("D / В", "D"),
                tr!("Продолжить в Claude", "Continue in Claude"),
            ),
            (
                tr!("X / Ч", "X"),
                tr!("Продолжить в Codex", "Continue in Codex"),
            ),
            (
                tr!("Shift+D / В", "Shift+D"),
                tr!(
                    "В Claude со своим сообщением",
                    "To Claude with your own message"
                ),
            ),
            (
                tr!("Shift+X / Ч", "Shift+X"),
                tr!(
                    "В Codex со своим сообщением",
                    "To Codex with your own message"
                ),
            ),
            (tr!("S / Ы", "S"), tr!("Все задачи", "All tasks")),
        ]
    };
    if app.popup.is_none() {
        keys.push((
            tr!("N / Т", "N"),
            tr!("Новый чат · выбор агента", "New chat · choose the agent"),
        ));
        keys.push((tr!("T / Е", "T"), tr!("Открытые чаты", "Open chats")));
        keys.push((
            tr!("R / К", "R"),
            tr!(
                "Ревью в Codex / разбор в Claude",
                "Review in Codex / triage in Claude"
            ),
        ));
        keys.push((
            tr!("Shift+R / К", "Shift+R"),
            tr!("Ревью со своим сообщением", "Review with your own message"),
        ));
        keys.push((
            tr!("B / И", "B"),
            tr!("Привязать чат к задаче", "Link the chat to a task"),
        ));
        keys.push((
            tr!("A / Ф", "A"),
            if app.armed.is_some() {
                tr!("Отменить автоперенос", "Cancel auto handoff")
            } else {
                tr!(
                    "Автоперенос активного чата",
                    "Auto handoff of the active chat"
                )
            },
        ));
    }
    keys.push(("Esc", tr!("Закрыть", "Close")));
    let area = frame.area();
    let w = area.width.min(48);
    let h = area.height.min(keys.len() as u16 + 2);
    let rect = Rect::new(
        area.x + (area.width - w) / 2,
        area.bottom().saturating_sub(h + 1).max(area.y),
        w,
        h,
    );
    let lines = keys
        .into_iter()
        .map(|(key, label)| {
            Line::from(vec![
                Span::styled(format!(" {key:<13}"), theme.project_icon()),
                Span::raw(label),
            ])
        })
        .collect::<Vec<_>>();
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::bordered()
                .title(tr!(" Меню · Alt+Space ", " Menu · Alt+Space "))
                .border_style(theme.focused_border(true)),
        ),
        rect,
    );
}

fn centered_rect(width_percent: u16, height_percent: u16, area: Rect) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - height_percent) / 2),
            Constraint::Percentage(height_percent),
            Constraint::Percentage((100 - height_percent) / 2),
        ])
        .split(area);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - width_percent) / 2),
            Constraint::Percentage(width_percent),
            Constraint::Percentage((100 - width_percent) / 2),
        ])
        .split(vertical[1])[1]
}

/// The title without the project, which a new chat repeats in its own title.
pub(crate) fn chat_name(session: &OpenSession) -> &str {
    // The language may have been switched since the chat was started.
    let new = session
        .title
        .strip_prefix("Новый чат · ")
        .or_else(|| session.title.strip_prefix("New chat · "));
    if new == Some(project_name(&session.project_path).as_str()) {
        tr!("Новый чат", "New chat")
    } else {
        &session.title
    }
}

fn active_tab(session: &OpenSession) -> String {
    format!(
        "[{}] {}",
        project_name(&session.project_path),
        chat_name(session)
    )
}

/// A project or task heading in the lists of open chats.
pub(crate) fn heading_item(row: &Row, theme: Theme) -> ListItem<'static> {
    ListItem::new(match row {
        Row::Project {
            name,
            chats,
            waiting,
        } => {
            let mut spans = vec![Span::styled(
                format!("{name} · {chats}"),
                theme.project_heading(),
            )];
            if *waiting > 0 {
                spans.push(Span::styled(
                    trf!(" · ждут {waiting}", " · waiting {waiting}"),
                    theme.project_icon(),
                ));
            }
            Line::from(spans)
        }
        Row::Task(slug) => Line::from(Span::styled(
            format!(
                "  {}",
                slug.as_deref().unwrap_or(tr!("без задачи", "no task"))
            ),
            theme.project_icon(),
        )),
        Row::Chat(..) => Line::default(),
    })
}

pub(crate) fn project_name(path: &Path) -> String {
    if let Some((date, number)) = crate::codex::scratch_chat(path) {
        return format!(
            "Codex · {}.{}.{} · №{number}",
            &date[8..],
            &date[5..7],
            &date[..4]
        );
    }
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_else(|| path.to_str().unwrap_or(tr!("Проект", "Project")))
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_chat::DirectoryBrowser;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Modifier;
    use std::path::PathBuf;

    #[test]
    fn message_wraps_by_cells_and_keeps_empty_rows() {
        assert_eq!(message_rows("", 4), [""]);
        assert_eq!(message_rows("абвгд\n\nя", 4), ["абвг", "д", "", "я"]);
        assert_eq!(message_rows("界界界", 5), ["界界", "界"]);
    }

    #[test]
    fn narrow_flow_row_cuts_stage_before_head_and_keeps_tokens() {
        let head = "[3] orders";
        for (width, row) in [
            (40, "[3] orders · Разработка · 120k"),
            (30, "[3] orders · Разработка · 120k"),
            (29, "[3] orders · Разработ… · 120k"),
            (23, "[3] orders · Ра… · 120k"),
            (22, "[3] orders · 120k"),
            (17, "[3] orders · 120k"),
            (16, "[3] orde… · 120k"),
            (3, " · 120k"),
        ] {
            assert_eq!(
                flow_row(head, Some("Разработка"), 120, width),
                row,
                "{width}"
            );
        }
        assert_eq!(flow_row(head, Some("План"), 0, 40), "[3] orders · План");
        assert_eq!(flow_row(head, None, 0, 40), head);
    }

    #[test]
    fn saved_layout_clamps_and_hides_without_overlapping_panels() {
        let bounds = Rect::new(0, 0, 150, 40);
        let mut config = crate::config::LayoutConfig {
            sidebar_percent: 99,
            chat_percent: 0,
            projects_percent: 85,
            sidebar_hidden: false,
            monitor_visible: false,
            ..Default::default()
        };
        let (chat, note) = configured_dialog_areas(bounds, true, &config);
        assert!(chat.x < 100 && chat.x > 90);
        assert!(chat.height >= 7);
        assert_eq!(chat.bottom(), note.unwrap().y);
        config.sidebar_hidden = true;
        assert_eq!(configured_dialog_areas(bounds, false, &config).0.width, 150);
        for (width, height) in [(0, 0), (1, 1), (20, 5)] {
            let area = Rect::new(0, 0, width, height);
            let (chat, note) = configured_dialog_areas(area, true, &config);
            assert!(chat.right() <= width);
            assert!(note.unwrap().bottom() <= height);
        }
    }
    #[test]
    fn note_split_is_below_chat_and_preserves_dialog_bounds() {
        for (width, height) in [(120, 40), (40, 12), (10, 3)] {
            let bounds = Rect::new(0, 0, width, height);
            let (original, hidden) = dialog_areas(bounds, false);
            assert!(hidden.is_none());
            let (chat, note) = dialog_areas(bounds, true);
            let note = note.unwrap();
            assert_eq!((chat.x, chat.width), (original.x, original.width));
            assert_eq!((note.x, note.width), (original.x, original.width));
            assert_eq!(chat.bottom(), note.y);
            assert_eq!(note.bottom(), original.bottom());
            assert_eq!(chat.height + note.height, original.height);
        }
    }

    #[test]
    fn new_chat_popup_scrolls_to_selected_project_and_handles_small_windows() {
        let projects: Vec<_> = (0..100)
            .map(|index| PathBuf::from(format!("/project-{index:03}")))
            .collect();
        let dialog = NewChatDialog::new(projects.clone(), projects.last().map(PathBuf::as_path));
        let theme = Theme::from_environment();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| {
                render_new_chat(frame, &dialog, theme);
            })
            .unwrap();
        let text: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(text.contains("/project-099"));
        for (width, height) in [(1, 1), (20, 6), (40, 12)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|frame| {
                    render_new_chat(frame, &dialog, theme);
                })
                .unwrap();
        }
    }

    #[test]
    fn browser_highlight_accounts_for_parent_row_in_root_and_regular_directory() {
        let theme = Theme::from_environment();
        for path in [Path::new("/"), Path::new("/tmp")] {
            let mut dialog = NewChatDialog::new([], None);
            dialog.browser = Some(DirectoryBrowser {
                directory: path.to_path_buf(),
                children: vec![path.join("CHILD")],
                selected: 1 + usize::from(path.parent().is_some()),
            });
            let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
            terminal
                .draw(|frame| {
                    render_new_chat(frame, &dialog, theme);
                })
                .unwrap();
            let cell = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .find(|cell| cell.symbol() == "C")
                .unwrap();
            if let Some(background) = theme.selected_row().bg {
                assert_eq!(cell.bg, background);
            } else {
                assert!(cell.modifier.contains(Modifier::REVERSED));
            }
        }
    }
}

#[cfg(test)]
mod limit_tests {
    use super::filled_cells;

    #[test]
    fn bars_show_any_use_and_fill_only_at_the_limit() {
        let cells = [0, 1, 6, 12, 19, 50, 99, 100, 105].map(|percent| filled_cells(percent, 10));
        assert_eq!(cells, [0, 1, 1, 1, 2, 5, 9, 10, 10]);
        assert_eq!([0, 1].map(|width| filled_cells(50, width)), [0, 1]);
    }
}
