//! State of the running TUI and the steps of its event loop.
use crate::app::{AppAction, FocusPanel};
use crate::{
    Clipboard, OutputSnapshot, adjacent_panel, close_chat, confirm_app_exit, copy_selection,
    focus_numbered_panel, forward_viewer, handle_mouse, next_waiting, request_app_exit,
    start_cli_action,
};
use crate::{
    app, chat_panel, chat_search, codex, commands, events, flow, notes, open_chats, pty,
    saved_workspaces, search, theme, ui, workspace,
};
use crossterm::event::{
    Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use std::io;

/// Areas of the current frame, including the borders of the panels.
#[derive(Clone, Copy)]
pub struct View {
    pub bounds: ratatui::layout::Rect,
    pub chat_area: ratatui::layout::Rect,
    pub note_area: Option<ratatui::layout::Rect>,
}

pub struct Runtime {
    pub app: app::App,
    pub processes: pty::PtyManager,
    pub notes: notes::NotesManager,
    pub workspace_manager: saved_workspaces::Manager,
    pub output_viewer: pty::PtyManager,
    pub tools: pty::PtyManager,
    pub output_snapshot: Option<OutputSnapshot>,
    pub search_worker: search::SearchWorker,
    pub search_query_sent: String,
    pub clipboard: Clipboard,
    pub notifier: events::Notifier,
    pub bridge: Option<events::EventBridge>,
    pub codex_events: Vec<events::HookEvent>,
    pub selected_fragment: Option<String>,
    pub previous_chat: Option<String>,
    pub tracked_chat: Option<String>,
    pub chat_panel: Option<chat_panel::Panel>,
    pub chat_selection_enabled: bool,
    pub mouse_layout: ui::MouseLayout,
    pub leader: bool,
    pub menu_key: Option<KeyCode>,
    pub layout_drag: Option<u8>,
    pub file_click: bool,
    pub copy_buttons: Vec<(u16, u16, pty::CopyBlock)>,
}

impl Runtime {
    /// Shows results of finished clipboard commands.
    pub fn report_copies(&mut self) -> bool {
        let mut redraw = false;
        while let Ok(copied) = self.clipboard.results.try_recv() {
            redraw = true;
            let result = copied.finish();
            if copied.command
                && let Some(popup) = &mut self.app.popup
            {
                popup.hint = match result {
                    Ok(true) => tr!("Команда скопирована", "Command copied").into(),
                    Ok(false) => tr!(
                        "Команда отправлена через OSC 52",
                        "Command sent through OSC 52"
                    )
                    .into(),
                    Err(e) => trf!("Ошибка копирования: {e}", "Copy error: {e}"),
                };
            } else {
                self.app.status = match result {
                    Ok(true) => tr!(
                        "Выделенный текст чата скопирован",
                        "Selected chat text copied"
                    )
                    .to_owned(),
                    Ok(false) => tr!(
                        "Текст чата отправлен в буфер обмена терминала (OSC 52)",
                        "Chat text sent to the terminal clipboard (OSC 52)"
                    )
                    .to_owned(),
                    Err(error) => trf!(
                        "Не удалось скопировать текст: {error}",
                        "Could not copy the text: {error}"
                    ),
                };
            }
        }
        redraw
    }

    /// The active chat is on the screen and nothing covers it.
    pub fn dialogue_visible(&self) -> bool {
        self.chat_panel.is_none()
            && self.app.focused_panel == FocusPanel::Dialogue
            && !self.app.input_active()
            && !self.app.help_visible
            && self.app.popup.is_none()
            && self.tools.active_id().is_none()
            && self.output_viewer.active_id().is_none()
    }

    /// Applies hook events of running chats: activity, limits and notifications.
    pub fn apply_events(&mut self) -> bool {
        let mut redraw = false;
        let events: Vec<_> = self
            .bridge
            .iter()
            .flat_map(|b| b.drain())
            .filter(|e| !codex::is_codex(&e.session_id))
            .chain(self.codex_events.drain(..))
            .collect();

        for event in events {
            self.app.activity.observe_limits(&event);
            if self.processes.is_running(&event.session_id) {
                redraw = true;
                let visible = self.dialogue_visible()
                    && self.processes.active_id() == Some(event.session_id.as_str());
                let id = event.session_id.clone();
                if let Some(arm) = &mut self.app.armed
                    && arm.id == id
                {
                    if event.hook_event_name == "Stop" {
                        arm.stopped = true;
                    }
                    if event.hook_event_name == "UserPromptSubmit" {
                        arm.stopped = false;
                    }
                }
                if self.app.activity.apply(event, visible) {
                    let (desktop, sound) = self.app.notification_settings();
                    if let Some(chat) = self
                        .processes
                        .open_sessions()
                        .iter()
                        .find(|chat| chat.id == id)
                    {
                        self.notifier.notify(
                            desktop,
                            sound,
                            events::notice(
                                codex::is_codex(&id),
                                &chat.project_path,
                                self.app.activity.states[&id],
                            ),
                        );
                    }
                    self.app.status = format!(
                        "{} · {}",
                        self.app.display_title_for_id(&id),
                        self.app.activity.label(&id)
                    );
                }
            }
        }

        redraw
    }

    /// Offers the event to each consumer in turn; `None` means it was used.
    pub fn handle_input(&mut self, input: Event, view: View) -> io::Result<()> {
        let steps = [
            Self::panel_input,
            Self::leader_input,
            Self::popup_input,
            Self::shortcut_input,
            Self::content_input,
        ];
        let mut input = input;
        for step in steps {
            match step(self, input, view)? {
                Some(rest) => input = rest,
                None => return Ok(()),
            }
        }
        match input {
            Event::Mouse(mouse) => self.mouse_input(mouse, view),
            Event::Key(key) => self.key_input(key, view),
            _ => Ok(()),
        }
    }

    /// Restarts the chat search after a query change and shows its results.
    pub fn sync_search(&mut self) {
        if self
            .app
            .popup
            .as_ref()
            .is_some_and(|popup| popup.search.is_some())
        {
            let mut popup = self.app.popup.take().unwrap();
            let all = popup.search.as_ref().is_some_and(|state| state.all);
            let request = format!("{all}:{}", popup.query);
            if request != self.search_query_sent {
                self.search_worker.cancel();
                if let Some(state) = &mut popup.search {
                    state.catalog = chat_search::State::catalog(
                        &self.app.sessions,
                        |id| self.app.display_title_for_id(id),
                        self.notes.catalog(),
                    );
                    state.titles(&popup.query);
                }
                popup.selected = 0;
                popup.hint = tr!("По названиям", "By title").into();
                chat_search::publish(&mut popup);
                if all && !popup.query.trim().is_empty() {
                    let mut sources = search::sources(
                        &self.app.sessions,
                        |id| self.app.display_title_for_id(id),
                        self.notes.catalog(),
                    );
                    if let Some(state) = &popup.search
                        && state.group.is_some()
                    {
                        sources.retain(|s| state.catalog.iter().any(|r| r.id == s.id));
                    }
                    if self
                        .search_worker
                        .request(popup.query.clone(), sources)
                        .is_some()
                    {
                        self.search_query_sent = request;
                        popup.hint = tr!(
                            "Поиск… по сообщениям и заметкам",
                            "Searching… messages and notes"
                        )
                        .into();
                    }
                } else {
                    self.search_query_sent = request;
                    if all {
                        popup.hint = tr!(
                            "Введите запрос для поиска по содержимому",
                            "Type a query to search the content"
                        )
                        .into();
                    }
                }
            }
            if all && let Some(result) = self.search_worker.result() {
                let selected_id = popup
                    .search
                    .as_ref()
                    .and_then(|s| s.rows.get(popup.selected))
                    .map(|r| r.id.clone());
                if let Some(state) = &mut popup.search {
                    state.merge(result.entries, &popup.query);
                    popup.selected = selected_id
                        .and_then(|id| state.rows.iter().position(|r| r.id == id))
                        .unwrap_or(0);
                }
                chat_search::publish(&mut popup);
                popup.hint = trf!(
                    "По всему · {} пропущено{}",
                    "Full content · {} skipped{}",
                    result.skipped,
                    if result.limited {
                        tr!(" · достигнут лимит поиска", " · search limit reached")
                    } else {
                        ""
                    }
                );
            }
            self.app.popup = Some(popup);
        }
    }

    /// The open-chats panel, project tools and keys that nobody else may see.
    fn panel_input(&mut self, mut input: Event, view: View) -> io::Result<Option<Event>> {
        if let Some(panel) = &mut self.chat_panel {
            if let Event::Key(key) = input
                && panel.key(key, &mut self.processes, &self.tools, &mut self.app)
            {
                self.chat_panel = None;
            }
            return Ok(None);
        }
        if self.file_click
            && let Event::Mouse(mouse) = &input
        {
            match mouse.kind {
                MouseEventKind::Up(MouseButton::Left) => {
                    self.file_click = false;
                    return Ok(None);
                }
                MouseEventKind::Drag(MouseButton::Left) => return Ok(None),
                MouseEventKind::Down(_) => self.file_click = false,
                _ => {}
            }
        }
        if let Some(id) = self.tools.active_id() {
            if id != "file"
                && matches!(input,Event::Key(k) if k.kind==KeyEventKind::Press && k.modifiers==KeyModifiers::ALT && matches!(k.code,KeyCode::Char(c) if app::App::shortcut_character(c)=='p'))
            {
                self.tools.select_active(None);
                self.app.project.invalidate();
            } else {
                forward_viewer(input, &mut self.tools, view.bounds, &mut self.app);
            }
            return Ok(None);
        }
        // After the project tools: Neovim there keeps its own Alt+Shift keys.
        if let Event::Key(key) = &mut input {
            *key = commands::panel_arrow(*key);
        }
        // Desktop layout switching can also arrive through enhanced keyboard input.
        if matches!(&input, Event::Key(key) if key.code == KeyCode::Char(' ') && key.modifiers == KeyModifiers::SUPER)
        {
            return Ok(None);
        }
        if let Event::Key(key) = &input
            && matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat)
        {
            self.processes.clear_selection();
            self.output_viewer.clear_selection();
            self.workspace_manager
                .cancel_from_editor_key(key, &self.app, &mut self.notes);
        }

        Ok(Some(input))
    }

    /// The Alt+Space menu.
    fn leader_input(&mut self, mut input: Event, view: View) -> io::Result<Option<Event>> {
        let search = self
            .app
            .popup
            .as_ref()
            .and_then(|p| p.search.as_ref())
            .is_some_and(|s| s.preview.is_none());
        let can_open = self.output_viewer.active_id().is_none()
            && !self.app.help_visible
            && !self.app.input_active()
            && !self.notes.exit_requested
            && (search
                || self
                    .app
                    .popup
                    .as_ref()
                    .is_some_and(|p| p.kind == workspace::Kind::Flows)
                || (self.app.popup.is_none() && self.app.focused_panel != FocusPanel::Notes));
        // A repeat of the menu choice must not become a global shortcut or PTY input.
        if let Event::Key(key) = &input {
            if key.kind == KeyEventKind::Repeat && self.menu_key == Some(key.code) {
                return Ok(None);
            }
            if key.kind == KeyEventKind::Press || self.menu_key == Some(key.code) {
                self.menu_key = None;
            }
        }
        // Keep a held Alt local to the visible menu (especially X, normally close).
        if self.leader
            && let Event::Key(key) = &mut input
            && key.modifiers.contains(KeyModifiers::ALT)
            && let KeyCode::Char(ch) = key.code
        {
            let command = app::App::shortcut_character(ch);
            if matches!(
                (search, command),
                (true, 'f' | 'c') | (false, 'd' | 'x' | 's')
            ) || (self.app.popup.is_none() && matches!(command, 'a' | 'b' | 'n' | 'r' | 't'))
            {
                key.modifiers.remove(KeyModifiers::ALT);
            }
        }
        if self.leader
            && (matches!(input, Event::Paste(_))
                || matches!(input, Event::Key(k) if k.kind==KeyEventKind::Press && k.modifiers.contains(KeyModifiers::ALT)))
        {
            self.leader = false;
        }
        if self.leader {
            let Event::Key(key) = &input else {
                if matches!(input, Event::Mouse(m) if matches!(m.kind, MouseEventKind::Down(_))) {
                    self.leader = false;
                }
                return Ok(None);
            };
            if key.kind != KeyEventKind::Press {
                return Ok(None);
            }
            self.leader = false;
            let KeyCode::Char(ch) = key.code else {
                return Ok(None);
            };
            let command = app::App::shortcut_character(ch);
            if !can_open
                || !(key.modifiers.is_empty()
                    || (matches!(command, 't' | 'd' | 'x' | 'r')
                        && key.modifiers == KeyModifiers::SHIFT))
            {
                return Ok(None);
            }
            self.menu_key = Some(key.code);
            if let Some(popup) = &mut self.app.popup
                && let Some(state) = &mut popup.search
                && matches!(command, 'f' | 'c')
                && state.preview.is_none()
            {
                let selected = state
                    .rows
                    .get(popup.selected)
                    .and_then(|r| Some((r.project.clone(), r.flow.clone()?)));
                if command == 'f' && (state.group.is_some() || selected.is_some()) {
                    state.group = if state.group.is_some() {
                        None
                    } else {
                        selected
                    };
                    popup.query.clear();
                    self.search_query_sent.clear();
                } else if let Some((path, slug)) = selected {
                    let codex = codex::is_codex(&state.rows[popup.selected].id);
                    popup.hint = match flow::prompt(&path, &slug, codex, None) {
                        Ok(text) => {
                            self.clipboard.copy(text, true);
                            tr!("Копирование…", "Copying…").into()
                        }
                        Err(e) => trf!("Ошибка копирования: {e}", "Copy error: {e}"),
                    };
                } else {
                    popup.hint = tr!("Команда z-flow не найдена", "No z-flow command found").into();
                }
                return Ok(None);
            }
            if search {
                return Ok(None);
            }
            match command {
                't' if self.app.popup.is_none() => {
                    self.chat_panel = chat_panel::Panel::open(&self.processes);
                    if self.chat_panel.is_none() {
                        self.app.status = tr!("Нет открытых чатов", "No open chats").into();
                    }
                }
                's' => self.app.popup = Some(flow::panel(&self.app)),
                'a' if self.app.popup.is_none() => {
                    flow::toggle(&mut self.app, self.processes.active_id())
                }
                'b' if self.app.popup.is_none() => {
                    match flow::chat_to_bind(&self.app, self.processes.active_id()) {
                        Some(id) => self.app.popup = Some(flow::bind_panel(&self.app, &id)),
                        None => self.app.status = tr!("Выберите чат", "Select a chat").into(),
                    }
                }
                'n' if self.app.popup.is_none() => {
                    self.app.begin_new_chat(
                        self.processes.active_project_path(),
                        self.processes
                            .open_sessions()
                            .into_iter()
                            .map(|s| s.project_path)
                            .collect(),
                    );
                    if let Some(d) = &mut self.app.new_chat_dialog {
                        d.choose_agent = true;
                    }
                }
                'r' if self.app.popup.is_none() => {
                    match flow::next_review(&self.app, self.processes.active_id()) {
                        Ok((path, slug, review)) if key.modifiers == KeyModifiers::SHIFT => {
                            self.app.popup = Some(flow::message_popup(
                                path,
                                slug,
                                review.to_codex(),
                                Some(review),
                            ));
                        }
                        Ok((path, slug, review)) => start_cli_action(
                            AppAction::Review(path, slug, review, String::new()),
                            &mut self.processes,
                            &mut self.app,
                            view.chat_area,
                        )?,
                        Err(reason) => {
                            let active = self.processes.active_id();
                            // A chat outside any task: offer the tasks instead of a silent refusal.
                            if flow::selected(&self.app, active).is_none()
                                && let Some(id) = flow::chat_to_bind(&self.app, active)
                            {
                                let mut popup = flow::bind_panel(&self.app, &id);
                                popup.hint = tr!(
                                    "Чат без задачи: выберите её и повторите Alt+Space R",
                                    "The chat has no task: pick one and press Alt+Space R again"
                                )
                                .into();
                                self.app.popup = Some(popup);
                            } else {
                                self.app.status = reason;
                            }
                        }
                    }
                }
                'd' | 'x' => {
                    let task = if let Some(popup) = &self.app.popup {
                        popup
                            .filtered()
                            .get(popup.selected)
                            .map(|row| match popup.entries.first() {
                                Some(entry)
                                    if matches!(entry.target, workspace::Target::Launch(..)) =>
                                {
                                    entry
                                }
                                _ => *row,
                            })
                            .and_then(|e| match &e.target {
                                workspace::Target::Task(path, slug)
                                | workspace::Target::Launch(path, slug) => {
                                    Some((path.clone(), slug.clone()))
                                }
                                _ => None,
                            })
                    } else {
                        flow::selected(&self.app, self.processes.active_id())
                    };
                    if let Some((path, slug)) = task {
                        if key.modifiers == KeyModifiers::SHIFT {
                            self.app.popup =
                                Some(flow::message_popup(path, slug, command == 'x', None));
                            return Ok(None);
                        }
                        self.app.popup = None;
                        start_cli_action(
                            AppAction::Flow(path, slug, command == 'x', None, String::new()),
                            &mut self.processes,
                            &mut self.app,
                            view.chat_area,
                        )?;
                    } else {
                        self.app.status = tr!(
                            "Выберите задачу z-flow · Alt+Space S",
                            "Select a z-flow task · Alt+Space S"
                        )
                        .into();
                    }
                }
                _ => {}
            }
            return Ok(None);
        }
        if can_open
            && let Event::Key(key) = &input
            && ((key.modifiers == KeyModifiers::ALT
                && matches!(key.code, KeyCode::Char(' ' | '5')))
                || (key.modifiers.is_empty()
                    && key.code == KeyCode::Char(' ')
                    && self.app.popup.is_none()
                    && self.app.focused_panel == FocusPanel::Projects))
        {
            self.leader = key.kind == KeyEventKind::Press;
            return Ok(None);
        }

        Ok(Some(input))
    }

    /// Popups and the numbered panel keys that close them.
    fn popup_input(&mut self, input: Event, view: View) -> io::Result<Option<Event>> {
        // Before the global shortcuts, so that none of them drops the typed text.
        if let Some(popup) = &mut self.app.popup
            && popup.kind == workspace::Kind::Message
        {
            match &input {
                Event::Paste(text) => popup.append_message(text),
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    if key.code == KeyCode::Esc {
                        self.app.popup = None;
                    } else if let Some(workspace::Target::Message(path, slug, codex, review)) =
                        popup.message_key(key)
                    {
                        let message = std::mem::take(&mut popup.query);
                        self.app.popup = None;
                        start_cli_action(
                            match review {
                                Some(review) => AppAction::Review(path, slug, review, message),
                                None => AppAction::Flow(path, slug, codex, None, message),
                            },
                            &mut self.processes,
                            &mut self.app,
                            view.chat_area,
                        )?;
                    }
                }
                _ => {}
            }
            return Ok(None);
        }
        if let Event::Key(key) = &input
            && let Some(panel) = commands::numbered_panel(key)
        {
            self.output_viewer.close_active()?;
            drop(self.output_snapshot.take());
            self.search_worker.cancel();
            focus_numbered_panel(
                panel,
                &mut self.app,
                &self.processes,
                &mut self.notes,
                view.bounds,
            );
            return Ok(None);
        }
        if self.app.popup.is_some() {
            let chosen = match &input {
                Event::Key(key)
                    if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
                {
                    if key.code == KeyCode::Esc {
                        if self
                            .app
                            .popup
                            .as_mut()
                            .and_then(|popup| popup.search.as_mut())
                            .is_some_and(|state| state.close_preview())
                        {
                            return Ok(None);
                        }
                        self.app.popup = None;
                        self.search_worker.cancel();
                        return Ok(None);
                    }
                    if key.modifiers == KeyModifiers::ALT {
                        self.app.popup = None;
                        Some(workspace::Target::Command(match key.code {
                            KeyCode::Char(c) => app::App::shortcut_character(c),
                            _ => '\0',
                        }))
                    } else if self
                        .app
                        .popup
                        .as_ref()
                        .is_some_and(|popup| popup.search.is_some())
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        self.app.popup.as_mut().and_then(|popup| {
                            (key.modifiers == KeyModifiers::CONTROL)
                                .then(|| chat_search::control_key(popup, key.code))?
                        })
                    } else {
                        self.app.popup.as_mut().and_then(|popup| {
                            popup.key(commands::text_arrow(key).unwrap_or(key.code))
                        })
                    }
                }
                Event::Mouse(mouse) => {
                    if let Some(boxes) = self.mouse_layout.search {
                        self.app
                            .popup
                            .as_mut()
                            .and_then(|popup| chat_search::mouse(popup, boxes, *mouse))
                    } else {
                        if let Some((rect, offset)) = self.mouse_layout.popup {
                            if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                                && rect.contains((mouse.column, mouse.row).into())
                                && mouse.row > rect.y
                                && mouse.row < rect.bottom().saturating_sub(1)
                            {
                                if let Some(popup) = &mut self.app.popup {
                                    popup.selected = offset + usize::from(mouse.row - rect.y - 1);
                                    popup.key(KeyCode::Enter)
                                } else {
                                    None
                                }
                            } else if let Some(popup) = &mut self.app.popup {
                                match mouse.kind {
                                    MouseEventKind::ScrollDown => popup.key(KeyCode::Down),
                                    MouseEventKind::ScrollUp => popup.key(KeyCode::Up),
                                    _ => None,
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                }
                Event::Paste(text) => {
                    if let Some(popup) = &mut self.app.popup {
                        if let Some(state) = &mut popup.search {
                            state.focus = chat_search::Focus::Query;
                            state.preview = None;
                        }
                        for character in text.chars().filter(|c| !c.is_control()) {
                            popup.key(KeyCode::Char(character));
                        }
                    }
                    None
                }
                _ => None,
            };
            let Some(target) = chosen else {
                return Ok(None);
            };
            self.app.popup = None;
            return self.open_target(target, input, view);
        }

        Ok(Some(input))
    }

    /// Runs the chosen popup entry. A command goes on as its shortcut.
    fn open_target(
        &mut self,
        target: workspace::Target,
        mut input: Event,
        view: View,
    ) -> io::Result<Option<Event>> {
        match target {
            workspace::Target::Task(path, slug) => {
                self.app.popup = Some(flow::detail(&self.app, path, slug));
                return Ok(None);
            }
            workspace::Target::Launch(path, slug) => {
                start_cli_action(
                    AppAction::Flow(path, slug, false, None, String::new()),
                    &mut self.processes,
                    &mut self.app,
                    view.chat_area,
                )?;
                return Ok(None);
            }
            // Launched above, where the message window takes its keys.
            workspace::Target::Message(..) => return Ok(None),
            workspace::Target::Review(path, slug, review, message) => {
                start_cli_action(
                    AppAction::Review(path, slug, review, message),
                    &mut self.processes,
                    &mut self.app,
                    view.chat_area,
                )?;
                return Ok(None);
            }
            workspace::Target::State(path, slug, codex, source, message) => {
                start_cli_action(
                    AppAction::Flow(path, slug, codex, Some(source), message),
                    &mut self.processes,
                    &mut self.app,
                    view.chat_area,
                )?;
                return Ok(None);
            }
            workspace::Target::Artifact(path, slug, name) => {
                match flow::artifact(&path, &slug, &name)
                    .and_then(|(text, _)| OutputSnapshot::create(&text))
                    .and_then(|snapshot| {
                        self.output_viewer.start_output_viewer(
                            &snapshot.path,
                            &path,
                            view.bounds,
                        )?;
                        Ok(snapshot)
                    }) {
                    Ok(snapshot) => self.output_snapshot = Some(snapshot),
                    Err(e) => {
                        self.app.status = trf!(
                            "Не удалось открыть {name}: {e}",
                            "Could not open {name}: {e}"
                        )
                    }
                }
                return Ok(None);
            }
            workspace::Target::Workspace(action) => {
                self.workspace_manager.handle(
                    action,
                    &mut self.app,
                    &mut self.processes,
                    &mut self.notes,
                    view.bounds,
                );
                return Ok(None);
            }
            workspace::Target::Language => self.app.toggle_language(),
            workspace::Target::Notify(desktop) => {
                self.app.toggle_notification(desktop);
                return Ok(None);
            }
            workspace::Target::Close(id) => {
                if self.processes.active_id() == Some(id.as_str()) {
                    close_chat(&mut self.app, &mut self.processes);
                }
                return Ok(None);
            }
            workspace::Target::Exit => {
                request_app_exit(&mut self.app, &mut self.notes, &mut self.tools);
                return Ok(None);
            }
            workspace::Target::HiddenProjects => {
                let entries = self
                    .app
                    .hidden_projects()
                    .into_iter()
                    .map(|path| workspace::Entry {
                        label: path.display().to_string(),
                        target: workspace::Target::ShowProject(path),
                    })
                    .collect();
                let mut popup = workspace::Popup::new(workspace::Kind::Hidden, entries);
                popup.hint = tr!("Enter вернуть в список", "Enter to return it to the list").into();
                self.app.popup = Some(popup);
                return Ok(None);
            }
            workspace::Target::ShowProject(path) => {
                self.app.show_project(path);
                return Ok(None);
            }
            workspace::Target::Command(character) => {
                // Zero keeps the original Alt arrow event.
                if character != '\0' {
                    input = Event::Key(crossterm::event::KeyEvent::new(
                        KeyCode::Char(character),
                        KeyModifiers::ALT,
                    ));
                }
            }
            workspace::Target::Chat(id, project) => {
                let action = self.app.resume_id(id, project);
                start_cli_action(action, &mut self.processes, &mut self.app, view.chat_area)?;
                return Ok(None);
            }
            workspace::Target::Bind(id, slug) => {
                let armed = self.app.armed.as_ref().is_some_and(|arm| arm.id == id);
                let mut status = slug.as_ref().map_or_else(
                    || tr!("Привязка снята", "Link removed").to_owned(),
                    |slug| trf!("Чат привязан к {slug}", "Chat linked to {slug}"),
                );
                if self.app.bind_flow(&id, slug) {
                    if armed {
                        status.push_str(tr!(" · автоперенос снят", " · auto handoff off"));
                    }
                    self.app.sync_live_sessions(&self.processes.open_sessions());
                    self.app.status = status;
                }
                return Ok(None);
            }
            workspace::Target::Note(id, path) => {
                self.app.maximized = false;
                if let Some(session) = self.app.sessions.iter().find(|session| session.id == id) {
                    let project = session.project_path.clone();
                    let action = self.app.resume_id(id.clone(), project.clone());
                    start_cli_action(action, &mut self.processes, &mut self.app, view.chat_area)?;
                    if self.processes.active_id() == Some(id.as_str()) {
                        match self.notes.open(
                            &id,
                            &project,
                            ui::configured_dialog_areas(view.bounds, true, &self.app.layout())
                                .1
                                .unwrap_or(view.chat_area),
                        ) {
                            Ok(()) => self.app.focused_panel = FocusPanel::Notes,
                            Err(error) => {
                                self.app.status = trf!(
                                    "Не удалось открыть заметку: {error}",
                                    "Could not open the note: {error}"
                                )
                            }
                        }
                    }
                } else {
                    if let Err(error) = self.output_viewer.start_output_viewer(
                        &path,
                        path.parent().unwrap_or(&path),
                        view.bounds,
                    ) {
                        self.app.status = trf!(
                            "Не удалось открыть заметку: {error}",
                            "Could not open the note: {error}"
                        );
                    }
                }
                return Ok(None);
            }
            workspace::Target::Search {
                id,
                project,
                text,
                note,
                line,
                ..
            } => {
                if let Some(path) = note {
                    if let Err(error) = self.output_viewer.start_search_viewer(
                        &path,
                        path.parent().unwrap_or(&path),
                        view.bounds,
                        line,
                    ) {
                        self.app.status = trf!(
                            "Не удалось открыть результат: {error}",
                            "Could not open the result: {error}"
                        );
                    }
                } else {
                    let action = self.app.resume_id(id, project.clone());
                    start_cli_action(action, &mut self.processes, &mut self.app, view.chat_area)?;
                    match OutputSnapshot::create(&text).and_then(|snapshot| {
                        self.output_viewer.start_search_viewer(
                            &snapshot.path,
                            &project,
                            view.bounds,
                            line,
                        )?;
                        Ok(snapshot)
                    }) {
                        Ok(snapshot) => self.output_snapshot = Some(snapshot),
                        Err(error) => {
                            self.app.status = trf!(
                                "Не удалось открыть результат: {error}",
                                "Could not open the result: {error}"
                            )
                        }
                    }
                }
                return Ok(None);
            }
        }
        Ok(Some(input))
    }

    /// Global Alt shortcuts.
    fn shortcut_input(&mut self, input: Event, view: View) -> io::Result<Option<Event>> {
        if let Event::Key(key) = &input
            && matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat)
            && key.modifiers == KeyModifiers::ALT
        {
            let shortcut = match key.code {
                KeyCode::Char(character) => app::App::shortcut_character(character),
                _ => '\0',
            };
            if self.output_viewer.active_id().is_some()
                && (commands::COMMANDS
                    .iter()
                    .any(|command| command.key == shortcut)
                    && !matches!(shortcut, 'b' | 'c')
                    || matches!(
                        key.code,
                        KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down
                    ))
            {
                self.output_viewer.close_active()?;
                drop(self.output_snapshot.take());
            }
            if let Some(panel) = commands::numbered_panel(key) {
                self.search_worker.cancel();
                focus_numbered_panel(
                    panel,
                    &mut self.app,
                    &self.processes,
                    &mut self.notes,
                    view.bounds,
                );
                return Ok(None);
            }
            if shortcut == '6'
                && !self.app.input_active()
                && !self.app.help_visible
                && !self.notes.exit_requested
            {
                self.app.begin_new_chat(
                    self.processes.active_project_path(),
                    self.processes
                        .open_sessions()
                        .into_iter()
                        .map(|s| s.project_path)
                        .collect(),
                );
                if let Some(d) = &mut self.app.new_chat_dialog {
                    d.codex = true;
                }
                return Ok(None);
            }
            if shortcut == 'w'
                && let Some(dialog) = &mut self.app.new_chat_dialog
            {
                if key.kind == KeyEventKind::Press {
                    dialog.start_worktree();
                }
                return Ok(None);
            }
            match shortcut {
                'y' => {
                    if key.kind == KeyEventKind::Press {
                        self.app.toggle_accent();
                    }
                    return Ok(None);
                }
                'g' => {
                    self.app.toggle_project();
                    return Ok(None);
                }
                'i' => {
                    self.app.toggle_monitor();
                    return Ok(None);
                }
                'p' => {
                    if self.notes.exit_requested {
                        self.app.status = tr!(
                            "Сначала завершите работу с заметками",
                            "Finish working with the notes first"
                        )
                        .into();
                        return Ok(None);
                    }
                    if let (Some(id), Some(project)) = (
                        self.processes.active_id(),
                        self.processes.active_project_path(),
                    ) {
                        if self.tools.is_running(id) {
                            self.tools.select_active(Some(id));
                        } else if let Err(error) =
                            self.tools.start_project(id, project, None, view.bounds)
                        {
                            self.app.status = trf!(
                                "Не удалось открыть проект: {error}",
                                "Could not open the project: {error}"
                            );
                        }
                    } else if let Some(id) = self.tools.running_ids().first() {
                        self.tools.select_active(Some(id));
                    } else {
                        self.app.status = tr!(
                            "Сначала откройте чат проекта",
                            "Open a chat of the project first"
                        )
                        .into();
                    }
                    return Ok(None);
                }
                'o' => {
                    if let Some(id) = self.tools.running_ids().first() {
                        self.tools.select_active(Some(id));
                        return Ok(None);
                    }
                    self.notes.cancel_exit();
                    self.workspace_manager.cancel_pending();
                    self.workspace_manager.open(&mut self.app);
                    return Ok(None);
                }
                'u' => {
                    self.app.toggle_sidebar();
                    return Ok(None);
                }
                'd' => {
                    self.app.maximized = !self.app.maximized;
                    self.app.focused_panel = FocusPanel::Dialogue;
                    return Ok(None);
                }
                'h' => {
                    self.app.cancel_input_modes();
                    if self.app.help_visible {
                        self.app.help_visible = false;
                    } else {
                        self.app.open_help();
                    }
                    return Ok(None);
                }
                'z' => {
                    self.app.collapse_all();
                    return Ok(None);
                }
                'w' => {
                    if let Some((id, project)) = next_waiting(&self.app, &self.processes) {
                        self.app.cancel_input_modes();
                        self.app.help_visible = false;
                        self.notes.cancel_exit();
                        let action = self.app.resume_id(id, project);
                        start_cli_action(
                            action,
                            &mut self.processes,
                            &mut self.app,
                            view.chat_area,
                        )?;
                    } else {
                        self.app.status =
                            tr!("Нет чатов, ждущих ответа", "No chats are waiting for you").into();
                    }
                    return Ok(None);
                }
                'j' => {
                    if let Some(id) = &self.previous_chat
                        && let Some(session) =
                            self.app.sessions.iter().find(|session| &session.id == id)
                    {
                        let action = self.app.resume_id(id.clone(), session.project_path.clone());
                        start_cli_action(
                            action,
                            &mut self.processes,
                            &mut self.app,
                            view.chat_area,
                        )?;
                    }
                    return Ok(None);
                }
                'f' | 'l' => {
                    self.app.cancel_input_modes();
                    self.app.help_visible = false;
                    self.search_worker.cancel();
                    self.search_query_sent.clear();
                    let entries = if shortcut == 'l' {
                        self.notes
                            .catalog()
                            .into_iter()
                            .map(|(id, path)| workspace::Entry {
                                label: format!(
                                    "✎ {} · {}",
                                    self.app.display_title_for_id(&id),
                                    path.display()
                                ),
                                target: workspace::Target::Note(id, path),
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    self.app.popup = Some(workspace::Popup::new(
                        if shortcut == 'l' {
                            workspace::Kind::Notes
                        } else {
                            workspace::Kind::Search
                        },
                        entries,
                    ));
                    return Ok(None);
                }
                'e' => {
                    self.app.maximized = false;
                    if let (Some(text), Some(id), Some(project)) = (
                        &self.selected_fragment,
                        self.processes.active_id(),
                        self.processes.active_project_path(),
                    ) {
                        match self.notes.append_selection(
                            id,
                            project,
                            ui::configured_dialog_areas(view.bounds, true, &self.app.layout())
                                .1
                                .unwrap_or(view.chat_area),
                            text,
                        ) {
                            Ok(()) => {
                                self.app.focused_panel = FocusPanel::Notes;
                                self.app.status = tr!(
                                    "Фрагмент добавлен в заметку · :w сохранить",
                                    "Fragment added to the note · :w to save"
                                )
                                .into();
                            }
                            Err(error) => {
                                self.app.status = trf!(
                                    "Не удалось добавить фрагмент: {error}",
                                    "Could not add the fragment: {error}"
                                )
                            }
                        }
                    } else {
                        self.app.status = tr!(
                            "Сначала выделите текст мышью в открытом чате",
                            "Select text with the mouse in an open chat first"
                        )
                        .into();
                    }
                    return Ok(None);
                }
                's' | 'k' => {
                    self.app.cancel_input_modes();
                    self.app.help_visible = false;
                    self.search_worker.cancel();
                    self.search_query_sent.clear();
                    let hidden = self.app.hidden_projects().len();
                    let entries = if shortcut == 'k' {
                        commands::COMMANDS
                            .iter()
                            .map(|command| workspace::Entry {
                                label: format!("{} · {}", command.label(), command.shortcut()),
                                target: workspace::Target::Command(command.key),
                            })
                            .chain(
                                [
                                    (true, tr!("Desktop уведомления", "Desktop notifications")),
                                    (false, tr!("Звук уведомлений", "Notification sound")),
                                ]
                                .map(|(desktop, name)| {
                                    workspace::Entry {
                                        label: format!(
                                            "{name}: {}",
                                            if self.app.notification_enabled(desktop) {
                                                tr!("выключить", "turn off")
                                            } else {
                                                tr!("включить", "turn on")
                                            }
                                        ),
                                        target: workspace::Target::Notify(desktop),
                                    }
                                }),
                            )
                            .chain(std::iter::once(workspace::Entry {
                                label: tr!("Язык / Language: English", "Language / Язык: русский")
                                    .into(),
                                target: workspace::Target::Language,
                            }))
                            .chain((hidden > 0).then(|| workspace::Entry {
                                label: trf!(
                                    "Скрытые проекты: {hidden}",
                                    "Hidden projects: {hidden}"
                                ),
                                target: workspace::Target::HiddenProjects,
                            }))
                            .collect()
                    } else {
                        Vec::new()
                    };
                    self.app.popup = Some(workspace::Popup::new(
                        if shortcut == 'k' {
                            workspace::Kind::Commands
                        } else {
                            workspace::Kind::Switcher
                        },
                        entries,
                    ));
                    return Ok(None);
                }
                _ => {}
            }
            if shortcut == 'c' {
                self.chat_selection_enabled = !self.chat_selection_enabled;
                self.app.status = if self.chat_selection_enabled {
                    tr!(
                        "Мышь: выделение только чата · копирование при отпускании",
                        "Mouse: selects chat text only · copies on release"
                    )
                } else {
                    tr!(
                        "Мышь передаётся CLI/nvim · Alt+C вернуть выделение чата",
                        "Mouse goes to the CLI/nvim · Alt+C restores chat selection"
                    )
                }
                .to_owned();
                return Ok(None);
            }
            if matches!(shortcut, 'v' | 'b') && !self.app.input_active() {
                if self.output_viewer.active_id().is_some() {
                    self.output_viewer.close_active()?;
                    drop(self.output_snapshot.take());
                } else if let (Some(text), Some(project)) = (
                    self.processes.active_output(),
                    self.processes.active_project_path(),
                ) {
                    match OutputSnapshot::create(&text).and_then(|snapshot| {
                        self.output_viewer.start_output_viewer(
                            &snapshot.path,
                            project,
                            view.bounds,
                        )?;
                        Ok(snapshot)
                    }) {
                        Ok(snapshot) => self.output_snapshot = Some(snapshot),
                        Err(error) => {
                            self.app.status = trf!(
                                "Не удалось открыть вывод в nvim: {error}",
                                "Could not open the output in nvim: {error}"
                            )
                        }
                    }
                } else {
                    self.app.status = tr!(
                        "Сначала откройте чат для просмотра вывода",
                        "Open a chat first to view its output"
                    )
                    .to_owned();
                }
                return Ok(None);
            }
            if self.output_viewer.active_id().is_some()
                && (matches!(shortcut, 'q' | 'x' | 'm' | 'n')
                    || matches!(
                        key.code,
                        KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down
                    ))
            {
                self.output_viewer.close_active()?;
                drop(self.output_snapshot.take());
            }
        }

        Ok(Some(input))
    }

    /// The output viewer and pasted text.
    fn content_input(&mut self, input: Event, view: View) -> io::Result<Option<Event>> {
        if self.output_viewer.active_id().is_some() {
            if let Event::Mouse(mouse) = &input
                && self.chat_selection_enabled
            {
                let (handled, text) = self.output_viewer.select_mouse(*mouse, view.bounds);
                if handled {
                    if let Some(text) = text {
                        let _ = self.output_viewer.send_mouse(*mouse, view.bounds);
                        copy_selection(text, &self.clipboard, &mut self.output_viewer);
                    }
                    return Ok(None);
                }
            }
            forward_viewer(input, &mut self.output_viewer, view.bounds, &mut self.app);
            return Ok(None);
        }
        if let Event::Paste(text) = &input {
            if !self.app.help_visible && self.app.new_chat_dialog.is_none() {
                if self.app.input_active() {
                    for character in text.chars().filter(|character| !character.is_control()) {
                        let _ = self.app.handle_key(KeyCode::Char(character));
                    }
                } else {
                    let result = match self.app.focused_panel {
                        FocusPanel::Dialogue => self.processes.send_paste(text),
                        FocusPanel::Notes => self.notes.send_paste(text),
                        _ => Ok(()),
                    };
                    if let Err(error) = result {
                        self.app.status = trf!("Ошибка вставки: {error}", "Paste error: {error}");
                    }
                }
            }
            return Ok(None);
        }

        Ok(Some(input))
    }

    fn mouse_input(&mut self, mouse: MouseEvent, view: View) -> io::Result<()> {
        if !self.app.input_active() && !self.app.help_visible {
            if self.layout_drag.is_none() && mouse.column >= view.chat_area.right() {
                if mouse.column == view.chat_area.right()
                    && mouse.kind == MouseEventKind::Down(MouseButton::Left)
                {
                    self.layout_drag = Some(3);
                    return Ok(());
                }
                if self.app.layout().project_visible {
                    if let Some(file) = self.app.project.mouse(
                        mouse.kind,
                        mouse.column - view.chat_area.right(),
                        mouse.row,
                        view.bounds.height.saturating_sub(1),
                    ) && let Some(root) = self.processes.active_project_path()
                        && !self.notes.exit_requested
                        && let Err(e) =
                            self.tools
                                .start_project("file", root, Some(&file), view.bounds)
                    {
                        self.app.status = e.to_string();
                    }
                    return Ok(());
                }
                if mouse.row >= view.chat_area.y {
                    match mouse.kind {
                        MouseEventKind::ScrollDown => {
                            self.app.agent_scroll = self.app.agent_scroll.saturating_add(1)
                        }
                        MouseEventKind::ScrollUp => {
                            self.app.agent_scroll = self.app.agent_scroll.saturating_sub(1)
                        }
                        _ => {}
                    }
                }
                return Ok(());
            }
            if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                if !self.app.layout().sidebar_hidden
                    && (mouse.column == view.chat_area.x
                        || mouse.column.saturating_add(1) == view.chat_area.x)
                {
                    self.layout_drag = Some(0);
                    self.app.status = tr!(
                        "Ширина панелей · перетащите границу · отпустите для сохранения",
                        "Panel width · drag the border · release to save"
                    )
                    .into();
                    return Ok(());
                }
                if !self.app.layout().sidebar_hidden
                    && mouse.column < view.chat_area.x
                    && (mouse.row == self.mouse_layout.sessions.y
                        || mouse.row.saturating_add(1) == self.mouse_layout.sessions.y)
                {
                    self.layout_drag = Some(2);
                    self.app.status = tr!(
                        "Размер панелей · перетащите границу · отпустите для сохранения",
                        "Panel size · drag the border · release to save"
                    )
                    .into();
                    return Ok(());
                }
                if view.note_area.is_some_and(|area| {
                    mouse.column >= area.x
                        && (mouse.row == area.y || mouse.row.saturating_add(1) == area.y)
                }) {
                    self.layout_drag = Some(1);
                    self.app.status = tr!(
                        "Высота чата/заметки · перетащите границу · отпустите для сохранения",
                        "Chat/note height · drag the border · release to save"
                    )
                    .into();
                    return Ok(());
                }
            }
            if let Some(divider) = self.layout_drag
                && matches!(
                    mouse.kind,
                    MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left)
                )
            {
                if divider == 3 {
                    self.app
                        .resize_right(view.bounds.width.saturating_sub(mouse.column));
                } else if divider == 0 {
                    self.app.resize_layout(
                        Some(
                            ((u32::from(mouse.column) * 100) / u32::from(view.bounds.width.max(1)))
                                as u16,
                        ),
                        None,
                    );
                } else if divider == 2 {
                    self.app.resize_projects(
                        ((u32::from(mouse.row.saturating_sub(view.bounds.y)) * 100)
                            / u32::from(view.bounds.height.saturating_sub(1).max(1)))
                            as u16,
                    );
                } else {
                    self.app.resize_layout(
                        None,
                        Some(
                            ((u32::from(mouse.row) * 100)
                                / u32::from(view.bounds.height.saturating_sub(1).max(1)))
                                as u16,
                        ),
                    );
                }
                if mouse.kind == MouseEventKind::Up(MouseButton::Left) {
                    self.layout_drag = None;
                    self.app.save_layout();
                }
                return Ok(());
            }
        }
        if self.chat_selection_enabled
            && mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && mouse.modifiers == KeyModifiers::CONTROL
            && !self.app.input_active()
            && !self.app.help_visible
            && !self.notes.exit_requested
            && view
                .chat_area
                .inner(ratatui::layout::Margin::new(1, 1))
                .contains((mouse.column, mouse.row).into())
            && match self
                .tools
                .edit_chat_file(&self.processes, mouse, view.chat_area, view.bounds)
            {
                Ok(opened) => opened,
                Err(error) => {
                    self.app.status = error.to_string();
                    true
                }
            }
        {
            self.file_click = true;
            self.processes.clear_selection();
            return Ok(());
        }
        if self.chat_selection_enabled && !self.app.input_active() && !self.app.help_visible {
            if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                && let Some(&(_, _, block)) = self
                    .copy_buttons
                    .iter()
                    .find(|&&(x, y, _)| (x, y) == (mouse.column, mouse.row))
            {
                if let Some(text) = self.processes.copy_block(view.chat_area, block) {
                    self.selected_fragment = Some(text.clone());
                    copy_selection(text, &self.clipboard, &mut self.processes);
                }
                return Ok(());
            }
            let (handled, text) = self.processes.select_mouse(mouse, view.chat_area);
            if handled {
                self.app.focused_panel = FocusPanel::Dialogue;
                if let Some(text) = text {
                    let _ = self.processes.send_mouse(mouse, view.chat_area);
                    self.selected_fragment = Some(text.clone());
                    copy_selection(text, &self.clipboard, &mut self.processes);
                }
                return Ok(());
            }
        }
        handle_mouse(
            mouse,
            &self.mouse_layout,
            view.chat_area,
            view.note_area,
            &mut self.app,
            &mut self.processes,
            &mut self.notes,
        )?;

        Ok(())
    }

    fn key_input(&mut self, key: crossterm::event::KeyEvent, view: View) -> io::Result<()> {
        if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
            if key.modifiers == KeyModifiers::ALT
                && matches!(
                    key.code,
                    KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down
                )
                && !self.app.input_active()
                && !self.app.help_visible
            {
                self.notes.cancel_exit();
                self.app.focused_panel = adjacent_panel(
                    self.app.focused_panel,
                    key.code,
                    self.notes.is_visible() && !self.app.maximized,
                );
                if matches!(
                    self.app.focused_panel,
                    FocusPanel::Projects | FocusPanel::OpenSessions
                ) && self.app.layout().sidebar_hidden
                {
                    self.app.show_sidebar();
                }
                return Ok(());
            }
            if key.modifiers == KeyModifiers::ALT
                && matches!(key.code, KeyCode::PageUp | KeyCode::PageDown)
                && !self.app.input_active()
                && !self.app.help_visible
            {
                self.notes.cancel_exit();
                if self.processes.cycle(key.code == KeyCode::PageUp) {
                    self.app.select_session_id(
                        self.processes.active_id(),
                        self.processes.active_project_path(),
                    );
                    if self.app.focused_panel == FocusPanel::Notes {
                        self.app.focused_panel = FocusPanel::Dialogue;
                    }
                } else {
                    self.app.status = tr!("Нет открытых чатов", "No open chats").into();
                }
                return Ok(());
            }
            if let KeyCode::Char(character) = key.code
                && key.modifiers == KeyModifiers::ALT
                && app::App::shortcut_character(character) == 'q'
            {
                self.workspace_manager.cancel_pending();
                confirm_app_exit(
                    &mut self.app,
                    &self.processes,
                    &mut self.notes,
                    &mut self.tools,
                );
            } else if matches!(key.code, KeyCode::Char(character) if app::App::shortcut_character(character) == 'x')
                && key.modifiers == KeyModifiers::ALT
            {
                self.app.cancel_input_modes();
                self.app.help_visible = false;
                self.notes.cancel_exit();
                if self
                    .processes
                    .active_id()
                    .is_some_and(|id| self.tools.is_running(id))
                {
                    self.app.status = tr!(
                        "Закройте проект через Alt+P и :qa",
                        "Close the project with Alt+P and :qa"
                    )
                    .into();
                    return Ok(());
                }
                let working = self.processes.open_sessions().into_iter().find(|session| {
                    session.active
                        && session.running
                        && self.app.activity.states.get(&session.id)
                            == Some(&events::Status::Working)
                });
                if let Some(session) = working {
                    let mut popup = workspace::Popup::new(
                        workspace::Kind::Close,
                        vec![workspace::Entry {
                            label: trf!("Закрыть «{}»", "Close \"{}\"", session.title),
                            target: workspace::Target::Close(session.id),
                        }],
                    );
                    popup.hint = tr!("Enter закрыть чат", "Enter to close the chat").into();
                    self.app.popup = Some(popup);
                } else {
                    close_chat(&mut self.app, &mut self.processes);
                }
            } else if matches!(key.code, KeyCode::Char(character) if app::App::shortcut_character(character) == 'm')
                && key.modifiers == KeyModifiers::ALT
                && !self.app.input_active()
            {
                self.notes.cancel_exit();
                self.app.help_visible = false;
                self.app.maximized = false;
                if let (Some(id), Some(project)) = (
                    self.processes.active_id(),
                    self.processes.active_project_path(),
                ) {
                    let (_, area) =
                        ui::configured_dialog_areas(view.bounds, true, &self.app.layout());
                    match self
                        .notes
                        .toggle(id, project, area.unwrap_or(view.chat_area))
                    {
                        Ok(true) => {
                            self.app.focused_panel = FocusPanel::Notes;
                            self.app.status = tr!(
                                "Заметка открыта · :w сохранить · Alt+M скрыть · Alt+↑ чат",
                                "Note open · :w save · Alt+M hide · Alt+↑ chat"
                            )
                            .to_owned();
                        }
                        Ok(false) => {
                            self.app.focused_panel = FocusPanel::Dialogue;
                            self.app.status = tr!(
                                "Заметка скрыта; буфер nvim сохранён в памяти",
                                "Note hidden; the nvim buffer is kept in memory"
                            )
                            .to_owned();
                        }
                        Err(error) => {
                            self.app.status = trf!(
                                "Не удалось открыть заметку: {error}",
                                "Could not open the note: {error}"
                            )
                        }
                    }
                } else {
                    self.app.status = tr!(
                        "Сначала откройте чат для заметки",
                        "Open a chat first to use its note"
                    )
                    .to_owned();
                }
            } else if matches!(key.code, KeyCode::Char(character) if app::App::shortcut_character(character) == 'n')
                && !self.app.input_active()
                && (key.modifiers == KeyModifiers::ALT
                    || (self.app.focused_panel == FocusPanel::Projects
                        && !self.app.help_visible
                        && !key.modifiers.contains(KeyModifiers::CONTROL)))
            {
                self.notes.cancel_exit();
                self.app.begin_new_chat(
                    self.processes.active_project_path(),
                    self.processes
                        .open_sessions()
                        .iter()
                        .map(|session| session.project_path.clone())
                        .collect(),
                );
            } else if self.app.new_chat_dialog.is_some() {
                if let Some(action) = self.app.handle_key(key.code) {
                    start_cli_action(action, &mut self.processes, &mut self.app, view.chat_area)?;
                }
            } else if self.app.help_visible {
                if let Some(arrow) = commands::text_arrow(&key) {
                    let _ = self.app.handle_key(arrow);
                } else if !key
                    .modifiers
                    .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL)
                {
                    let _ = self.app.handle_key(key.code);
                }
            } else if self.app.focused_panel == FocusPanel::OpenSessions
                && !self.app.input_active()
                && let arrow = commands::vim_arrow(key.code).unwrap_or(key.code)
                && matches!(arrow, KeyCode::Up | KeyCode::Down)
            {
                if self.processes.cycle(arrow == KeyCode::Up) {
                    self.app.select_session_id(
                        self.processes.active_id(),
                        self.processes.active_project_path(),
                    );
                } else {
                    self.app.status =
                        tr!("Нет открытых CLI-сессий", "No open CLI sessions").to_owned();
                }
            } else if self.app.focused_panel == FocusPanel::OpenSessions
                && !self.app.input_active()
                && key.modifiers.is_empty()
                && matches!(key.code, KeyCode::Char(character) if app::App::shortcut_character(character) == 'r')
            {
                if self.processes.active_id().is_some() {
                    self.app.select_session_id(
                        self.processes.active_id(),
                        self.processes.active_project_path(),
                    );
                    self.app.focus_projects();
                    let _ = self.app.handle_key(KeyCode::Char('r'));
                } else {
                    self.app.status = tr!(
                        "Выберите открытый чат для переименования",
                        "Select an open chat to rename"
                    )
                    .to_owned();
                }
            } else if self.app.focused_panel == FocusPanel::OpenSessions
                && key.code == KeyCode::Enter
                && !self.app.input_active()
            {
                if self.processes.active_id().is_some() {
                    self.app.focused_panel = FocusPanel::Dialogue;
                }
            } else if self.app.focused_panel == FocusPanel::OpenSessions {
                // Only navigation keys are meaningful in this panel.
            } else if key.code == KeyCode::Tab
                && self.app.focused_panel == FocusPanel::Projects
                && !self.app.input_active()
            {
                if self.processes.active_id().is_some() {
                    self.app.focused_panel = FocusPanel::Dialogue;
                } else {
                    self.app.status = tr!(
                        "Сначала откройте чат клавишей Enter",
                        "Open a chat with Enter first"
                    )
                    .to_owned();
                }
            } else if self.app.focused_panel == FocusPanel::Dialogue {
                if let Err(error) = self.processes.send_key(key) {
                    self.app.status = trf!("Ошибка ввода CLI: {error}", "CLI input error: {error}");
                }
            } else if self.app.focused_panel == FocusPanel::Notes {
                if let Err(error) = self.notes.send_key(key) {
                    self.app.status = trf!(
                        "Ошибка редактора заметки: {error}",
                        "Note editor error: {error}"
                    );
                }
            } else if let Some(action) = self.app.handle_key(key.code) {
                start_cli_action(action, &mut self.processes, &mut self.app, view.chat_area)?;
            }
            if self.app.should_quit {
                confirm_app_exit(
                    &mut self.app,
                    &self.processes,
                    &mut self.notes,
                    &mut self.tools,
                );
            }
        }
        Ok(())
    }

    pub fn draw(&mut self, frame: &mut ratatui::Frame, theme: theme::Theme, view: View) {
        let order = open_chats::order(&self.app, &self.processes.open_sessions());
        self.processes.arrange(order);
        let viewer = if self.tools.active_id().is_some() {
            &self.tools
        } else {
            &self.output_viewer
        };
        if viewer.active_id().is_some() {
            let block = ratatui::widgets::Block::bordered()
                        .title(if self.tools.active_id()==Some("file") { tr!("Файл · :wq сохранить · :q закрыть", "File · :wq save · :q close") } else if self.tools.active_id().is_some() {
                            tr!("Проект · Alt+P скрыть · Пробел → 1 файлы · 2 Git · 3 diff · 4 тест · 5 shell · 6 worktree · 7 staged · 8 создать · :qa назад", "Project · Alt+P hide · Space → 1 files · 2 Git · 3 diff · 4 test · 5 shell · 6 worktree · 7 staged · 8 create · :qa back")
                        } else { tr!("2 · Вывод активного чата · :q / Alt+B вернуться", "2 · Active chat output · :q / Alt+B back") });
            frame.render_widget(
                ratatui::widgets::Paragraph::new(viewer.active_lines()).block(block),
                view.bounds,
            );
            if let Some((row, col)) = viewer.active_cursor() {
                frame.set_cursor_position((view.bounds.x + 1 + col, view.bounds.y + 1 + row));
            }
            return;
        }
        if let Some(panel) = &self.chat_panel {
            panel.draw(frame, &self.processes, &self.app, theme);
            return;
        }
        let lines = self.processes.active_lines();
        self.mouse_layout = ui::render(
            frame,
            &mut self.app,
            theme,
            &lines,
            &self.processes.open_sessions(),
            self.processes.active_title(),
            self.processes.active_cursor(),
            &self.notes,
        );
        self.copy_buttons.clear();
        if self.chat_selection_enabled
            && self.processes.active_id().is_some()
            && !self.app.input_active()
            && !self.app.help_visible
            && self.app.popup.is_none()
            && view.chat_area.width > 2
            && view.chat_area.height > 2
        {
            for block in pty::PtyManager::copy_blocks(&lines) {
                if block.row >= view.chat_area.height - 2 {
                    continue;
                }
                let x = view.chat_area.right() - 1;
                let y = view.chat_area.y + 1 + block.row;
                frame.render_widget(
                    ratatui::text::Span::styled("⧉", theme.active_chat()),
                    ratatui::layout::Rect::new(x, y, 1, 1),
                );
                self.copy_buttons.push((x, y, block));
            }
        }
        if self.leader {
            ui::flow_keys(frame, &self.app, theme);
        }
    }
}
