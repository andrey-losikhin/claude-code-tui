#[macro_use]
mod i18n;

mod app;
mod chat_panel;
mod chat_search;
mod codex;
mod commands;
mod config;
mod events;
mod flow;
mod help;
mod new_chat;
mod notes;
mod open_chats;
mod project;
mod pty;
mod runtime;
mod saved_workspaces;
mod search;
mod sessions;
mod theme;
mod ui;
mod workspace;

use crossterm::cursor::SetCursorStyle;
use std::io;

use app::{AppAction, FocusPanel};
use crossterm::event::KeyCode;
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind, MouseButton, MouseEvent,
    MouseEventKind,
};
use runtime::{Runtime, View};
use std::time::{Duration, Instant};

fn main() -> io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    if let Some(mode) = args.next()
        && (mode == "--tui-hook" || mode == "--tui-usage")
    {
        if let Some(path) = args.next() {
            events::emit_hook(std::path::Path::new(&path), mode == "--tui-usage");
        }
        return Ok(());
    }
    let mut terminal = ratatui::try_init()?;
    let mut terminal_guard = TerminalRestoreGuard {
        enhanced: false,
        cursor_color: None,
    };
    if crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false) {
        crossterm::execute!(
            io::stdout(),
            event::PushKeyboardEnhancementFlags(
                event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
            )
        )?;
        terminal_guard.enhanced = true;
    }
    crossterm::execute!(
        io::stdout(),
        EnableMouseCapture,
        event::EnableBracketedPaste
    )?;
    i18n::init(config::load().0.language.as_deref());
    let mut app = app::App::load();
    let theme = theme::Theme::from_environment();
    let bridge = match events::EventBridge::new() {
        Ok(bridge) => Some(bridge),
        Err(error) => {
            app.status = trf!(
                "События CLI недоступны, статус неизвестен: {error}",
                "CLI events are unavailable, status unknown: {error}"
            );
            None
        }
    };
    let mut rt = Runtime {
        app,
        bridge,
        processes: pty::PtyManager::default(),
        notes: notes::NotesManager::default(),
        workspace_manager: saved_workspaces::Manager::new(config::open_chats_dir()),
        output_viewer: pty::PtyManager::default(),
        tools: pty::PtyManager::default(),
        output_snapshot: None,
        search_worker: search::SearchWorker::new(),
        search_query_sent: String::new(),
        clipboard: Clipboard::new(),
        notifier: events::Notifier::new(),
        codex_events: Vec::new(),
        selected_fragment: None,
        previous_chat: None,
        tracked_chat: None,
        chat_panel: None,
        chat_selection_enabled: true,
        mouse_layout: ui::MouseLayout::default(),
        leader: false,
        menu_key: None,
        layout_drag: None,
        file_click: false,
        copy_buttons: Vec::new(),
    };
    rt.processes.hook_settings = rt.bridge.as_ref().map(|bridge| bridge.settings.clone());
    let mut last_cursor_style = None;

    let mut last_history_refresh = Instant::now();
    let mut redraw = true;
    let mut key_pending = false;
    let mut last_draw = Instant::now();
    let ui = std::thread::current();
    let (tx, rx) = std::sync::mpsc::sync_channel(256);
    std::thread::spawn(move || {
        loop {
            let input = event::read();
            let failed = input.is_err();
            if tx.send(input).is_err() {
                break;
            }
            ui.unpark();
            if failed {
                break;
            }
        }
    });
    let mut inputs = None;
    let mut perf = project::Performance::default();
    while !rt.app.should_quit {
        redraw |= rt.processes.expire_copy();
        redraw |= rt.output_viewer.expire_copy();
        redraw |= rt.report_copies();
        redraw |= rt.tools.drain_output();
        rt.tools.remove_stopped();
        redraw |= rt.output_viewer.drain_output();
        rt.output_viewer.remove_stopped();
        if rt.output_viewer.active_id().is_none() {
            drop(rt.output_snapshot.take());
        }
        let completed = rt.processes.drain_output();
        redraw |= rt.apply_events();
        if rt.dialogue_visible()
            && let Some(id) = rt.processes.active_id()
        {
            rt.app.activity.unread.remove(id);
        }
        let active_finished = rt
            .processes
            .active_id()
            .is_some_and(|id| !rt.processes.is_running(id));
        rt.processes.remove_stopped();
        rt.app
            .activity
            .retain_running(|id| rt.processes.is_running(id));
        if active_finished && !rt.notes.exit_requested {
            rt.app.focus_projects();
            rt.app.selected_session = None;
            rt.app.status = tr!(
                "CLI завершён · чат убран из открытых",
                "The CLI exited · chat removed from the open list"
            )
            .to_owned();
        }
        if completed
            || (!rt.app.input_active() && last_history_refresh.elapsed() >= Duration::from_secs(2))
        {
            rt.app.activity.refresh_limits();
            rt.app.sync_live_sessions(&rt.processes.open_sessions());
            last_history_refresh = Instant::now();
        }
        let mut bound = Vec::new();
        let loading = rt.app.history_loading;
        let history_polled = rt.app.poll_history(&mut rt.processes, |old, new| {
            for id in [&mut rt.tracked_chat, &mut rt.previous_chat] {
                if id.as_deref() == Some(old) {
                    *id = Some(new.to_owned());
                }
            }
            bound.push(new.to_owned());
            rt.tools.rebind_tool(old, new);
            if let Some(panel) = &mut rt.chat_panel {
                panel.rebind(old, new);
            }
        });
        if loading && !rt.app.history_loading {
            rt.workspace_manager.check_last(&rt.app);
            let last = rt.workspace_manager.last_chats();
            if last > 0 && rt.processes.running_ids().is_empty() {
                rt.app.status.push_str(&trf!(
                    " · прошлые чаты: {last}, Alt+O открыть",
                    " · previous chats: {last}, Alt+O to open"
                ));
            }
            // An open search was built without the saved chats.
            rt.search_query_sent.clear();
        }
        // An unchanged history still matters below: hooks may arrive after it was read.
        let history_updated = history_polled.is_some();
        if history_updated {
            for session in &rt.app.sessions {
                if let Some(snap) = &session.codex
                    && rt.processes.is_running(&session.id)
                    && let Some(event) =
                        rt.app
                            .activity
                            .codex_update(&session.id, snap, bound.contains(&session.id))
                {
                    rt.codex_events.push(event);
                }
            }
        }
        // Closing notes on the way out must not change what the next run offers.
        if !rt.notes.exit_requested {
            rt.workspace_manager
                .record(&rt.app, &rt.processes, &rt.notes);
        }
        let theme = theme.for_chat(rt.processes.active_id());
        redraw |= history_polled == Some(true);
        if rt.app.armed.as_ref().is_some_and(|arm| {
            rt.processes.active_id() != Some(&arm.id) || !rt.processes.is_running(&arm.id)
        }) {
            rt.app.armed = None;
        }
        rt.workspace_manager.cancel_if_needed(&rt.notes);
        if rt.notes.sync(rt.processes.active_id()) {
            if !rt.workspace_manager.finish(
                &mut rt.app,
                &mut rt.processes,
                &mut rt.notes,
                terminal.size()?.into(),
            ) {
                rt.app.should_quit = true;
            }
            continue;
        }
        if rt.app.focused_panel == FocusPanel::Notes && !rt.notes.is_visible() {
            rt.app.focused_panel = if rt.processes.active_id().is_some() {
                FocusPanel::Dialogue
            } else {
                FocusPanel::Projects
            };
        }
        rt.sync_search();
        let current_chat = rt.processes.active_id().map(str::to_owned);
        if current_chat != rt.tracked_chat {
            rt.app.agent_scroll = 0;
            rt.selected_fragment = None;
            if rt.tracked_chat.is_some() {
                rt.previous_chat = rt.tracked_chat.take();
            }
            rt.tracked_chat = current_chat;
        }
        let terminal_size = terminal.size()?;
        let bounds = ratatui::layout::Rect::new(0, 0, terminal_size.width, terminal_size.height);
        rt.output_viewer.resize(bounds);
        rt.tools.resize(bounds);
        if rt.app.layout().project_visible {
            redraw |= rt.app.project.update(rt.processes.active_project_path());
        }
        if rt.app.layout().monitor_visible {
            perf.update(&mut rt.app.performance);
        } else {
            rt.app.performance.clear();
        }
        let (chat_area, note_area) = ui::configured_dialog_areas(
            bounds,
            rt.notes.is_visible() && !rt.app.maximized,
            &rt.app.layout(),
        );
        let view = View {
            bounds,
            chat_area,
            note_area,
        };
        // Consume queued picker keys (especially Esc) before accepting a Git result.
        if inputs.is_none() {
            inputs = rx.try_recv().ok();
        }
        if inputs.is_none()
            && let Some(dialog) = &mut rt.app.new_chat_dialog
            && let Some(rx) = &dialog.worktree
            && let Ok(result) = rx.try_recv()
        {
            dialog.worktree = None;
            redraw = true;
            match result {
                Ok(project_path) => {
                    dialog.projects.insert(0, project_path.clone());
                    dialog.selected = 0;
                    start_cli_action(
                        AppAction::NewChat {
                            project_path,
                            model: rt.app.current_model(),
                        },
                        &mut rt.processes,
                        &mut rt.app,
                        chat_area,
                    )?;
                }
                Err(e) => dialog.error = Some(e.to_string()),
            }
        }
        if history_updated
            && rt.dialogue_visible()
            && !rt.leader
            && inputs.is_none()
            && !rt.notes.exit_requested
            && let Some(due) = flow::pending(&rt.app, rt.processes.active_id())
            && {
                inputs = rx.try_recv().ok();
                inputs.is_none()
            }
        {
            rt.app.armed = None;
            match due {
                Ok((path, slug, to_codex)) => start_cli_action(
                    AppAction::Flow(path, slug, to_codex, None, String::new()),
                    &mut rt.processes,
                    &mut rt.app,
                    chat_area,
                )?,
                Err(reason) => rt.app.status = reason.to_owned(),
            }
        }
        rt.processes.resize(chat_area);
        if let Some(area) = note_area {
            rt.notes.resize(area);
        }
        let fresh = rt.processes.take_fresh_output()
            | rt.tools.take_fresh_output()
            | rt.output_viewer.take_fresh_output()
            | rt.notes.take_fresh_output();
        // Keep dirty state until the frame is published. Drain queued keys without
        // paying for a full draw per key or mouse motion, but keep rendering during sustained input.
        let refresh_ms = if rt.app.popup.is_some() || rt.notes.exit_requested {
            250
        } else {
            1000
        };
        redraw |= fresh || completed || last_draw.elapsed() >= Duration::from_millis(refresh_ms);
        let batching = redraw
            && key_pending
            && last_draw.elapsed() < Duration::from_millis(16)
            && inputs.is_some();
        if redraw && !batching {
            redraw = false;
            last_draw = Instant::now();
            perf.frames += 1;
            rt.processes
                .sync_titles(|id| rt.app.title_for_id(id).map(str::to_owned));
            crossterm::queue!(io::stdout(), crossterm::terminal::BeginSynchronizedUpdate)?;
            terminal.draw(|frame| rt.draw(frame, theme, view))?;
            crossterm::execute!(io::stdout(), crossterm::terminal::EndSynchronizedUpdate)?;
        }

        let mut orange_cursor = false;
        let cursor_style = if rt.tools.active_id().is_some() {
            rt.tools.active_cursor_style()
        } else if rt.app.popup.is_some() || rt.app.help_visible || rt.app.input_active() {
            SetCursorStyle::DefaultUserShape
        } else if rt.output_viewer.active_id().is_some() {
            rt.output_viewer.active_cursor_style()
        } else {
            match rt.app.focused_panel {
                FocusPanel::Notes if rt.notes.is_visible() && !rt.app.maximized => {
                    rt.notes.cursor_style()
                }
                FocusPanel::Dialogue => {
                    orange_cursor = theme.with_orange(rt.app.orange_accent()).orange_enabled()
                        && rt.processes.active_cursor().is_some();
                    rt.processes.active_cursor_style()
                }
                _ => SetCursorStyle::DefaultUserShape,
            }
        };
        terminal_guard.set_cursor_color(
            orange_cursor.then(|| rt.processes.active_id().is_some_and(codex::is_codex)),
        )?;
        if last_cursor_style != Some(cursor_style) {
            crossterm::execute!(io::stdout(), cursor_style)?;
            last_cursor_style = Some(cursor_style);
        }

        if inputs.is_none()
            && !rt.processes.has_backlog()
            && !rt.output_viewer.has_backlog()
            && !rt.tools.has_backlog()
        {
            // Periodic fallback for socket hooks, history and synchronized frame expiry.
            std::thread::park_timeout(Duration::from_millis(50));
        }
        if let Some(input) = inputs.take().or_else(|| rx.try_recv().ok()) {
            redraw = true;
            let input = input?;
            if rt
                .app
                .new_chat_dialog
                .as_ref()
                .is_some_and(|d| d.worktree.is_some())
            {
                if matches!(input,Event::Key(k) if k.code==KeyCode::Esc && k.kind==KeyEventKind::Press)
                {
                    rt.app.new_chat_dialog = None;
                    rt.app.status = tr!(
                        "Git продолжает работу · проверьте git worktree list",
                        "Git is still running · check git worktree list"
                    )
                    .into();
                }
                continue;
            }
            key_pending = matches!(
                input,
                Event::Key(_)
                    | Event::Mouse(crossterm::event::MouseEvent {
                        kind: MouseEventKind::Drag(_) | MouseEventKind::Moved,
                        ..
                    })
            );
            rt.handle_input(input, view)?;
        }
    }

    Ok(())
}

