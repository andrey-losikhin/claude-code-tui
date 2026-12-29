//! Named local workspace snapshots; no transcript or editor buffer copies.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ratatui::layout::Rect;
use serde::{Deserialize, Serialize};

use crate::{
    app::{App, FocusPanel},
    config::LayoutConfig,
    notes::NotesManager,
    pty::PtyManager,
    workspace::{Entry, Kind, Popup, Target},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chat {
    pub id: String,
    pub project: PathBuf,
    pub title: String,
    pub transcript: Option<PathBuf>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub id: String,
    pub name: String,
    pub chats: Vec<Chat>,
    pub active_chat: Option<String>,
    pub visible_notes: Vec<String>,
    pub layout: LayoutConfig,
    pub maximized: bool,
    pub focus: FocusPanel,
    pub model: Option<String>,
    #[serde(default)]
    pub codex_model: Option<String>,
}
impl Snapshot {
    fn capture(name: String, app: &App, processes: &PtyManager, notes: &NotesManager) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            chats: processes
                .open_sessions()
                .into_iter()
                .map(|chat| Chat {
                    transcript: app
                        .sessions
                        .iter()
                        .find(|s| s.id == chat.id)
                        .and_then(|s| s.history_path.clone()),
                    id: chat.id,
                    project: chat.project_path,
                    title: chat.title,
                })
                .collect(),
            active_chat: processes.active_id().map(str::to_owned),
            visible_notes: notes.visible_ids(),
            layout: app.saved_layout(),
            maximized: app.maximized,
            focus: app.focused_panel,
            model: app.workspace_model(),
            codex_model: app.codex_model().map(str::to_owned),
        }
    }
    /// Forgets the active chat and notes that are not among the chats.
    fn keep_known_chats(&mut self) {
        let known = |id: &String| self.chats.iter().any(|chat| chat.id == *id);
        self.visible_notes.retain(known);
        self.active_chat.take_if(|id| !known(id));
    }
    pub fn bind_codex(&mut self, old: &str, new: &str) {
        for chat in &mut self.chats {
            if chat.id == old {
                chat.id = new.into();
            }
        }
        if self.active_chat.as_deref() == Some(old) {
            self.active_chat = Some(new.into());
        }
    }
    fn validate(&self) -> Result<(), String> {
        if self.chats.len() > 256 || uuid::Uuid::parse_str(&self.id).is_err() {
            return Err(tr!("Повреждён снимок сессии", "The session snapshot is damaged").into());
        }
        let mut ids = HashSet::new();
        for chat in &self.chats {
            if (uuid::Uuid::parse_str(&chat.id).is_err()
                && crate::codex::native(&chat.id).is_none()
                && !(chat.transcript.is_none()
                    && chat
                        .id
                        .strip_prefix("pending-")
                        .and_then(crate::codex::native)
                        .is_some()))
                || !ids.insert(&chat.id)
                || !chat.project.is_absolute()
            {
                return Err(tr!(
                    "Некорректный UUID или путь в сессии",
                    "Invalid UUID or path in the session"
                )
                .into());
            }
        }
        if self
            .active_chat
            .as_ref()
            .is_some_and(|id| !ids.contains(id))
            || self.visible_notes.iter().any(|id| !ids.contains(id))
        {
            return Err(tr!(
                "Сессия ссылается на отсутствующий чат",
                "The session refers to a missing chat"
            )
            .into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug)]
pub enum Action {
    Menu(String),
    SaveAs,
    Save,
    SaveClose,
    CloseAsk,
    Close,
    RestoreAsk(String),
    Restore(String),
    Rename(String),
    DeleteAsk(String),
    Delete(String),
    Name(String),
    Back,
    /// Opens the chats left by the previous run next to the current ones.
    OpenLast,
}
enum Naming {
    Save { close: bool },
    Rename(String),
}
enum Pending {
    Close,
    Restore(Snapshot),
}
#[derive(Default)]
pub struct Manager {
    active: Option<String>,
    naming: Option<Naming>,
    pending: Option<Pending>,
    last: Option<Snapshot>,
    record: Option<Record>,
}

/// The chats open in this window, kept on disk for the next run. The lock is held while the
/// window lives, so a file that can be locked was left by a finished one.
struct Record {
    file: std::fs::File,
    path: PathBuf,
    key: (Vec<String>, Option<String>, Vec<String>),
}
impl Record {
    fn create(directory: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(directory)?;
        let path = directory.join(format!("{}.json", uuid::Uuid::new_v4()));
        let file = crate::config::open_private(&path)?;
        crate::config::lock_file(&file, false)?;
        Ok(Self {
            file,
            path,
            key: Default::default(),
        })
    }
    fn write(&mut self, snapshot: Option<&Snapshot>) -> std::io::Result<()> {
        use std::io::{Seek, Write};
        // Written in place: a replaced file would lose the lock.
        self.file.set_len(0)?;
        self.file.rewind()?;
        if let Some(snapshot) = snapshot {
            self.file.write_all(&serde_json::to_vec(snapshot)?)?;
        }
        Ok(())
    }
}
impl Drop for Record {
    fn drop(&mut self) {
        if self.file.metadata().is_ok_and(|meta| meta.len() == 0) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Takes the newest list left by a finished window. Older ones wait for the next window, but
/// not longer than a week.
fn take_last(directory: &Path) -> Option<Snapshot> {
    const KEEP: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);
    let mut left: Vec<_> = std::fs::read_dir(directory)
        .ok()?
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|entry| {
            let meta = entry.metadata().ok().filter(|meta| meta.is_file())?;
            Some((meta.modified().ok()?, entry.path()))
        })
        .collect();
    left.sort();
    let mut last = None;
    for (modified, path) in left.into_iter().rev() {
        if last.is_some() && modified.elapsed().is_ok_and(|age| age < KEEP) {
            continue;
        }
        let Ok(file) = crate::config::open_private(&path) else {
            continue;
        };
        if crate::config::lock_file(&file, false).is_err() {
            continue;
        }
        if last.is_none() {
            last = serde_json::from_reader::<_, Snapshot>(&file)
                .ok()
                .filter(|snapshot| !snapshot.chats.is_empty() && snapshot.validate().is_ok());
        }
        let _ = std::fs::remove_file(&path);
    }
    last
}

/// Starts the chats of a snapshot and opens their notes; returns what failed.
fn start_chats(
    snapshot: &Snapshot,
    app: &App,
    processes: &mut PtyManager,
    notes: &mut NotesManager,
    bounds: Rect,
) -> Vec<String> {
    let (chat_area, note_area) = crate::ui::configured_dialog_areas(bounds, true, &snapshot.layout);
    let mut errors = Vec::new();
    for chat in &snapshot.chats {
        match processes.start(
            Some(&chat.id),
            chat.title.clone(),
            &chat.project,
            if has_transcript(app, chat) {
                crate::pty::Launch::Resume(&chat.id)
            } else {
                crate::pty::Launch::New
            },
            if crate::codex::is_codex(&chat.id) {
                snapshot.codex_model.as_deref()
            } else {
                snapshot.model.as_deref()
            },
            chat_area,
        ) {
            Ok(_) => {
                if snapshot.visible_notes.contains(&chat.id)
                    && let Err(error) =
                        notes.open(&chat.id, &chat.project, note_area.unwrap_or(chat_area))
                {
                    errors.push(trf!("Заметка {}: {error}", "Note {}: {error}", chat.id));
                }
            }
            Err(error) => errors.push(trf!("Чат {}: {error}", "Chat {}: {error}", chat.id)),
        }
    }
    if snapshot
        .active_chat
        .as_deref()
        .is_some_and(|id| processes.is_running(id))
    {
        processes.select_active(snapshot.active_chat.as_deref());
    }
    errors
}

fn has_transcript(app: &App, chat: &Chat) -> bool {
    app.sessions
        .iter()
        .find(|s| s.id == chat.id)
        .and_then(|s| s.history_path.as_ref())
        .or(chat.transcript.as_ref())
        .is_some_and(|path| path.is_file())
}

fn entry(label: impl Into<String>, action: Action) -> Entry {
    Entry {
        label: label.into(),
        target: Target::Workspace(action),
    }
}
fn show(app: &mut App, entries: Vec<Entry>, hint: &str) {
    let mut popup = Popup::new(Kind::Workspaces, entries);
    popup.hint = hint.into();
    app.popup = Some(popup);
}
fn valid_name(name: &str, items: &[Snapshot], excluding: Option<&str>) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(tr!(
            "Название: от 1 до 80 символов без управляющих знаков",
            "Name: 1 to 80 characters, no control characters"
        )
        .into());
    }
    if items.iter().any(|item| {
        Some(item.id.as_str()) != excluding && item.name.to_lowercase() == name.to_lowercase()
    }) {
        return Err(tr!(
            "Сессия с таким названием уже есть",
            "A session with this name already exists"
        )
        .into());
    }
    Ok(name.into())
}
impl Manager {
    /// Finds the chats left by the previous run and starts recording those of this one.
    pub fn new(directory: Option<PathBuf>) -> Self {
        let Some(directory) = directory else {
            return Self::default();
        };
        let last = take_last(&directory);
        // Without the file only the offer after a restart is lost.
        let mut record = Record::create(&directory).ok();
        // Until something is opened, the offer is kept for the next run.
        if let Some(record) = &mut record
            && last.is_some()
        {
            let _ = record.write(last.as_ref());
        }
        Self {
            last,
            record,
            ..Self::default()
        }
    }
    /// Remembers the open chats when they change.
    pub fn record(&mut self, app: &App, processes: &PtyManager, notes: &NotesManager) {
        let Some(record) = &mut self.record else {
            return;
        };
        let key = (
            processes.running_ids(),
            processes.active_id().map(str::to_owned),
            notes.visible_ids(),
        );
        if key == record.key {
            return;
        }
        let mut snapshot = Snapshot::capture(
            tr!("Прошлые чаты", "Previous chats").into(),
            app,
            processes,
            notes,
        );
        snapshot.chats.retain(|chat| key.0.contains(&chat.id));
        snapshot.keep_known_chats();
        let _ = record.write((!snapshot.chats.is_empty()).then_some(&snapshot));
        record.key = key;
    }
    /// How many chats of the previous run can be opened.
    pub fn last_chats(&self) -> usize {
        self.last.as_ref().map_or(0, |last| last.chats.len())
    }
    /// Drops from the offer what cannot be resumed. Needs the loaded history.
    pub fn check_last(&mut self, app: &App) {
        if let Some(last) = &mut self.last {
            last.chats
                .retain(|chat| chat.project.is_dir() && has_transcript(app, chat));
            last.keep_known_chats();
        }
        if self.last.take_if(|last| last.chats.is_empty()).is_some()
            && let Some(record) = &mut self.record
            && record.key.0.is_empty()
        {
            let _ = record.write(None);
        }
    }
    pub fn open(&mut self, app: &mut App) {
        self.naming = None;
        app.cancel_input_modes();
        app.help_visible = false;
        let mut entries = Vec::new();
        if self.last_chats() > 0 {
            entries.push(entry(
                trf!(
                    "Открыть прошлые чаты: {}",
                    "Open previous chats: {}",
                    self.last_chats()
                ),
                Action::OpenLast,
            ));
        }
        entries.push(entry(
            tr!("Сохранить как новую сессию", "Save as a new session"),
            Action::SaveAs,
        ));
        if self
            .active
            .as_ref()
            .is_some_and(|id| app.workspaces().iter().any(|s| &s.id == id))
        {
            entries.push(entry(
                tr!(
                    "Обновить текущую сохранённую сессию",
                    "Update the current saved session"
                ),
                Action::Save,
            ));
        }
        entries.push(entry(
            tr!(
                "Сохранить и закрыть текущие чаты",
                "Save and close the current chats"
            ),
            Action::SaveClose,
        ));
        entries.push(entry(
            tr!(
                "Закрыть текущие чаты без обновления снимка",
                "Close the current chats without updating the snapshot"
            ),
            Action::CloseAsk,
        ));
        entries.extend(app.workspaces().iter().map(|s| {
            entry(
                trf!(
                    "{}{} · {} чатов",
                    "{}{} · chats: {}",
                    if self.active.as_ref() == Some(&s.id) {
                        "● "
                    } else {
                        ""
                    },
                    s.name,
                    s.chats.len()
                ),
                Action::Menu(s.id.clone()),
            )
        }));
        show(
            app,
            entries,
            tr!(
                "Поиск · Enter выбрать · закрытие остановит CLI",
                "Search · Enter select · closing stops the CLI"
            ),
        );
    }
    fn ask_name(&mut self, app: &mut App, naming: Naming, initial: String) {
        self.naming = Some(naming);
        let mut popup = Popup::new(Kind::WorkspaceName, vec![]);
        popup.query = initial;
        popup.hint = tr!(
            "Введите название · Enter сохранить",
            "Type a name · Enter save"
        )
        .into();
        app.popup = Some(popup);
    }
    fn confirm(app: &mut App, label: String, action: Action) {
        show(
            app,
            vec![
                entry(tr!("Отмена", "Cancel"), Action::Back),
                entry(label, action),
            ],
            tr!(
                "Подтверждение · выберите действие",
                "Confirmation · choose an action"
            ),
        );
    }
    pub fn cancel_pending(&mut self) {
        self.pending = None;
    }
    pub fn cancel_from_editor_key(
        &mut self,
        key: &crossterm::event::KeyEvent,
        app: &App,
        notes: &mut NotesManager,
    ) {
        use crossterm::event::KeyCode;
        if self.pending.is_some()
            && notes.exit_requested
            && app.focused_panel == FocusPanel::Notes
            && key.modifiers.is_empty()
            && matches!(key.code, KeyCode::Esc | KeyCode::Char('c' | 'C'))
        {
            // Still forward the key so Neovim dismisses its own confirmation.
            self.pending = None;
            notes.cancel_exit();
        }
    }
    pub fn cancel_if_needed(&mut self, notes: &NotesManager) {
        if !notes.exit_requested {
            self.pending = None;
        }
    }
    pub fn handle(
        &mut self,
        action: Action,
        app: &mut App,
        processes: &mut PtyManager,
        notes: &mut NotesManager,
        area: Rect,
    ) {
        if let Err(error) = self.perform(action, app, processes, notes, area) {
            app.status = error;
        }
    }
    fn save(
        &mut self,
        app: &mut App,
        processes: &PtyManager,
        notes: &NotesManager,
        name: String,
        existing: Option<String>,
    ) -> Result<(), String> {
        let name = valid_name(&name, app.workspaces(), existing.as_deref())?;
        let mut snapshot = Snapshot::capture(name, app, processes, notes);
        // Only visible notes belonging to this set of chats are included.
        snapshot
            .visible_notes
            .retain(|id| snapshot.chats.iter().any(|c| &c.id == id));
        snapshot.validate()?;
        let mut items = app.workspaces().to_vec();
        if let Some(id) = existing {
            snapshot.id = id.clone();
            let index = items
                .iter()
                .position(|s| s.id == id)
                .ok_or(tr!("Сессия не найдена", "Session not found"))?;
            items[index] = snapshot.clone();
        } else {
            if items.len() >= 128 {
                return Err(tr!(
                    "Достигнут лимит: 128 сохранённых сессий",
                    "Limit reached: 128 saved sessions"
                )
                .into());
            }
            items.push(snapshot.clone());
        }
        if !app.store_workspaces(items) {
            return Err(app.status.clone());
        }
        self.active = Some(snapshot.id);
        app.status = trf!("Сессия сохранена: {}", "Session saved: {}", snapshot.name);
        Ok(())
    }
    fn perform(
        &mut self,
        action: Action,
        app: &mut App,
        processes: &mut PtyManager,
        notes: &mut NotesManager,
        area: Rect,
    ) -> Result<(), String> {
        match action {
            Action::OpenLast if app.history_loading => {
                return Err(tr!(
                    "История ещё загружается, повторите чуть позже",
                    "The history is still loading, try again shortly"
                )
                .into());
            }
            Action::OpenLast => {
                self.check_last(app);
                let mut last = self
                    .last
                    .take()
                    .ok_or(tr!("Прошлых чатов нет", "There are no previous chats"))?;
                // Settings changed since then must stay.
                last.layout = app.saved_layout();
                last.model = app.workspace_model();
                last.codex_model = app.codex_model().map(str::to_owned);
                let errors = start_chats(&last, app, processes, notes, area);
                app.sync_live_sessions(&processes.open_sessions());
                app.select_session_id(processes.active_id(), processes.active_project_path());
                app.focused_panel = FocusPanel::Dialogue;
                app.status = if errors.is_empty() {
                    trf!(
                        "Открыты прошлые чаты: {}",
                        "Previous chats opened: {}",
                        last.chats.len()
                    )
                } else {
                    errors.join("; ")
                };
            }
            Action::Back => self.open(app),
            Action::Menu(id) => {
                let item = app
                    .workspaces()
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or(tr!("Сессия не найдена", "Session not found"))?;
                show(
                    app,
                    vec![
                        entry(
                            trf!("Открыть «{}»", "Open \"{}\"", item.name),
                            Action::RestoreAsk(id.clone()),
                        ),
                        entry(tr!("Переименовать", "Rename"), Action::Rename(id.clone())),
                        entry(
                            tr!("Удалить сохранённый набор", "Delete the saved set"),
                            Action::DeleteAsk(id),
                        ),
                        entry(tr!("Назад", "Back"), Action::Back),
                    ],
                    tr!(
                        "Истории и заметки сохраняются",
                        "Histories and notes are kept"
                    ),
                );
            }
            Action::SaveAs => self.ask_name(app, Naming::Save { close: false }, String::new()),
            Action::Save | Action::SaveClose => {
                let close = matches!(action, Action::SaveClose);
                let existing = self
                    .active
                    .as_ref()
                    .and_then(|id| app.workspaces().iter().find(|s| &s.id == id))
                    .cloned();
                if let Some(item) = existing {
                    self.save(app, processes, notes, item.name, Some(item.id))?;
                    if close {
                        Self::confirm(
                            app,
                            tr!(
                                "Закрыть чаты (остановить CLI)",
                                "Close the chats (stop the CLI)"
                            )
                            .into(),
                            Action::Close,
                        );
                    }
                } else {
                    self.ask_name(app, Naming::Save { close }, String::new());
                }
            }
            Action::Rename(id) => {
                let name = app
                    .workspaces()
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or(tr!("Сессия не найдена", "Session not found"))?
                    .name
                    .clone();
                self.ask_name(app, Naming::Rename(id), name);
            }
            Action::Name(name) => {
                let naming = self
                    .naming
                    .take()
                    .ok_or(tr!("Нет операции ввода имени", "No name is being entered"))?;
                let name = match valid_name(
                    &name,
                    app.workspaces(),
                    match &naming {
                        Naming::Rename(id) => Some(id),
                        _ => None,
                    },
                ) {
                    Ok(name) => name,
                    Err(error) => {
                        self.ask_name(app, naming, name);
                        return Err(error);
                    }
                };
                match naming {
                    Naming::Save { close } => {
                        self.save(app, processes, notes, name, None)?;
                        if close {
                            Self::confirm(
                                app,
                                tr!(
                                    "Закрыть чаты (остановить CLI)",
                                    "Close the chats (stop the CLI)"
                                )
                                .into(),
                                Action::Close,
                            );
                        }
                    }
                    Naming::Rename(id) => {
                        let mut items = app.workspaces().to_vec();
                        items
                            .iter_mut()
                            .find(|s| s.id == id)
                            .ok_or(tr!("Сессия не найдена", "Session not found"))?
                            .name = name;
                        if !app.store_workspaces(items) {
                            return Err(app.status.clone());
                        }
                        self.open(app);
                        app.status = tr!("Сессия переименована", "Session renamed").into();
                    }
                }
            }
            Action::DeleteAsk(id) => Self::confirm(
                app,
                tr!(
                    "Удалить снимок (чаты и заметки остаются)",
                    "Delete the snapshot (chats and notes stay)"
                )
                .into(),
                Action::Delete(id),
            ),
            Action::Delete(id) => {
                let mut items = app.workspaces().to_vec();
                items.retain(|s| s.id != id);
                if !app.store_workspaces(items) {
                    return Err(app.status.clone());
                }
                if self.active.as_ref() == Some(&id) {
                    self.active = None;
                }
                self.open(app);
                app.status = tr!(
                    "Сохранённый набор удалён · истории и заметки остаются",
                    "Saved set deleted · histories and notes stay"
                )
                .into();
            }
            Action::CloseAsk => Self::confirm(
                app,
                tr!(
                    "Закрыть чаты (остановить CLI)",
                    "Close the chats (stop the CLI)"
                )
                .into(),
                Action::Close,
            ),
            Action::RestoreAsk(id) => Self::confirm(
                app,
                tr!(
                    "Закрыть текущие чаты и восстановить сессию",
                    "Close the current chats and restore the session"
                )
                .into(),
                Action::Restore(id),
            ),
            // Without the history a saved chat could be started anew instead of resumed.
            Action::Restore(_) if app.history_loading => {
                return Err(tr!(
                    "История ещё загружается, повторите чуть позже",
                    "The history is still loading, try again shortly"
                )
                .into());
            }
            Action::Close | Action::Restore(_) => {
                let pending = if let Action::Restore(id) = action {
                    let snapshot = app
                        .workspaces()
                        .iter()
                        .find(|s| s.id == id)
                        .ok_or(tr!("Сессия не найдена", "Session not found"))?
                        .clone();
                    snapshot.validate()?;
                    for chat in &snapshot.chats {
                        if !chat.project.is_dir() {
                            return Err(trf!(
                                "Папка недоступна: {}",
                                "The folder is unavailable: {}",
                                chat.project.display()
                            ));
                        }
                    }
                    Pending::Restore(snapshot)
                } else {
                    Pending::Close
                };
                notes.request_exit().map_err(|e| {
                    notes.cancel_exit();
                    e.to_string()
                })?;
                self.pending = Some(pending);
                app.maximized = false;
                app.focused_panel = FocusPanel::Notes;
                app.status = tr!(
                    "Закрытие: подтвердите сохранение в nvim · Alt+↑ отменить",
                    "Closing: confirm saving in nvim · Alt+↑ cancel"
                )
                .into();
            }
        }
        Ok(())
    }
    /// Called only after all note editors have exited through Neovim confirmation.
    pub fn finish(
        &mut self,
        app: &mut App,
        processes: &mut PtyManager,
        notes: &mut NotesManager,
        bounds: Rect,
    ) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        notes.cancel_exit();
        for id in processes.running_ids() {
            processes.select_active(Some(&id));
            if let Err(error) = processes.close_active() {
                app.status = trf!(
                    "Не удалось закрыть чат: {error}",
                    "Could not close the chat: {error}"
                );
                app.focus_projects();
                return true;
            }
        }
        *notes = NotesManager::default();
        app.sync_live_sessions(&processes.open_sessions());
        app.selected_session = None;
        app.focus_projects();
        match pending {
            Pending::Close => {
                self.active = None;
                app.status = tr!(
                    "Рабочая сессия закрыта · истории и заметки сохранены",
                    "Workspace closed · histories and notes are saved"
                )
                .into();
            }
            Pending::Restore(snapshot) => {
                let mut errors = start_chats(&snapshot, app, processes, notes, bounds);
                app.sync_live_sessions(&processes.open_sessions());
                app.select_session_id(processes.active_id(), processes.active_project_path());
                if let Some(warning) = app.apply_workspace(&snapshot) {
                    errors.push(warning);
                }
                self.active = Some(snapshot.id);
                app.status = trf!(
                    "Сессия восстановлена: {}{}",
                    "Session restored: {}{}",
                    snapshot.name,
                    if errors.is_empty() {
                        String::new()
                    } else {
                        format!(" · {}", errors.join("; "))
                    }
                );
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_are_bounded_and_unique() {
        assert!(valid_name("   ", &[], None).is_err());
        assert!(valid_name("a\nb", &[], None).is_err());
        assert!(valid_name(&"a".repeat(81), &[], None).is_err());
        assert_eq!(valid_name(" Work ", &[], None).unwrap(), "Work");
    }
    #[test]
    fn snapshots_roundtrip_and_reject_unknown_chats() {
        let mut snapshot = Snapshot {
            id: uuid::Uuid::new_v4().to_string(),
            name: "Work".into(),
            chats: vec![],
            active_chat: None,
            visible_notes: vec![],
            layout: LayoutConfig::default(),
            maximized: false,
            focus: FocusPanel::Projects,
            model: None,
            codex_model: None,
        };
        snapshot.validate().unwrap();
        let restored: Snapshot =
            serde_json::from_str(&serde_json::to_string(&snapshot).unwrap()).unwrap();
        assert_eq!(restored.name, "Work");
        assert!(valid_name("work", &[restored], None).is_err());
        snapshot.visible_notes.push("../../bad".into());
        assert!(snapshot.validate().is_err());
    }
}

#[test]
fn pending_chat_becomes_resumable() {
    let old = format!("pending-codex-{}", uuid::Uuid::new_v4());
    let new = format!("codex-{}", uuid::Uuid::new_v4());
    let mut snapshot = Snapshot {
        id: uuid::Uuid::new_v4().to_string(),
        name: "demo".into(),
        chats: vec![Chat {
            id: old.clone(),
            project: "/tmp".into(),
            title: "test".into(),
            transcript: None,
        }],
        active_chat: Some(old.clone()),
        visible_notes: vec![],
        layout: LayoutConfig::default(),
        maximized: false,
        focus: FocusPanel::Projects,
        model: None,
        codex_model: None,
    };
    snapshot.validate().unwrap();
    snapshot.bind_codex(&old, &new);
    snapshot.validate().unwrap();
    assert_eq!(snapshot.active_chat.as_ref(), Some(&new));
    assert_eq!(snapshot.chats[0].id, new);
}
