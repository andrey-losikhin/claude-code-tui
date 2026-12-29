use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crossterm::event::KeyCode;

use crate::config::{self, UserConfig};
use crate::new_chat::{DialogAction, NewChatDialog};
use crate::sessions::{self, Session};

fn history_loading_text() -> &'static str {
    tr!("История загружается…", "Loading the history…")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SidebarRow {
    Project(PathBuf),
    Session(usize),
    Flow(PathBuf, String, usize),
    ShowMore(PathBuf),
    ShowLess(PathBuf),
}

impl SidebarRow {
    // A task folder stays the same row when the number of its chats changes.
    fn same_row(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Flow(path, slug, _), Self::Flow(other_path, other_slug, _)) => {
                path == other_path && slug == other_slug
            }
            _ => self == other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FocusPanel {
    Projects,
    Dialogue,
    OpenSessions,
    Notes,
}

pub enum AppAction {
    Resume {
        id: String,
        project_path: PathBuf,
        model: Option<String>,
    },
    /// Project, task, whether it goes to Codex, the picked state file and the message.
    Flow(
        PathBuf,
        String,
        bool,
        Option<crate::flow::StateSource>,
        String,
    ),
    /// Project, task, review step and the message.
    Review(PathBuf, String, crate::flow::Review, String),
    NewChat {
        project_path: PathBuf,
        model: Option<String>,
    },
}

pub struct App {
    pub maximized: bool,
    pub project: crate::project::Panel,
    pub performance: String,
    pub agent_scroll: u16,
    pub popup: Option<crate::workspace::Popup>,
    pub activity: crate::events::Activity,
    pub should_quit: bool,
    pub focused_panel: FocusPanel,
    pub sessions: Vec<Session>,
    pub rows: Vec<SidebarRow>,
    pub selected_row: Option<usize>,
    pub selected_session: Option<usize>,
    pub collapsed_projects: HashSet<PathBuf>,
    pub search_query: String,
    pub searching: bool,
    pub renaming: bool,
    pub new_chat_dialog: Option<NewChatDialog>,
    pub selecting_model: bool,
    pub editing_codex_model: bool,
    pub input_buffer: String,
    pub status: String,
    pub help_visible: bool,
    pub help_scroll: u16,
    pub help_query: String,
    pub help_scroll_limit: u16,
    pub folded: HashSet<(PathBuf, String)>,
    pub armed: Option<crate::flow::Arm>,
    /// Review rounds started in Codex and not yet handed back, by project and task.
    pub reviews: HashMap<(PathBuf, String), u32>,
    shown_chats: HashMap<PathBuf, usize>,
    config: UserConfig,
    /// The settings as last read or written: what differs from them was changed here.
    saved_config: UserConfig,
    last_hidden: Option<PathBuf>,
    rename_session_id: Option<String>,
    config_writable: bool,
    history_scanner: sessions::HistoryScanner,
    /// The first scan is still running, so saved chats are not known yet.
    pub history_loading: bool,
    history: Result<sessions::ScanResult, String>,
}

// A scan may predate a binding change, so the bindings are laid over every result.
fn overlay_bindings(chats: &mut [Session], bindings: &HashMap<String, String>) {
    for chat in chats {
        let flow = sessions::binding(bindings, &chat.id)
            .map(str::to_owned)
            .or_else(|| chat.detected_flow.clone());
        if chat.flow != flow {
            chat.flow = flow;
            // The handoff phrase was matched against the previous task.
            chat.context.handoff = false;
        }
    }
}

// Everything keyed by a pending Codex id moves to the id of its rollout.
fn rebind_chat(
    config: &mut UserConfig,
    popup: Option<&mut crate::workspace::Popup>,
    old: &str,
    new: &str,
) {
    if config.pinned_sessions.remove(old) {
        config.pinned_sessions.insert(new.into());
    }
    if let Some(title) = config.renamed_sessions.remove(old) {
        config.renamed_sessions.insert(new.into(), title);
    }
    if let Some(slug) = config.session_flows.remove(old) {
        config.session_flows.insert(new.into(), slug);
    }
    for entry in popup.into_iter().flat_map(|popup| &mut popup.entries) {
        if let crate::workspace::Target::Bind(id, _) = &mut entry.target
            && id == old
        {
            *id = new.into();
        }
    }
}

fn codex_limits(sessions: &[Session], now: u64) -> crate::events::AgentLimits {
    let mut limits = crate::events::AgentLimits::default();
    for session in sessions {
        if let Some(snap) = &session.codex {
            let seen = snap.limits_at.unwrap_or_else(|| {
                session
                    .updated_at
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs())
            });
            limits.merge(
                &crate::events::AgentLimits::from_usage(&snap.usage, seen),
                now,
            );
        }
    }
    limits
}

impl App {
    pub fn workspaces(&self) -> &[crate::saved_workspaces::Snapshot] {
        &self.config.workspaces
    }
    pub fn store_workspaces(&mut self, items: Vec<crate::saved_workspaces::Snapshot>) -> bool {
        let previous = std::mem::replace(&mut self.config.workspaces, items);
        if !self.save_config() {
            self.config.workspaces = previous;
            return false;
        }
        true
    }
    pub fn saved_layout(&self) -> crate::config::LayoutConfig {
        self.config.layout.clone()
    }
    pub fn codex_model(&self) -> Option<&str> {
        self.config.codex_model.as_deref()
    }
    pub fn workspace_model(&self) -> Option<String> {
        self.current_model()
    }
    pub fn apply_workspace(
        &mut self,
        snapshot: &crate::saved_workspaces::Snapshot,
    ) -> Option<String> {
        self.config.layout = snapshot.layout.clone();
        self.config.selected_model = snapshot.model.clone();
        self.config.codex_model = snapshot.codex_model.clone();
        self.maximized = snapshot.maximized;
        self.focused_panel = snapshot.focus;
        if self.save_config() {
            None
        } else {
            Some(self.status.clone())
        }
    }
    pub fn layout(&self) -> crate::config::LayoutConfig {
        let mut layout = self.config.layout.clone();
        layout.sidebar_percent = layout.sidebar_percent.clamp(20, 65);
        layout.chat_percent = layout.chat_percent.clamp(20, 80);
        if self.maximized {
            layout.sidebar_hidden = true;
            layout.monitor_visible = false;
            layout.project_visible = false;
        }
        layout
    }
    pub fn resize_layout(&mut self, sidebar: Option<u16>, chat: Option<u16>) {
        if let Some(value) = sidebar {
            self.config.layout.sidebar_percent = value.clamp(20, 65);
        }
        if let Some(value) = chat {
            self.config.layout.chat_percent = value.clamp(20, 80);
        }
    }
    pub fn save_layout(&mut self) {
        self.save_config();
    }
    pub fn resize_projects(&mut self, value: u16) {
        self.config.layout.projects_percent = value.clamp(20, 85);
    }
    pub fn show_sidebar(&mut self) {
        self.maximized = false;
        if self.config.layout.sidebar_hidden {
            self.config.layout.sidebar_hidden = false;
            self.save_config();
        }
    }
    pub fn focus_projects(&mut self) {
        self.show_sidebar();
        self.focused_panel = FocusPanel::Projects;
    }
    pub fn resize_right(&mut self, width: u16) {
        self.config.layout.right_width = width.clamp(28, 120);
    }
    pub fn toggle_project(&mut self) {
        self.config.layout.project_visible = self.maximized || !self.config.layout.project_visible;
        self.config.layout.monitor_visible = false;
        self.maximized = false;
        self.project.invalidate();
        self.save_layout();
    }
    pub fn toggle_monitor(&mut self) {
        self.config.layout.project_visible = false;
        self.config.layout.monitor_visible = self.maximized || !self.config.layout.monitor_visible;
        self.maximized = false;
        self.save_layout();
    }
    pub fn toggle_sidebar(&mut self) {
        self.config.layout.sidebar_hidden = !self.config.layout.sidebar_hidden;
        self.maximized = false;
        self.focused_panel = FocusPanel::Dialogue;
        self.save_config();
    }
    pub fn collapse_all(&mut self) {
        self.shown_chats.clear();
        self.collapsed_projects.extend(
            self.sessions
                .iter()
                .map(|session| session.project_path.clone()),
        );
        self.collapsed_projects
            .extend(self.config.projects.iter().cloned());
        self.config.collapsed_projects = self.collapsed_projects.clone();
        self.search_query.clear();
        self.searching = false;
        self.save_config();
        self.refresh_rows();
    }
    pub fn notification_settings(&self) -> (bool, bool) {
        (
            self.config.desktop_notifications,
            self.config.sound_notifications,
        )
    }
    pub fn orange_accent(&self) -> bool {
        self.config.orange_accent
    }