/// The next open chat after the active one with an unread reply or a permission request.
fn next_waiting(
    app: &app::App,
    processes: &pty::PtyManager,
) -> Option<(String, std::path::PathBuf)> {
    let mut sessions = processes.open_sessions();
    let start = sessions.iter().position(|s| s.active).map_or(0, |i| i + 1);
    sessions.rotate_left(start);
    sessions
        .into_iter()
        .find(|s| open_chats::waiting(app, s))
        .map(|s| (s.id, s.project_path))
}

fn close_chat(app: &mut app::App, processes: &mut pty::PtyManager) {
    let result = processes.close_active();
    if matches!(result, Ok(Some(_))) {
        app.sync_live_sessions(&processes.open_sessions());
        app.selected_session = None;
    }
    app.focus_projects();
    app.status = match result {
        Ok(Some(_)) => tr!(
            "Чат закрыт; сессию можно открыть снова",
            "Chat closed; the session can be opened again"
        )
        .to_owned(),
        Ok(None) => tr!("Нет открытого чата", "No open chat").to_owned(),
        Err(error) => trf!(
            "Не удалось закрыть чат: {error}",
            "Could not close the chat: {error}"
        ),
    };
}

fn focus_numbered_panel(
    panel: FocusPanel,
    app: &mut app::App,
    processes: &pty::PtyManager,
    notes: &mut notes::NotesManager,
    bounds: ratatui::layout::Rect,
) {
    app.cancel_input_modes();
    app.popup = None;
    app.help_visible = false;
    notes.cancel_exit();
    match panel {
        FocusPanel::Projects => app.focus_projects(),
        FocusPanel::OpenSessions => {
            app.show_sidebar();
            app.focused_panel = panel;
        }
        FocusPanel::Dialogue => app.focused_panel = panel,
        FocusPanel::Notes => {
            if let (Some(id), Some(project)) =
                (processes.active_id(), processes.active_project_path())
            {
                app.maximized = false;
                let area = ui::configured_dialog_areas(bounds, true, &app.layout())
                    .1
                    .unwrap_or(bounds);
                match notes.open(id, project, area) {
                    Ok(()) => app.focused_panel = panel,
                    Err(error) => {
                        app.status = trf!(
                            "Не удалось открыть заметку: {error}",
                            "Could not open the note: {error}"
                        )
                    }
                }
            } else {
                app.status = tr!(
                    "Alt+4: сначала откройте чат для заметки",
                    "Alt+4: open a chat first to use its note"
                )
                .into();
            }
        }
    }
}

