use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub enum Target {
    Task(PathBuf, String),
    Launch(PathBuf, String),
    Artifact(PathBuf, String, String),
    Workspace(crate::saved_workspaces::Action),
    Command(char),
    /// Toggles notifications: desktop when true, sound otherwise.
    Notify(bool),
    /// Switches the interface between Russian and English.
    Language,
    /// Confirmed closing of a working chat.
    Close(String),
    /// Confirmed exit while chats are working.
    Exit,
    HiddenProjects,
    ShowProject(PathBuf),
    Chat(String, PathBuf),
    /// Chat id and the task to bind it to; `None` removes the binding.
    Bind(String, Option<String>),
    /// Project, task, whether it goes to Codex, the state file picked out of two and
    /// the user's message.
    State(PathBuf, String, bool, crate::flow::StateSource, String),
    /// Project, task, whether it goes to Codex and the review step, if it is one; the
    /// message is the popup's query.
    Message(PathBuf, String, bool, Option<crate::flow::Review>),
    /// A confirmed review step with the user's message.
    Review(PathBuf, String, crate::flow::Review, String),
    Note(String, PathBuf),
    Search {
        id: String,
        project: PathBuf,
        text: String,
        note: Option<PathBuf>,
        line: usize,
        /// File with the hit and the start of its record there.
        path: PathBuf,
        offset: u64,
    },
}
#[derive(Clone, Debug)]
pub struct Entry {
    pub label: String,
    pub target: Target,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Flows,
    Message,
    Workspaces,
    WorkspaceName,
    Close,
    Exit,
    Hidden,
    Commands,
    Switcher,
    Search,
    Notes,
}
pub struct Popup {
    pub search: Option<crate::chat_search::State>,
    pub kind: Kind,
    pub query: String,
    pub entries: Vec<Entry>,
    pub selected: usize,
    pub hint: String,
}
impl Popup {
    pub fn new(kind: Kind, entries: Vec<Entry>) -> Self {
        Self {
            search: matches!(kind, Kind::Search | Kind::Switcher)
                .then(crate::chat_search::State::default),
            kind,
            query: String::new(),
            entries,
            selected: 0,
            hint: String::new(),
        }
    }
    pub fn title(&self) -> &'static str {
        match self.kind {
            Kind::Flows => "Z-flow",
            Kind::Message => tr!("Сообщение к задаче", "Message for the task"),
            Kind::Workspaces => tr!("Менеджер сессий", "Session manager"),
            Kind::WorkspaceName => tr!("Название сессии", "Session name"),
            Kind::Close => tr!("Чат ещё работает", "The chat is still working"),
            Kind::Exit => tr!("Чаты ещё работают", "Chats are still working"),
            Kind::Hidden => tr!("Скрытые проекты", "Hidden projects"),
            Kind::Commands => tr!("Команды", "Commands"),
            Kind::Switcher => tr!("Переключить чат", "Switch chat"),
            Kind::Search => tr!("Поиск чатов", "Chat search"),
            Kind::Notes => tr!("База знаний · заметки", "Knowledge base · notes"),
        }
    }
    pub fn filtered(&self) -> Vec<&Entry> {
        let mut items: Vec<_> = self
            .entries
            .iter()
            .filter_map(|entry| {
                crate::commands::fuzzy_score(
                    &entry.label,
                    if self.kind == Kind::Search {
                        ""
                    } else {
                        &self.query
                    },
                )
                .map(|score| (score, entry))
            })
            .collect();
        items.sort_by_key(|(score, _)| *score);
        items.into_iter().map(|(_, entry)| entry).collect()
    }
    /// Adds to the message, keeping its line breaks. Text over the limit is refused whole:
    /// a silently cut review would be worse.
    pub fn append_message(&mut self, text: &str) {
        let text: String = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\t', "    ")
            .chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .collect();
        if self.query.len() + text.len() > crate::flow::MESSAGE_LIMIT {
            self.hint = tr!(
                "Не вставлено: текст больше 100 КиБ, сохраните его в файл",
                "Not pasted: the text is over 100 KiB, save it to a file"
            )
            .into();
        } else {
            self.query.push_str(&text);
            self.hint.clear();
        }
    }
    /// Returns the target on Enter; Esc is handled by the caller.
    pub fn message_key(&mut self, key: &KeyEvent) -> Option<Target> {
        let newline = KeyModifiers::ALT | KeyModifiers::SHIFT | KeyModifiers::CONTROL;
        match key.code {
            KeyCode::Enter if key.modifiers.intersects(newline) => self.append_message("\n"),
            KeyCode::Char('j') if key.modifiers == KeyModifiers::CONTROL => {
                self.append_message("\n")
            }
            KeyCode::Enter => return self.entries.first().map(|entry| entry.target.clone()),
            KeyCode::Backspace => {
                self.query.pop();
                self.hint.clear();
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL) =>
            {
                self.append_message(c.encode_utf8(&mut [0; 4]))
            }
            _ => {}
        }
        None
    }
    pub fn key(&mut self, key: KeyCode) -> Option<Target> {
        if self.search.is_some() {
            return crate::chat_search::key(self, key);
        }
        let count = self.filtered().len();
        match key {
            KeyCode::Down => self.selected = (self.selected + 1).min(count.saturating_sub(1)),
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Enter => {
                if self.kind == Kind::WorkspaceName {
                    return Some(Target::Workspace(crate::saved_workspaces::Action::Name(
                        self.query.clone(),
                    )));
                }
                return self
                    .filtered()
                    .get(self.selected)
                    .map(|entry| entry.target.clone());
            }
            KeyCode::Backspace => {
                self.query.pop();
                self.selected = 0;
            }
            KeyCode::Char(character) if !character.is_control() => {
                self.query.push(character);
                self.selected = 0;
            }
            _ => {}
        }
        None
    }
}

#[test]
fn message_keeps_lines_and_refuses_oversized_text() {
    let target = Target::Message(PathBuf::from("/p"), "demo".into(), true, None);
    let mut popup = Popup::new(
        Kind::Message,
        vec![Entry {
            label: String::new(),
            target,
        }],
    );
    let key = |code, modifiers| KeyEvent::new(code, modifiers);
    popup.append_message("a\r\nb\rc\x1b\td");
    assert_eq!(popup.query, "a\nb\nc    d");
    for (code, modifiers) in [
        (KeyCode::Enter, KeyModifiers::ALT),
        (KeyCode::Enter, KeyModifiers::SHIFT),
        (KeyCode::Char('j'), KeyModifiers::CONTROL),
        (KeyCode::Char('Я'), KeyModifiers::SHIFT),
        (KeyCode::Char('x'), KeyModifiers::ALT),
    ] {
        assert!(popup.message_key(&key(code, modifiers)).is_none());
    }
    assert_eq!(popup.query, "a\nb\nc    d\n\n\nЯ");
    popup.message_key(&key(KeyCode::Backspace, KeyModifiers::NONE));
    popup.append_message(&"x".repeat(crate::flow::MESSAGE_LIMIT));
    assert_eq!(popup.query, "a\nb\nc    d\n\n\n");
    assert!(!popup.hint.is_empty());
    assert!(matches!(
        popup.message_key(&key(KeyCode::Enter, KeyModifiers::NONE)),
        Some(Target::Message(_, slug, true, None)) if slug == "demo"
    ));
}