    pub fn toggle_accent(&mut self) {
        self.config.orange_accent = !self.config.orange_accent;
        if self.save_config() {
            self.status = if self.config.orange_accent {
                tr!(
                    "Акцент: оранжевый Claude / мятный Codex · Alt+Y",
                    "Accent: orange for Claude / mint for Codex · Alt+Y"
                )
            } else {
                tr!(
                    "Акцент: палитра терминала · Alt+Y",
                    "Accent: terminal palette · Alt+Y"
                )
            }
            .into();
        }
    }

    pub fn toggle_language(&mut self) {
        let english = !crate::i18n::english();
        crate::i18n::set_english(english);
        self.config.language = Some(if english { "en" } else { "ru" }.to_owned());
        if self.save_config() {
            self.status = tr!("Язык интерфейса: русский", "Interface language: English").into();
        }
    }

    pub fn open_help(&mut self) {
        self.help_scroll = 0;
        self.help_query.clear();
        self.help_visible = true;
    }
    pub fn notification_enabled(&self, desktop: bool) -> bool {
        if desktop {
            self.config.desktop_notifications
        } else {
            self.config.sound_notifications
        }
    }
    pub fn toggle_notification(&mut self, desktop: bool) {
        let value = if desktop {
            &mut self.config.desktop_notifications
        } else {
            &mut self.config.sound_notifications
        };
        *value = !*value;
        self.status = format!(
            "{}: {}",
            if desktop {
                tr!("Desktop уведомления", "Desktop notifications")
            } else {
                tr!("Звук уведомлений", "Notification sound")
            },
            if *value {
                tr!("включены", "on")
            } else {
                tr!("выключены", "off")
            }
        );
        self.save_config();
    }
    pub fn resume_id(&self, id: String, project_path: PathBuf) -> AppAction {
        AppAction::Resume {
            id,
            project_path,
            model: self.current_model(),
        }
    }
    pub fn load() -> Self {
        let (config, config_error) = config::load();
        let config_writable = config_error.is_none();
        let mut app = Self::with_config(
            config,
            config_writable,
            sessions::HistoryScanner::new(),
            Ok(Default::default()),
        );
        app.reload_sessions();
        if app.history.is_ok() {
            app.history_loading = true;
            app.status = history_loading_text().to_owned();
        }
        if config::usage_enabled() {
            app.activity.load_limits(config::limits_path());
        }
        if let Some(error) = config_error {
            app.status.push_str(" · ");
            app.status.push_str(&error);
        }
        app
    }

    fn with_config(
        config: UserConfig,
        config_writable: bool,
        history_scanner: sessions::HistoryScanner,
        history: Result<sessions::ScanResult, String>,
    ) -> Self {
        let collapsed_projects = config.collapsed_projects.clone();
        Self {
            maximized: false,
            project: Default::default(),
            performance: String::new(),
            agent_scroll: 0,
            popup: None,
            activity: crate::events::Activity::default(),
            should_quit: false,
            focused_panel: if config.layout.sidebar_hidden {
                FocusPanel::Dialogue
            } else {
                FocusPanel::Projects
            },
            sessions: Vec::new(),
            rows: Vec::new(),
            selected_row: None,
            selected_session: None,
            collapsed_projects,
            search_query: String::new(),
            searching: false,
            renaming: false,
            new_chat_dialog: None,
            selecting_model: false,
            editing_codex_model: false,
            input_buffer: String::new(),
            status: String::new(),
            help_visible: false,
            help_scroll: 0,
            help_query: String::new(),
            help_scroll_limit: 0,
            folded: HashSet::new(),
            armed: None,
            reviews: HashMap::new(),
            shown_chats: HashMap::new(),
            saved_config: config.clone(),
            last_hidden: None,
            config,
            rename_session_id: None,
            config_writable,
            history_scanner,
            history_loading: false,
            history,
        }
    }

    pub fn flow_binding(&self, id: &str) -> Option<&str> {
        sessions::binding(&self.config.session_flows, id)
    }

    fn drop_handoff(&mut self, id: &str) {
        self.armed.take_if(|arm| arm.id == id);
    }

    /// Binds the chat to a task, or removes the binding; `false` if it was not saved.
    /// A handoff armed for the previous task is dropped.
    pub fn bind_flow(&mut self, id: &str, slug: Option<String>) -> bool {
        let previous = self.config.session_flows.clone();
        match slug {
            Some(slug) => self.config.session_flows.insert(id.to_owned(), slug),
            None => self.config.session_flows.remove(id),
        };
        if !self.save_config() {
            self.config.session_flows = previous;
            return false;
        }
        self.drop_handoff(id);
        overlay_bindings(&mut self.sessions, &self.config.session_flows);
        self.refresh_rows();
        true
    }

    pub fn reload_sessions(&mut self) {
        self.reload_with_open_sessions(&[], false, true);
    }

    pub fn sync_live_sessions(&mut self, open: &[crate::pty::OpenSession]) {
        self.reload_with_open_sessions(open, true, true);
    }