fn adjacent_panel(panel: FocusPanel, key: KeyCode, note: bool) -> FocusPanel {
    use FocusPanel::*;
    match (panel, key) {
        (Dialogue, KeyCode::Left) => Projects,
        (Notes, KeyCode::Left) => OpenSessions,
        (Projects, KeyCode::Right) => Dialogue,
        (OpenSessions, KeyCode::Right) if note => Notes,
        (OpenSessions, KeyCode::Right) => Dialogue,
        (Projects, KeyCode::Down) => OpenSessions,
        (OpenSessions, KeyCode::Up) => Projects,
        (Dialogue, KeyCode::Down) if note => Notes,
        (Notes, KeyCode::Up) => Dialogue,
        _ => panel,
    }
}

fn list_row(mouse: MouseEvent, area: ratatui::layout::Rect, offset: usize) -> Option<usize> {
    let inner = area.inner(ratatui::layout::Margin::new(1, 1));
    inner
        .contains((mouse.column, mouse.row).into())
        .then(|| offset + usize::from(mouse.row - inner.y))
}

fn handle_mouse(
    mouse: MouseEvent,
    layout: &ui::MouseLayout,
    chat: ratatui::layout::Rect,
    note: Option<ratatui::layout::Rect>,
    app: &mut app::App,
    processes: &mut pty::PtyManager,
    notes: &mut notes::NotesManager,
) -> io::Result<()> {
    let click = mouse.kind == MouseEventKind::Down(MouseButton::Left);
    let scroll = match mouse.kind {
        MouseEventKind::ScrollUp => Some(KeyCode::Up),
        MouseEventKind::ScrollDown => Some(KeyCode::Down),
        _ => None,
    };
    if app.help_visible {
        if let Some(key) = scroll {
            let _ = app.handle_key(key);
        }
        return Ok(());
    }
    if app.new_chat_dialog.is_some() {
        if let Some((area, offset)) = layout.picker {
            if click {
                if let Some(row) = area
                    .contains((mouse.column, mouse.row).into())
                    .then(|| offset + usize::from(mouse.row - area.y))
                {
                    let dialog = app.new_chat_dialog.as_mut().unwrap();
                    let count = dialog
                        .browser
                        .as_ref()
                        .map(|browser| {
                            1 + usize::from(browser.has_parent()) + browser.children.len()
                        })
                        .unwrap_or(dialog.projects.len() + 1);
                    if row < count {
                        if let Some(browser) = &mut dialog.browser {
                            browser.selected = row;
                        } else {
                            dialog.selected = row;
                        }
                        if let Some(action) = app.handle_key(KeyCode::Enter) {
                            start_cli_action(action, processes, app, chat)?;
                        }
                    }
                }
            } else if area.contains((mouse.column, mouse.row).into())
                && let Some(key) = scroll
            {
                let _ = app.handle_key(key);
            }
        }
        return Ok(());
    }
    if app.input_active() {
        return Ok(());
    }
    let point = (mouse.column, mouse.row).into();
    if layout.projects.contains(point) {
        if click {
            app.focus_projects();
            if let Some(row) = list_row(mouse, layout.projects, layout.project_offset)
                .filter(|row| *row < app.rows.len())
            {
                app.selected_row = Some(row);
                if let Some(action) = app.handle_key(KeyCode::Enter) {
                    start_cli_action(action, processes, app, chat)?;
                }
            }
        } else if let Some(key) = scroll {
            app.focus_projects();
            let _ = app.handle_key(key);
        }
    } else if layout.sessions.contains(point) {
        if click {
            app.focused_panel = FocusPanel::OpenSessions;
            if let Some(row) = list_row(mouse, layout.sessions, layout.session_offset)
                && let open = processes.open_sessions()
                && let Some(open_chats::Row::Chat(index, _)) = open_chats::rows(app, &open).get(row)
                && let Some(session) = open.get(*index)
            {
                processes.select_active(Some(&session.id));
                app.select_session_id(processes.active_id(), processes.active_project_path());
            }
        } else if let Some(key) = scroll {
            processes.cycle(key == KeyCode::Up);
            app.select_session_id(processes.active_id(), processes.active_project_path());
        }
    } else if chat.contains(point) {
        if click {
            app.focused_panel = FocusPanel::Dialogue;
            notes.cancel_exit();
        }
        if let Err(error) = processes.send_mouse(mouse, chat) {
            app.status = trf!("Ошибка мыши CLI: {error}", "CLI mouse error: {error}");
        }
    } else if let Some(area) = note.filter(|area| area.contains(point)) {
        if click {
            app.focused_panel = FocusPanel::Notes;
        }
        if let Err(error) = notes.send_mouse(mouse, area) {
            app.status = trf!("Ошибка мыши nvim: {error}", "nvim mouse error: {error}");
        }
    }
    Ok(())
}

/// Asks before an exit that would stop working chats.
fn confirm_app_exit(
    app: &mut app::App,
    processes: &pty::PtyManager,
    notes: &mut notes::NotesManager,
    tools: &mut pty::PtyManager,
) {
    let working = processes
        .running_ids()
        .iter()
        .filter(|id| app.activity.states.get(*id) == Some(&events::Status::Working))
        .count();
    // Open project editors are shown first and block the exit anyway.
    if working == 0 || !tools.running_ids().is_empty() {
        request_app_exit(app, notes, tools);
        return;
    }
    app.should_quit = false;
    app.cancel_input_modes();
    app.help_visible = false;
    let mut popup = workspace::Popup::new(
        workspace::Kind::Exit,
        vec![workspace::Entry {
            label: trf!(
                "Выйти и остановить работающие чаты: {working}",
                "Quit and stop working chats: {working}"
            ),
            target: workspace::Target::Exit,
        }],
    );
    popup.hint = tr!("Enter выйти", "Enter to quit").into();
    app.popup = Some(popup);
}

fn request_app_exit(
    app: &mut app::App,
    notes: &mut notes::NotesManager,
    tools: &mut pty::PtyManager,
) {
    if let Some(id) = tools.running_ids().first() {
        app.should_quit = false;
        tools.select_active(Some(id));
        return;
    }
    app.cancel_input_modes();
    app.help_visible = false;
    match notes.request_exit() {
        Ok(ready) => {
            app.should_quit = ready;
            if !ready {
                app.maximized = false;
                app.focused_panel = FocusPanel::Notes;
                app.status = tr!(
                    "Выход: подтвердите сохранение в nvim · Alt+↑ отменить выход",
                    "Quitting: confirm saving in nvim · Alt+↑ cancel"
                )
                .to_owned();
            }
        }
        Err(error) => {
            app.should_quit = false;
            app.focused_panel = FocusPanel::Notes;
            app.status = trf!(
                "Не удалось завершить nvim: {error}",
                "Could not stop nvim: {error}"
            );
        }
    }
}