    pub fn poll_history(
        &mut self,
        processes: &mut crate::pty::PtyManager,
        mut rebind: impl FnMut(&str, &str),
    ) -> Option<bool> {
        if self.input_active() && !self.history_loading {
            return None;
        }
        if let Some(result) = self.history_scanner.take_result() {
            let mut changed = false;
            if let Ok(scan) = &result {
                processes.bind_codex(&scan.sessions, |old, new| {
                    changed = true;
                    rebind(old, new);
                    for snapshot in &mut self.config.workspaces {
                        snapshot.bind_codex(old, new);
                    }
                    if let Some(s) = self.sessions.iter_mut().find(|s| s.id == old) {
                        s.id = new.into();
                    }
                    rebind_chat(&mut self.config, self.popup.as_mut(), old, new);
                });
            }
            let history = result.map_err(|error| {
                trf!(
                    "Не удалось прочитать историю: {error}",
                    "Could not read the history: {error}"
                )
            });
            changed |= history != self.history;
            self.history = history;
            self.refresh_codex_limits();
            if std::mem::take(&mut self.history_loading) {
                self.finish_loading(&processes.open_sessions());
                return Some(true);
            }
            if changed {
                let preserve_status = self.status != tr!("0 чатов", "Chats: 0");
                self.reload_with_open_sessions(&processes.open_sessions(), preserve_status, false);
            }
            return Some(changed);
        }
        None
    }

    fn finish_loading(&mut self, open: &[crate::pty::OpenSession]) {
        // A configuration warning may follow the loading text.
        let warning = self
            .status
            .strip_prefix(history_loading_text())
            .map(str::to_owned);
        // The first row was selected in an incomplete list, not by the user.
        if self.selected_row == Some(0) && self.selected_session.is_none() {
            self.selected_row = None;
        }
        self.reload_with_open_sessions(open, warning.is_none(), false);
        if let Some(warning) = warning {
            self.status.push_str(&warning);
        }
        if let Some(dialog) = &mut self.new_chat_dialog {
            dialog.add_projects(self.sessions.iter().map(|s| s.project_path.as_path()));
        }
    }

    // Taken from every rollout: the newest file may be an old chat with an expired window.
    fn refresh_codex_limits(&mut self) {
        if !config::usage_enabled() {
            return;
        }
        let Ok(scan) = &self.history else { return };
        let limits = codex_limits(&scan.sessions, crate::events::unix_now());
        self.activity.set_codex_limits(limits);
    }