struct TerminalRestoreGuard {
    enhanced: bool,
    cursor_color: Option<bool>,
}

impl TerminalRestoreGuard {
    fn set_cursor_color(&mut self, color: Option<bool>) -> io::Result<()> {
        use std::io::Write;
        if color == self.cursor_color {
            return Ok(());
        }
        let mut out = io::stdout().lock();
        let sequence: &[u8] = if color == Some(true) {
            b"\x1b]12;#73E2B8\x1b\\"
        } else if color.is_some() {
            b"\x1b]12;#D97757\x1b\\"
        } else {
            b"\x1b]112\x1b\\"
        };
        out.write_all(sequence)?;
        self.cursor_color = color;
        out.flush()
    }
}

struct OutputSnapshot {
    path: std::path::PathBuf,
}

fn copy_selection(text: String, clipboard: &Clipboard, source: &mut pty::PtyManager) {
    if text.is_empty() {
        source.clear_selection();
    } else {
        clipboard.copy(text, false);
    }
}

struct Copied {
    text: String,
    command: bool,
    done: bool,
}

impl Copied {
    /// Runs on the UI thread: OSC 52 must not split a frame being drawn.
    fn finish(&self) -> io::Result<bool> {
        use std::io::Write;
        if !self.done {
            let encoded = clipboard_base64(self.text.as_bytes());
            let mut stdout = io::stdout().lock();
            write!(stdout, "\x1b]52;c;{encoded}\x07")?;
            stdout.flush()?;
        }
        Ok(self.done)
    }
}

/// Copy programs can take a while to exit, so they never run on the UI thread.
struct Clipboard {
    jobs: Option<std::sync::mpsc::Sender<(String, bool)>>,
    results: std::sync::mpsc::Receiver<Copied>,
}

impl Clipboard {
    fn new() -> Self {
        let ui = std::thread::current();
        let (jobs, queue) = std::sync::mpsc::channel::<(String, bool)>();
        let (sender, results) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for (text, command) in queue {
                let done = run_copy_program(&text);
                if sender
                    .send(Copied {
                        text,
                        command,
                        done,
                    })
                    .is_err()
                {
                    break;
                }
                ui.unpark();
            }
        });
        Self {
            jobs: Some(jobs),
            results,
        }
    }

    fn copy(&self, text: String, command: bool) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send((text, command));
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // Let a copy made right before exit reach the clipboard.
        drop(self.jobs.take());
        while let Ok(copied) = self.results.recv_timeout(Duration::from_secs(1)) {
            let _ = copied.finish();
        }
    }
}

fn run_copy_program(text: &str) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};
    for (program, args) in [
        ("wl-copy", vec!["--type", "text/plain;charset=utf-8"]),
        ("xclip", vec!["-selection", "clipboard", "-in"]),
        ("xsel", vec!["--clipboard", "--input"]),
    ] {
        let Ok(mut child) = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        let result = child.stdin.take().unwrap().write_all(text.as_bytes());
        if child.wait().is_ok_and(|status| status.success()) && result.is_ok() {
            return true;
        }
    }
    false
}