    fn reload_with_open_sessions(
        &mut self,
        open: &[crate::pty::OpenSession],
        preserve_status: bool,
        request_history: bool,
    ) {
        let selected_control = self
            .selected_row
            .and_then(|index| self.rows.get(index))
            .filter(|row| {
                matches!(
                    row,
                    SidebarRow::Flow(..) | SidebarRow::ShowMore(_) | SidebarRow::ShowLess(_)
                )
            })
            .cloned();
        let active_id = self
            .selected_session
            .and_then(|index| self.sessions.get(index))
            .map(|session| session.id.clone());
        let selected_chat_id = self
            .selected_row
            .and_then(|index| self.rows.get(index))
            .and_then(|row| match row {
                SidebarRow::Session(index) => {
                    self.sessions.get(*index).map(|session| session.id.clone())
                }
                _ => None,
            });
        let selected_project = self
            .selected_row
            .and_then(|index| self.rows.get(index))
            .and_then(|row| match row {
                SidebarRow::Project(path)
                | SidebarRow::ShowMore(path)
                | SidebarRow::ShowLess(path) => Some(path.clone()),
                _ => None,
            });
        let mut project_hints: HashMap<String, PathBuf> = self.config.session_projects.clone();
        for session in &self.sessions {
            project_hints.insert(session.id.clone(), session.project_path.clone());
        }
        let mut mapping_changed = false;
        for running in open {
            if running.id.starts_with("pending-codex-") {
                continue;
            }
            project_hints.insert(running.id.clone(), running.project_path.clone());
            if self.config.session_projects.get(&running.id) != Some(&running.project_path) {
                self.config
                    .session_projects
                    .insert(running.id.clone(), running.project_path.clone());
                mapping_changed = true;
            }
        }
        if request_history {
            if let Some(path) = sessions::default_history_path() {
                self.history_scanner.request(
                    path,
                    project_hints,
                    self.config.session_flows.clone(),
                );
            } else {
                self.history = Err(tr!("Переменная HOME не задана", "HOME is not set").to_owned());
            }
        }
        let (mut sessions, status) = match &self.history {
            Ok(result) => {
                let mut status = trf!("{} чатов", "Chats: {}", result.sessions.len());
                if result.unreadable_files > 0 {
                    status.push_str(&trf!(
                        " · пропущено файлов: {}",
                        " · files skipped: {}",
                        result.unreadable_files
                    ));
                }
                (result.sessions.clone(), status)
            }
            Err(error) => (Vec::new(), error.clone()),
        };
        if preserve_status && status.starts_with(tr!("Не удалось", "Could not")) {
            self.status = status;
            return;
        }
        for running in open {
            if !sessions.iter().any(|session| session.id == running.id) {
                let previous = self
                    .sessions
                    .iter()
                    .find(|session| session.id == running.id);
                sessions.push(Session {
                    codex: None,
                    history_path: previous.and_then(|session| session.history_path.clone()),
                    id: running.id.clone(),
                    project_path: running.project_path.clone(),
                    title: previous
                        .map(|session| session.title.clone())
                        .unwrap_or_else(|| running.title.clone()),
                    custom_title: previous.and_then(|session| session.custom_title.clone()),
                    context: previous.map(|s| s.context).unwrap_or_default(),
                    flow: previous.and_then(|session| session.flow.clone()),
                    detected_flow: previous.and_then(|session| session.detected_flow.clone()),
                    git_branch: previous.and_then(|session| session.git_branch.clone()),
                    updated_at: previous
                        .map(|session| session.updated_at)
                        .unwrap_or_else(std::time::SystemTime::now),
                });
            }
        }
        overlay_bindings(&mut sessions, &self.config.session_flows);
        sessions.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| left.project_path.cmp(&right.project_path))
                .then_with(|| left.id.cmp(&right.id))
        });
        let mut renamed_in_cli = false;
        for session in &sessions {
            if session.custom_title.is_some()
                && self
                    .sessions
                    .iter()
                    .find(|old| old.id == session.id)
                    .is_some_and(|old| old.custom_title != session.custom_title)
            {
                renamed_in_cli |= self.config.renamed_sessions.remove(&session.id).is_some();
            }
        }
        if renamed_in_cli || mapping_changed {
            self.save_config();
        }
        let unchanged = self.sessions.len() == sessions.len()
            && self.sessions.iter().zip(&sessions).all(|(old, new)| {
                old.id == new.id
                    && old.project_path == new.project_path
                    && old.title == new.title
                    && old.custom_title == new.custom_title
                    && old.context == new.context
                    && old.flow == new.flow
                    && old.detected_flow == new.detected_flow
                    && old.git_branch == new.git_branch
                    && old.updated_at == new.updated_at
            });
        if preserve_status && unchanged {
            return;
        }
        self.sessions = sessions;
        self.selected_session =
            active_id.and_then(|id| self.sessions.iter().position(|session| session.id == id));
        if !preserve_status {
            self.status = status;
        }
        self.rows.clear();
        self.selected_row = None;
        self.refresh_rows();
        if let Some(id) = selected_chat_id {
            self.selected_row = self
                .rows
                .iter()
                .position(|row| match row {
                    SidebarRow::Session(index) => self.sessions[*index].id == id,
                    _ => false,
                })
                .or(self.selected_row);
        }
        if let Some(path) = selected_project {
            self.selected_row = self
                .rows
                .iter()
                .position(|row| matches!(row, SidebarRow::Project(row_path) if row_path == &path));
        }
        if let Some(row) = selected_control {
            self.selected_row = self
                .rows
                .iter()
                .position(|item| item.same_row(&row))
                .or(self.selected_row);
        }
    }

    pub fn handle_key(&mut self, key: KeyCode) -> Option<AppAction> {
        if let Some(dialog) = &mut self.new_chat_dialog {
            return match dialog.handle_key(key) {
                DialogAction::None => None,
                DialogAction::Cancel => {
                    self.new_chat_dialog = None;
                    None
                }
                DialogAction::Launch(project_path) => Some(AppAction::NewChat {
                    project_path,
                    model: self.current_model(),
                }),
            };
        }
        if self.help_visible {
            match key {
                KeyCode::Esc if !self.help_query.is_empty() => {
                    self.help_query.clear();
                    self.help_scroll = 0;
                }
                KeyCode::Esc | KeyCode::Char('?') => self.help_visible = false,
                KeyCode::Backspace => {
                    self.help_query.pop();
                    self.help_scroll = 0;
                }
                KeyCode::Char(character) => {
                    self.help_query.push(character);
                    self.help_scroll = 0;
                }
                KeyCode::Home => self.help_scroll = 0,
                KeyCode::End => self.help_scroll = self.help_scroll_limit,
                KeyCode::PageUp => self.help_scroll = self.help_scroll.saturating_sub(10),
                KeyCode::PageDown => {
                    self.help_scroll = self
                        .help_scroll
                        .saturating_add(10)
                        .min(self.help_scroll_limit);
                }
                KeyCode::Up => self.help_scroll = self.help_scroll.saturating_sub(1),
                KeyCode::Down => {
                    self.help_scroll = self
                        .help_scroll
                        .saturating_add(1)
                        .min(self.help_scroll_limit);
                }
                _ => {}
            }
            return None;
        }
        if self.renaming || self.selecting_model {
            return self.handle_text_input(key);
        }
        if self.searching {
            match key {
                KeyCode::Esc => {
                    self.searching = false;
                    self.search_query.clear();
                    self.refresh_rows();
                }
                KeyCode::Enter => self.searching = false,
                KeyCode::Backspace => {
                    self.search_query.pop();
                    self.refresh_rows();
                }
                KeyCode::Char(character) => {
                    self.search_query.push(character);
                    self.refresh_rows();
                }
                _ => {}
            }
            return None;
        }

        match crate::commands::vim_arrow(key).unwrap_or(key) {
            KeyCode::Char(character) if Self::shortcut_character(character) == 'q' => {
                self.status = tr!("Выход: Alt+Q", "Exit: Alt+Q").into();
            }
            KeyCode::Char('?') => self.open_help(),
            KeyCode::Char('/') => self.searching = true,
            KeyCode::Char(character) if Self::shortcut_character(character) == 'f' => {
                self.searching = true
            }
            KeyCode::Esc => {
                self.search_query.clear();
                self.refresh_rows();
            }
            KeyCode::Up => self.move_selection(false),
            KeyCode::Down => self.move_selection(true),
            KeyCode::Left => self.set_selected_project_collapsed(true),
            KeyCode::Right => self.set_selected_project_collapsed(false),
            KeyCode::Enter => return self.activate_selected_row(),
            KeyCode::Char(character) if Self::shortcut_character(character) == 'r' => {
                self.begin_rename()
            }
            KeyCode::Char(character) if Self::shortcut_character(character) == 'p' => {
                self.toggle_pin()
            }
            KeyCode::Char(character) if Self::shortcut_character(character) == 'x' => {
                self.hide_selected_project()
            }
            KeyCode::Char(character) if Self::shortcut_character(character) == 'u' => {
                match self.last_hidden.clone() {
                    Some(path) => self.show_project(path),
                    None => {
                        self.status = tr!(
                            "Скрытые проекты: Alt+K, «скрытые»",
                            "Hidden projects: Alt+K, \"hidden\""
                        )
                        .into()
                    }
                }
            }
            KeyCode::Char(character) if Self::shortcut_character(character) == 'm' => {
                self.selecting_model = true;
                self.editing_codex_model = matches!(self.selected_row.and_then(|i|self.rows.get(i)),Some(SidebarRow::Session(i)) if crate::codex::is_codex(&self.sessions[*i].id));
                self.input_buffer = if self.editing_codex_model {
                    &self.config.codex_model
                } else {
                    &self.config.selected_model
                }
                .clone()
                .unwrap_or_default();
            }
            KeyCode::Char(character) if Self::shortcut_character(character) == 'o' => {
                return self.resume_action();
            }
            _ => {}
        }
        None
    }

    pub fn shortcut_character(character: char) -> char {
        let lower = character.to_lowercase().next().unwrap_or(character);
        match lower {
            'й' => 'q',
            'ц' => 'w',
            'у' => 'e',
            'к' => 'r',
            'е' => 't',
            'н' => 'y',
            'г' => 'u',
            'ш' => 'i',
            'щ' => 'o',
            'з' => 'p',
            'ф' => 'a',
            'ы' => 's',
            'в' => 'd',
            'а' => 'f',
            'п' => 'g',
            'р' => 'h',
            'о' => 'j',
            'л' => 'k',
            'д' => 'l',
            'я' => 'z',
            'ч' => 'x',
            'с' => 'c',
            'м' => 'v',
            'и' => 'b',
            'т' => 'n',
            'ь' => 'm',
            other => other,
        }
    }

    pub fn input_active(&self) -> bool {
        self.searching || self.renaming || self.new_chat_dialog.is_some() || self.selecting_model
    }

    pub fn cancel_input_modes(&mut self) {
        self.searching = false;
        self.search_query.clear();
        self.renaming = false;
        self.new_chat_dialog = None;
        self.selecting_model = false;
        self.rename_session_id = None;
        self.input_buffer.clear();
        self.refresh_rows();
    }

    pub fn project_hidden(&self, path: &Path) -> bool {
        self.config.hidden_projects.contains(path)
    }

    pub fn stage(&self, project: &Path, slug: &str) -> Option<&str> {
        let key = (project.to_owned(), slug.to_owned());
        self.history
            .as_ref()
            .ok()?
            .stages
            .get(&key)
            .map(String::as_str)
    }

    // Thousands of context tokens in the folder's most recent chat that has reported any.
    pub fn flow_thousands(&self, project: &Path, slug: &str) -> u64 {
        self.sessions
            .iter()
            .filter(|s| {
                s.project_path == project && s.flow.as_deref() == Some(slug) && s.context.tokens > 0
            })
            .max_by_key(|s| s.updated_at)
            .map_or(0, |s| s.context.tokens / 1000)
    }

    pub fn hidden_chats(&self, project: &Path) -> usize {
        self.sessions
            .iter()
            .filter(|session| session.project_path == project)
            .map(|s| (s.flow.is_some(), s.flow.as_ref().unwrap_or(&s.id)))
            .collect::<HashSet<_>>()
            .len()
            .saturating_sub(*self.shown_chats.get(project).unwrap_or(&10))
    }

    fn refresh_rows(&mut self) {
        let previous_selection = self
            .selected_row
            .and_then(|index| self.rows.get(index))
            .cloned();
        let query = self.search_query.to_lowercase();
        let mut groups: BTreeMap<PathBuf, Vec<usize>> = BTreeMap::new();

        for (index, session) in self.sessions.iter().enumerate() {
            if self.config.hidden_projects.contains(&session.project_path) {
                continue;
            }
            if !query.is_empty()
                && !session
                    .flow
                    .as_ref()
                    .is_some_and(|slug| slug.to_lowercase().contains(&query))
                && !self.display_title(index).to_lowercase().contains(&query)
                && !session
                    .project_path
                    .to_string_lossy()
                    .to_lowercase()
                    .contains(&query)
            {
                continue;
            }

            groups
                .entry(session.project_path.clone())
                .or_default()
                .push(index);
        }

        for project in &self.config.projects {
            if !self.config.hidden_projects.contains(project)
                && (query.is_empty() || project.to_string_lossy().to_lowercase().contains(&query))
            {
                groups.entry(project.clone()).or_default();
            }
        }

        for indices in groups.values_mut() {
            indices.sort_by(|left, right| {
                let left = &self.sessions[*left];
                let right = &self.sessions[*right];
                self.config
                    .pinned_sessions
                    .contains(&right.id)
                    .cmp(&self.config.pinned_sessions.contains(&left.id))
                    .then_with(|| right.updated_at.cmp(&left.updated_at))
                    .then_with(|| left.id.cmp(&right.id))
            });
        }

        self.rows.clear();
        let mut projects: Vec<_> = groups.into_iter().collect();
        // Stable sort preserves the existing path order for ordinary projects.
        projects.sort_by_key(|(path, _)| {
            crate::codex::scratch_chat(path)
                .map(|(date, number)| (std::cmp::Reverse(date.to_owned()), number))
        });
        for (project_path, session_indices) in projects {
            self.rows.push(SidebarRow::Project(project_path.clone()));
            if !self.collapsed_projects.contains(&project_path) || !query.is_empty() {
                let mut groups = Vec::<Vec<usize>>::new();
                let mut positions = HashMap::new();
                for index in session_indices {
                    if let Some(slug) = self.sessions[index].flow.as_ref() {
                        let pos = *positions.entry(slug).or_insert_with(|| {
                            groups.push(Vec::new());
                            groups.len() - 1
                        });
                        groups[pos].push(index);
                    } else {
                        groups.push(vec![index]);
                    }
                }
                let total = groups.len();
                let limit = if query.is_empty() {
                    *self.shown_chats.get(&project_path).unwrap_or(&10)
                } else {
                    total
                };
                for indices in groups.into_iter().take(limit) {
                    if let Some(slug) = &self.sessions[indices[0]].flow {
                        self.rows.push(SidebarRow::Flow(
                            project_path.clone(),
                            slug.clone(),
                            indices.len(),
                        ));
                        if query.is_empty()
                            && self.folded.contains(&(project_path.clone(), slug.clone()))
                        {
                            continue;
                        }
                    }
                    self.rows
                        .extend(indices.into_iter().map(SidebarRow::Session));
                }
                if total > limit {
                    self.rows.push(SidebarRow::ShowMore(project_path.clone()));
                }
                if query.is_empty() && limit > 10 && total > 10 {
                    self.rows.push(SidebarRow::ShowLess(project_path));
                }
            }
        }

        self.selected_row = previous_selection
            .and_then(|previous| self.rows.iter().position(|row| row.same_row(&previous)))
            .or_else(|| {
                self.rows.iter().position(|row| {
                    matches!(row, SidebarRow::Session(index) if Some(*index) == self.selected_session)
                })
            })
            .or_else(|| (!self.rows.is_empty()).then_some(0));

        if let Some(SidebarRow::Session(index)) = self
            .selected_row
            .and_then(|selected| self.rows.get(selected))
        {
            self.selected_session = Some(*index);
        }
    }

    fn move_selection(&mut self, down: bool) {
        if self.rows.is_empty() {
            self.selected_row = None;
            return;
        }

        let current = self.selected_row.unwrap_or(0);
        let next = match down {
            true => (current + 1) % self.rows.len(),
            false => (current + self.rows.len() - 1) % self.rows.len(),
        };
        self.selected_row = Some(next);
        if let SidebarRow::Session(index) = &self.rows[next] {
            self.selected_session = Some(*index);
        }
    }

    fn selected_project_path(&self) -> Option<PathBuf> {
        match self.selected_row.and_then(|index| self.rows.get(index))? {
            SidebarRow::Flow(path, ..)
            | SidebarRow::Project(path)
            | SidebarRow::ShowMore(path)
            | SidebarRow::ShowLess(path) => Some(path.clone()),
            SidebarRow::Session(index) => self
                .sessions
                .get(*index)
                .map(|session| session.project_path.clone()),
        }
    }

    fn set_selected_project_collapsed(&mut self, collapsed: bool) {
        let Some(project_path) = self.selected_project_path() else {
            return;
        };
        if collapsed {
            self.shown_chats.remove(&project_path);
            self.collapsed_projects.insert(project_path.clone());
        } else {
            self.collapsed_projects.remove(&project_path);
        }
        self.config.collapsed_projects = self.collapsed_projects.clone();
        self.save_config();
        self.refresh_rows();
        if collapsed {
            self.selected_row = self
                .rows
                .iter()
                .position(|row| matches!(row, SidebarRow::Project(path) if path == &project_path));
        }
    }

    fn activate_selected_row(&mut self) -> Option<AppAction> {
        match self
            .selected_row
            .and_then(|index| self.rows.get(index))
            .cloned()
        {
            Some(SidebarRow::Flow(path, slug, _)) => {
                let key = (path, slug);
                if !self.folded.remove(&key) {
                    self.folded.insert(key);
                }
                self.refresh_rows();
                None
            }
            Some(SidebarRow::ShowMore(path)) => {
                let first_new = self.selected_row;
                let count = self.shown_chats.entry(path).or_insert(10);
                *count = count.saturating_add(10);
                self.refresh_rows();
                self.selected_row = first_new.filter(|index| *index < self.rows.len());
                if let Some(SidebarRow::Session(index)) =
                    self.selected_row.and_then(|index| self.rows.get(index))
                {
                    self.selected_session = Some(*index);
                }
                None
            }
            Some(SidebarRow::ShowLess(path)) => {
                self.shown_chats.remove(&path);
                self.refresh_rows();
                self.selected_row = self.rows.iter().position(
                    |row| matches!(row, SidebarRow::Project(project) if project == &path),
                );
                None
            }
            Some(SidebarRow::Project(path)) => {
                self.shown_chats.remove(&path);
                if self.collapsed_projects.contains(&path) {
                    self.collapsed_projects.remove(&path);
                } else {
                    self.collapsed_projects.insert(path);
                }
                self.config.collapsed_projects = self.collapsed_projects.clone();
                self.save_config();
                self.refresh_rows();
                None
            }
            Some(SidebarRow::Session(index)) => {
                self.selected_session = Some(index);
                self.resume_action()
            }
            None => None,
        }
    }

    fn resume_action(&self) -> Option<AppAction> {
        let selected_row = self.selected_row.and_then(|index| self.rows.get(index))?;
        let index = match selected_row {
            SidebarRow::Session(index) => *index,
            SidebarRow::Flow(..) | SidebarRow::ShowMore(_) | SidebarRow::ShowLess(_) => {
                return None;
            }
            SidebarRow::Project(path) => self
                .selected_session
                .filter(|index| {
                    self.sessions
                        .get(*index)
                        .is_some_and(|s| &s.project_path == path)
                })
                .or_else(|| {
                    self.sessions
                        .iter()
                        .position(|session| &session.project_path == path)
                })?,
        };
        let session = self.sessions.get(index)?;
        Some(AppAction::Resume {
            id: session.id.clone(),
            project_path: session.project_path.clone(),
            model: self.current_model(),
        })
    }

    pub fn begin_new_chat(&mut self, active_project: Option<&Path>, open_projects: Vec<PathBuf>) {
        let selected_project = self.selected_project_path();
        let preferred = active_project.or(selected_project.as_deref());
        let projects = self
            .config
            .projects
            .iter()
            .cloned()
            .chain(
                self.sessions
                    .iter()
                    .map(|session| session.project_path.clone()),
            )
            .chain(open_projects);
        self.new_chat_dialog = Some(NewChatDialog::new(projects, preferred));
        self.help_visible = false;
    }

    pub fn finish_new_chat(&mut self, project_path: PathBuf) -> Option<String> {
        self.new_chat_dialog = None;
        self.search_query.clear();
        self.config.hidden_projects.remove(&project_path);
        self.collapsed_projects.remove(&project_path);
        self.config.collapsed_projects = self.collapsed_projects.clone();
        self.config.projects.insert(project_path);
        let saved = self.save_config();
        self.refresh_rows();
        (!saved).then(|| self.status.clone())
    }

    pub fn display_title(&self, index: usize) -> &str {
        let Some(session) = self.sessions.get(index) else {
            return "";
        };
        self.config
            .renamed_sessions
            .get(&session.id)
            .map(String::as_str)
            .unwrap_or(&session.title)
    }

    pub fn is_pinned(&self, index: usize) -> bool {
        self.sessions
            .get(index)
            .is_some_and(|session| self.config.pinned_sessions.contains(&session.id))
    }

    fn begin_rename(&mut self) {
        let selected_index = match self.selected_row.and_then(|index| self.rows.get(index)) {
            Some(SidebarRow::Session(index)) => Some(*index),
            Some(SidebarRow::Project(path)) => self.selected_session.filter(|index| {
                self.sessions
                    .get(*index)
                    .is_some_and(|session| &session.project_path == path)
            }),
            Some(SidebarRow::Flow(..) | SidebarRow::ShowMore(_) | SidebarRow::ShowLess(_)) => None,
            None => self.selected_session,
        };
        let Some(index) = selected_index else {
            self.status =
                tr!("Выберите чат для переименования", "Select a chat to rename").to_owned();
            return;
        };
        let Some(session) = self.sessions.get(index) else {
            return;
        };
        self.rename_session_id = Some(session.id.clone());
        self.input_buffer = self.display_title(index).to_owned();
        self.renaming = true;
    }

    fn handle_text_input(&mut self, key: KeyCode) -> Option<AppAction> {
        match key {
            KeyCode::Esc => {
                self.renaming = false;
                self.selecting_model = false;
                self.rename_session_id = None;
                self.input_buffer.clear();
            }
            KeyCode::Backspace => {
                self.input_buffer.pop();
            }
            KeyCode::Enter if self.renaming => self.commit_rename(),
            KeyCode::Enter if self.selecting_model => self.commit_model(),
            KeyCode::Char(character) => self.input_buffer.push(character),
            _ => {}
        }
        None
    }

    fn commit_rename(&mut self) {
        let Some(id) = self.rename_session_id.take() else {
            self.renaming = false;
            return;
        };
        let title = self.input_buffer.trim().to_owned();
        if title.is_empty() {
            self.rename_session_id = Some(id);
            self.status = tr!(
                "Название чата не может быть пустым",
                "A chat name cannot be empty"
            )
            .to_owned();
            return;
        }
        self.config.renamed_sessions.insert(id, title);
        self.renaming = false;
        self.input_buffer.clear();
        self.save_config();
        self.refresh_rows();
    }

    fn commit_model(&mut self) {
        let model = self.input_buffer.trim().to_owned();
        let target = if self.editing_codex_model {
            &mut self.config.codex_model
        } else {
            &mut self.config.selected_model
        };
        *target = (!model.is_empty()).then_some(model);
        self.selecting_model = false;
        self.input_buffer.clear();
        self.save_config();
    }

    pub fn current_model(&self) -> Option<String> {
        self.config
            .selected_model
            .as_ref()
            .filter(|model| !model.trim().is_empty())
            .cloned()
    }

    fn toggle_pin(&mut self) {
        let selected_index = match self.selected_row.and_then(|index| self.rows.get(index)) {
            Some(SidebarRow::Session(index)) => Some(*index),
            Some(SidebarRow::Project(path)) => self.selected_session.filter(|index| {
                self.sessions
                    .get(*index)
                    .is_some_and(|session| &session.project_path == path)
            }),
            Some(SidebarRow::Flow(..) | SidebarRow::ShowMore(_) | SidebarRow::ShowLess(_)) => None,
            None => self.selected_session,
        };
        let Some(id) = selected_index
            .and_then(|index| self.sessions.get(index))
            .map(|session| session.id.clone())
        else {
            self.status = tr!("Выберите чат для закрепления", "Select a chat to pin").to_owned();
            return;
        };
        if !self.config.pinned_sessions.remove(&id) {
            self.config.pinned_sessions.insert(id);
        }
        self.save_config();
        self.refresh_rows();
    }

    fn hide_selected_project(&mut self) {
        let Some(path) = self.selected_project_path() else {
            return;
        };
        let previous_config = self.config.clone();
        let previous_collapsed = self.collapsed_projects.clone();

        self.config.hidden_projects.insert(path.clone());
        self.config.projects.remove(&path);
        self.collapsed_projects.remove(&path);
        self.config.collapsed_projects = self.collapsed_projects.clone();

        if !self.save_config() {
            self.config = previous_config;
            self.collapsed_projects = previous_collapsed;
            return;
        }

        if self
            .selected_session
            .and_then(|index| self.sessions.get(index))
            .is_some_and(|session| session.project_path == path)
        {
            self.selected_session = None;
        }
        self.refresh_rows();
        self.status = trf!(
            "Проект скрыт: {} · U/Г вернуть",
            "Project hidden: {} · U to restore",
            path.display()
        );
        self.last_hidden = Some(path);
    }

    pub fn hidden_projects(&self) -> Vec<PathBuf> {
        let mut paths: Vec<_> = self.config.hidden_projects.iter().cloned().collect();
        paths.sort();
        paths
    }

    pub fn show_project(&mut self, path: PathBuf) {
        let previous = self.config.clone();
        self.config.hidden_projects.remove(&path);
        // Hiding also removed it from the added projects, and it may have no chats.
        self.config.projects.insert(path.clone());
        if !self.save_config() {
            self.config = previous;
            return;
        }
        self.last_hidden.take_if(|hidden| *hidden == path);
        self.refresh_rows();
        self.selected_row = self
            .rows
            .iter()
            .position(|row| matches!(row, SidebarRow::Project(row_path) if *row_path == path))
            .or(self.selected_row);
        self.status = trf!(
            "Проект возвращён: {}",
            "Project restored: {}",
            path.display()
        );
    }

    pub fn title_for_id(&self, id: &str) -> Option<&str> {
        self.config
            .renamed_sessions
            .get(id)
            .map(String::as_str)
            .or_else(|| {
                self.sessions
                    .iter()
                    .find(|session| session.id == id)
                    .map(|session| session.title.as_str())
            })
    }

    pub fn display_title_for_id(&self, id: &str) -> String {
        self.title_for_id(id).unwrap_or(id).to_owned()
    }

    pub fn select_session_id(&mut self, id: Option<&str>, project_path: Option<&Path>) {
        let index = id.and_then(|id| self.sessions.iter().position(|session| session.id == id));
        self.selected_session = index;
        self.selected_row = index
            .and_then(|index| {
                self.rows.iter().position(
                    |row| matches!(row, SidebarRow::Session(row_index) if *row_index == index),
                )
            })
            .or_else(|| {
                project_path.and_then(|path| {
                    self.rows.iter().position(
                        |row| matches!(row, SidebarRow::Project(row_path) if row_path == path),
                    )
                })
            });
    }

    fn save_config(&mut self) -> bool {
        if !self.config_writable {
            self.status = tr!(
                "Настройки не сохранены: конфиг повреждён или недоступен",
                "Settings not saved: the config is damaged or unavailable"
            )
            .to_owned();
            return false;
        }
        match config::save(&self.saved_config, &self.config) {
            Ok(merged) => {
                // Take over the lists changed by another window, but not its layout,
                // models and switches: those must not jump in this one.
                self.config.workspaces = merged.workspaces;
                self.config.projects = merged.projects;
                self.config.session_projects = merged.session_projects;
                self.config.hidden_projects = merged.hidden_projects;
                self.config.pinned_sessions = merged.pinned_sessions;
                self.config.renamed_sessions = merged.renamed_sessions;
                self.config.session_flows = merged.session_flows;
                self.saved_config = self.config.clone();
                true
            }
            Err(error) => {
                self.status = trf!(
                    "Не удалось сохранить настройки: {error}",
                    "Could not save the settings: {error}"
                );
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{Entry, Kind, Popup, Target};
    use serde_json::{Value, json};
    use std::fs;

    const PENDING: &str = "pending-codex-new";
    const SAVED: &str = "Состояние сохранено. Продолжение в новом диалоге: ";

    fn chat(id: &str, detected: Option<&str>) -> Session {
        Session {
            codex: None,
            id: id.into(),
            project_path: "/work".into(),
            history_path: None,
            title: id.into(),
            custom_title: None,
            context: Default::default(),
            flow: detected.map(str::to_owned),
            detected_flow: detected.map(str::to_owned),
            git_branch: None,
            updated_at: std::time::UNIX_EPOCH,
        }
    }

    fn jsonl(rows: &[Value]) -> String {
        rows.iter().map(|row| format!("{row}\n")).collect()
    }

    #[test]
    fn open_chats_are_grouped_by_project_and_task() {
        use crate::open_chats::{Row, order, rows};
        let open = |id: &str, project: &str| crate::pty::OpenSession {
            id: id.into(),
            title: id.into(),
            project_path: project.into(),
            active: id == "a",
            running: true,
        };
        let mut app = App::with_config(
            UserConfig::default(),
            false,
            sessions::HistoryScanner::new(),
            Ok(Default::default()),
        );
        app.sessions = [("a", None), ("b", None), ("c", Some("demo")), ("d", None)]
            .map(|(id, flow)| chat(id, flow))
            .into();
        let mut chats = vec![
            open("a", "/x/api"),
            open("b", "/y/api"),
            open("c", "/x/api"),
            open("d", "/x/api"),
        ];
        let ids = order(&app, &chats);
        assert_eq!(ids, ["c", "a", "d", "b"]);
        chats.sort_by_key(|chat| ids.iter().position(|id| *id == chat.id));
        assert_eq!(order(&app, &chats), ids);
        // The active chat is on screen, so only the others wait.
        app.activity.unread.extend(["a".into(), "c".into()]);
        let project = |name: &str, chats, waiting| Row::Project {
            name: name.into(),
            chats,
            waiting,
        };
        assert_eq!(
            rows(&app, &chats),
            [
                project("api (x)", 3, 1),
                Row::Task(Some("demo".into())),
                Row::Chat(0, true),
                Row::Task(None),
                Row::Chat(1, true),
                Row::Chat(2, true),
                project("api (y)", 1, 0),
                Row::Chat(3, false),
            ]
        );
        assert_eq!(rows(&app, &chats[3..]), [Row::Chat(0, false)]);
        assert!(rows(&app, &[]).is_empty());
    }

    #[test]
    fn task_folder_stays_selected_when_it_gets_another_chat() {
        let mut app = App::with_config(
            UserConfig::default(),
            false,
            sessions::HistoryScanner::new(),
            Ok(sessions::ScanResult {
                sessions: vec![chat("a", Some("demo"))],
                ..Default::default()
            }),
        );
        app.reload_with_open_sessions(&[], true, false);
        let folder = |app: &App| {
            app.rows
                .iter()
                .position(|row| matches!(row, SidebarRow::Flow(..)))
        };
        app.selected_row = folder(&app);
        assert!(app.selected_row.is_some());
        app.history
            .as_mut()
            .unwrap()
            .sessions
            .push(chat("b", Some("demo")));
        app.reload_with_open_sessions(&[], true, false);
        assert!(matches!(
            app.rows[app.selected_row.unwrap()],
            SidebarRow::Flow(_, _, 2)
        ));
        assert_eq!(app.selected_row, folder(&app));
    }

    #[test]
    fn manual_binding_overrides_survives_and_unbinds() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let claude = root.join("claude");
        let codex = root.join("codex/sessions");
        let project = root.join("project");
        fs::create_dir_all(&claude).unwrap();
        fs::create_dir_all(&codex).unwrap();
        fs::write(
            claude.join("chat.jsonl"),
            jsonl(&[
                json!({"type":"user","sessionId":"chat","cwd":project,
                    "message":{"content":"/z-flow a"}}),
                json!({"type":"assistant","sessionId":"chat","message":{
                    "usage":{"input_tokens":5000},
                    "content":format!("{SAVED}`/z-flow b`")}}),
            ]),
        )
        .unwrap();
        let thread = uuid::Uuid::new_v4().to_string();
        let permanent = format!("codex-{thread}");
        let scan = |config: &UserConfig| {
            let mut found = sessions::scan_both(
                &claude,
                &HashMap::new(),
                &config.session_flows,
                Some(&codex),
            )
            .unwrap()
            .sessions;
            found.sort_by(|left, right| left.id.cmp(&right.id));
            found
        };
        let saved = root.join("config.json");
        let reload = |config: &UserConfig| -> UserConfig {
            config::write_private(&saved, &serde_json::to_vec_pretty(config).unwrap()).unwrap();
            serde_json::from_slice(&fs::read(&saved).unwrap()).unwrap()
        };
        let mut config = UserConfig::default();
        for id in ["chat", PENDING] {
            config.session_flows.insert(id.into(), "b".into());
        }

        // The new Codex chat has no rollout yet.
        let mut open = scan(&config);
        open.push(chat(PENDING, None));
        overlay_bindings(&mut open, &config.session_flows);
        assert!(open.iter().all(|s| s.flow.as_deref() == Some("b")));
        assert_eq!(open.len(), 2);

        fs::write(
            codex.join(format!("rollout-date-{thread}.jsonl")),
            jsonl(&[
                json!({"type":"session_meta","payload":{"id":thread,"cwd":project}}),
                json!({"type":"event_msg","payload":{"type":"agent_message",
                    "message":format!("{SAVED}`$zc-flow b`")}}),
            ]),
        )
        .unwrap();
        rebind_chat(&mut config, None, PENDING, &permanent);
        let mut config = reload(&config);
        assert_eq!(config.session_flows.len(), 2);
        let bound = scan(&config);
        assert_eq!(bound[0].id, "chat");
        assert_eq!(bound[0].flow.as_deref(), Some("b"));
        assert_eq!(bound[0].detected_flow.as_deref(), Some("a"));
        assert_eq!(bound[0].context.tokens, 5000);
        assert!(bound[0].context.handoff);
        assert_eq!(bound[1].id, permanent);
        assert_eq!(bound[1].flow.as_deref(), Some("b"));
        assert_eq!(bound[1].detected_flow, None);
        assert!(bound[1].context.handoff);

        config.session_flows.clear();
        let mut unbound = bound;
        overlay_bindings(&mut unbound, &config.session_flows);
        assert_eq!(unbound[0].flow.as_deref(), Some("a"));
        assert_eq!(unbound[1].flow, None);
        let restored = scan(&reload(&config));
        assert_eq!(restored[0].flow.as_deref(), Some("a"));
        assert!(!restored[0].context.handoff);
        assert_eq!(restored[1].flow, None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stale_scan_and_open_picker_follow_the_binding() {
        let mut stale = [chat("chat", Some("a")), chat("other", Some("a"))];
        stale[0].context.handoff = true;
        let mut config = UserConfig::default();
        config.session_flows.insert("chat".into(), "b".into());
        config
            .session_flows
            .insert("other".into(), "../escape".into());
        overlay_bindings(&mut stale, &config.session_flows);
        assert_eq!(stale[0].flow.as_deref(), Some("b"));
        assert!(!stale[0].context.handoff);
        assert_eq!(stale[1].flow.as_deref(), Some("a"));

        let mut popup = Popup::new(
            Kind::Flows,
            vec![Entry {
                label: "demo".into(),
                target: Target::Bind(PENDING.into(), Some("demo".into())),
            }],
        );
        rebind_chat(&mut config, Some(&mut popup), PENDING, "codex-new");
        assert!(matches!(
            &popup.entries[0].target,
            Target::Bind(id, _) if id == "codex-new"
        ));
    }

    #[test]
    fn codex_limits_use_the_newest_report_of_all_chats() {
        let report = |age: u64, limits_at: Option<u64>, used: u8, reset: u64| {
            let mut session = chat("codex", None);
            session.updated_at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(age);
            session.codex = Some(crate::codex::Snapshot {
                usage: crate::events::Usage {
                    percentages: [None, Some(used), None],
                    resets_at: [Some(reset), None],
                    ..Default::default()
                },
                limits_at,
                ..Default::default()
            });
            session
        };
        for (sessions, expected) in [
            // The newest file has an expired window.
            ([report(90, None, 70, 95), report(80, None, 40, 200)], 40),
            // The newest file only repeats an old report.
            (
                [report(90, Some(10), 70, 200), report(80, Some(75), 40, 150)],
                40,
            ),
        ] {
            assert_eq!(
                codex_limits(&sessions, 100).effective(100),
                [Some(expected), None]
            );
        }
    }

    #[test]
    fn rebinding_drops_only_the_handoff_of_that_chat() {
        for (armed, saved, kept) in [
            ("chat", true, false),
            ("other", true, true),
            ("chat", false, true),
        ] {
            let mut app = App::with_config(
                UserConfig::default(),
                false,
                sessions::HistoryScanner::new(),
                Ok(Default::default()),
            );
            app.armed = Some(crate::flow::Arm::for_test(armed));
            if saved {
                app.drop_handoff("chat");
            } else {
                assert!(!app.bind_flow("chat", Some("b".into())));
            }
            assert_eq!(app.armed.is_some(), kept, "{armed} {saved}");
        }
    }

    #[test]
    fn unsaved_binding_is_rolled_back_and_reported() {
        let mut config = UserConfig::default();
        config.session_flows.insert("chat".into(), "a".into());
        // A read-only config fails every save without touching the disk.
        let mut app = App::with_config(
            config,
            false,
            sessions::HistoryScanner::new(),
            Ok(Default::default()),
        );
        app.sessions.push(chat("chat", Some("a")));
        for slug in [Some("b".to_owned()), None] {
            assert!(!app.bind_flow("chat", slug));
            assert_eq!(app.flow_binding("chat"), Some("a"));
            assert_eq!(app.sessions[0].flow.as_deref(), Some("a"));
            assert!(app.status.starts_with("Настройки не сохранены"));
        }
    }
}