fn clipboard_base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::new();
    for chunk in bytes.chunks(3) {
        let bits = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        result.push(ALPHABET[((bits >> 18) & 63) as usize] as char);
        result.push(ALPHABET[((bits >> 12) & 63) as usize] as char);
        result.push(if chunk.len() > 1 {
            ALPHABET[((bits >> 6) & 63) as usize] as char
        } else {
            '='
        });
        result.push(if chunk.len() > 2 {
            ALPHABET[(bits & 63) as usize] as char
        } else {
            '='
        });
    }
    result
}

impl OutputSnapshot {
    fn create(text: &str) -> io::Result<Self> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let path =
            std::env::temp_dir().join(format!("vertuhai-output-{}.txt", uuid::Uuid::new_v4()));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let snapshot = Self { path };
        file.write_all(text.as_bytes())?;
        Ok(snapshot)
    }
}

impl Drop for OutputSnapshot {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Drop for TerminalRestoreGuard {
    fn drop(&mut self) {
        let _ = self.set_cursor_color(None);
        if self.enhanced {
            let _ = crossterm::execute!(io::stdout(), event::PopKeyboardEnhancementFlags);
        }
        let _ = crossterm::execute!(
            io::stdout(),
            DisableMouseCapture,
            event::DisableBracketedPaste,
            SetCursorStyle::DefaultUserShape
        );
        let _ = ratatui::try_restore();
    }
}

fn start_cli_action(
    action: AppAction,
    processes: &mut pty::PtyManager,
    app: &mut app::App,
    area: ratatui::layout::Rect,
) -> io::Result<()> {
    // Two state files are ambiguous: ask before anything, an armed handoff included, changes.
    if let AppAction::Flow(path, slug, codex, None, message) = &action
        && let Some(popup) = flow::choose_state(path, slug, *codex, message)
    {
        app.popup = Some(popup);
        return Ok(());
    }
    if let AppAction::Review(path, slug, review, message) = &action
        && let Some(popup) = flow::confirm_review(path, slug, *review, message)
    {
        app.popup = Some(popup);
        return Ok(());
    }
    let is_codex = match &action {
        AppAction::Review(_, _, review, _) => review.to_codex(),
        AppAction::NewChat { .. } => app.new_chat_dialog.as_ref().is_some_and(|d| d.codex),
        AppAction::Resume { id, .. } => codex::is_codex(id),
        AppAction::Flow(_, _, codex, ..) => *codex,
    };
    let new_project = match &action {
        AppAction::NewChat { project_path, .. } => Some(project_path.clone()),
        _ => None,
    };
    let result = match action {
        AppAction::Review(path, slug, review, message) => {
            let prompt = flow::with_message(flow::review_prompt(&slug, review), &message);
            app.armed = None;
            let result = processes.start(
                None,
                trf!("ревью · {slug}", "review · {slug}"),
                &path,
                if is_codex {
                    pty::Launch::Codex(Some(&prompt))
                } else {
                    pty::Launch::Prompt(&prompt)
                },
                if is_codex {
                    app.codex_model().map(str::to_owned)
                } else {
                    app.current_model()
                }
                .as_deref(),
                area,
            );
            if result.is_ok() {
                match review {
                    flow::Review::Start { round, .. } => app.reviews.insert((path, slug), round),
                    flow::Review::Return { .. } => app.reviews.remove(&(path, slug)),
                };
            }
            result
        }
        AppAction::Flow(path, slug, to_codex, source, message) => {
            let prompt = if to_codex {
                match flow::prompt(&path, &slug, true, source) {
                    Ok(s) => Some(flow::with_message(s, &message)),
                    Err(e) => {
                        app.status = e.to_string();
                        return Ok(());
                    }
                }
            } else {
                None
            };
            app.armed = None;
            processes.start(
                None,
                format!("z-flow · {slug}"),
                &path,
                if to_codex {
                    pty::Launch::Codex(prompt.as_deref())
                } else {
                    pty::Launch::Flow(&slug, source, &message)
                },
                if to_codex {
                    app.codex_model().map(str::to_owned)
                } else {
                    app.current_model()
                }
                .as_deref(),
                area,
            )
        }
        AppAction::Resume {
            id,
            project_path,
            model,
        } => processes.start(
            Some(&id),
            app.display_title_for_id(&id),
            &project_path,
            pty::Launch::Resume(&id),
            if codex::is_codex(&id) {
                app.codex_model()
            } else {
                model.as_deref()
            },
            area,
        ),
        AppAction::NewChat {
            project_path,
            model,
        } => {
            let title = project_path
                .file_name()
                .map(std::path::Path::new)
                .map(new_chat::display_path)
                .unwrap_or_else(|| tr!("Новый чат", "New chat").to_owned());
            processes.start(
                None,
                trf!("Новый чат · {title}", "New chat · {title}"),
                &project_path,
                if is_codex {
                    pty::Launch::Codex(None)
                } else {
                    pty::Launch::New
                },
                if is_codex {
                    app.codex_model()
                } else {
                    model.as_deref()
                },
                area,
            )
        }
    };
    match result {
        Ok(id) => {
            app.sync_live_sessions(&processes.open_sessions());
            let config_warning = new_project.and_then(|path| app.finish_new_chat(path));
            app.select_session_id(Some(&id), processes.active_project_path());
            app.focused_panel = FocusPanel::Dialogue;
            app.status = tr!(
                "CLI-сессия открыта · Alt+стрелки панели · Alt+X закрыть",
                "CLI session open · Alt+arrows panels · Alt+X close"
            )
            .to_owned();
            if let Some(warning) = config_warning {
                app.status.push_str(&format!(" · {warning}"));
            }
        }
        Err(error) => {
            app.status = trf!(
                "Не удалось открыть {}: {error}",
                "Could not open {}: {error}",
                if is_codex { "Codex" } else { "Claude Code" }
            );
            if let Some(dialog) = &mut app.new_chat_dialog {
                dialog.error = Some(app.status.clone());
            }
        }
    }
    Ok(())
}

fn forward_viewer(
    input: Event,
    output_viewer: &mut pty::PtyManager,
    bounds: ratatui::layout::Rect,
    app: &mut app::App,
) {
    let result = match input {
        Event::Key(key) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
            output_viewer.send_key(key)
        }
        Event::Paste(text) => output_viewer.send_paste(&text),
        Event::Mouse(mouse) => output_viewer.send_mouse(mouse, bounds),
        _ => Ok(()),
    };
    if let Err(error) = result {
        app.status = trf!(
            "Ошибка просмотра вывода: {error}",
            "Output viewer error: {error}"
        );
    }
}

#[cfg(test)]
mod input_tests {
    use super::*;

    #[test]
    fn clipboard_encoding_is_valid_for_padding_and_unicode() {
        assert_eq!(clipboard_base64(b""), "");
        assert_eq!(clipboard_base64(b"f"), "Zg==");
        assert_eq!(clipboard_base64(b"fo"), "Zm8=");
        assert_eq!(clipboard_base64(b"foo"), "Zm9v");
        assert_eq!(clipboard_base64("я\n".as_bytes()), "0Y8K");
    }

    #[test]
    fn output_snapshot_is_private_and_removed_on_drop() {
        use std::os::unix::fs::PermissionsExt;
        let snapshot = OutputSnapshot::create("output\n").unwrap();
        let path = snapshot.path.clone();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "output\n");
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        drop(snapshot);
        assert!(!path.exists());
    }
    #[test]
    fn directional_navigation_and_scrolled_rows() {
        assert_eq!(
            adjacent_panel(FocusPanel::Dialogue, KeyCode::Left, false),
            FocusPanel::Projects
        );
        assert_eq!(
            adjacent_panel(FocusPanel::Projects, KeyCode::Down, false),
            FocusPanel::OpenSessions
        );
        assert_eq!(
            adjacent_panel(FocusPanel::OpenSessions, KeyCode::Right, true),
            FocusPanel::Notes
        );
        assert_eq!(
            adjacent_panel(FocusPanel::Notes, KeyCode::Up, true),
            FocusPanel::Dialogue
        );
        assert_eq!(
            adjacent_panel(FocusPanel::Dialogue, KeyCode::Down, false),
            FocusPanel::Dialogue
        );
        let area = ratatui::layout::Rect::new(0, 0, 40, 10);
        let mouse = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 2,
            row: 3,
            modifiers: crossterm::event::KeyModifiers::NONE,
        };
        assert_eq!(list_row(mouse, area, 7), Some(9));
        assert_eq!(list_row(MouseEvent { column: 0, ..mouse }, area, 7), None);
    }
}
