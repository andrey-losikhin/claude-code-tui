#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    pub key: char,
    pub russian: char,
    /// Russian and English names.
    label: [&'static str; 2],
}
impl Command {
    pub fn label(&self) -> &'static str {
        self.label[usize::from(crate::i18n::english())]
    }
    pub fn shortcut(&self) -> String {
        if self.key == self.russian {
            format!("Alt+{}", self.key)
        } else if crate::i18n::english() {
            format!("Alt+{}", self.key.to_ascii_uppercase())
        } else {
            format!(
                "Alt+{}/{}",
                self.key.to_ascii_uppercase(),
                self.russian.to_uppercase()
            )
        }
    }
}
pub fn numbered_panel(key: &crossterm::event::KeyEvent) -> Option<crate::app::FocusPanel> {
    use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};
    if key.modifiers != KeyModifiers::ALT
        || !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat)
    {
        return None;
    }
    match key.code {
        KeyCode::Char('1') => Some(crate::app::FocusPanel::Projects),
        KeyCode::Char('2') => Some(crate::app::FocusPanel::Dialogue),
        KeyCode::Char('3') => Some(crate::app::FocusPanel::OpenSessions),
        KeyCode::Char('4') => Some(crate::app::FocusPanel::Notes),
        _ => None,
    }
}
/// The arrow for h/j/k/l in either keyboard layout.
pub fn vim_arrow(code: crossterm::event::KeyCode) -> Option<crossterm::event::KeyCode> {
    use crossterm::event::KeyCode;
    let KeyCode::Char(character) = code else {
        return None;
    };
    match crate::app::App::shortcut_character(character) {
        'h' => Some(KeyCode::Left),
        'j' => Some(KeyCode::Down),
        'k' => Some(KeyCode::Up),
        'l' => Some(KeyCode::Right),
        _ => None,
    }
}
/// Alt+Shift+h/j/k/l is Alt+arrow: plain Alt+letter already runs commands.
pub fn panel_arrow(key: crossterm::event::KeyEvent) -> crossterm::event::KeyEvent {
    use crossterm::event::KeyModifiers;
    match vim_arrow(key.code) {
        Some(code) if key.modifiers == KeyModifiers::ALT | KeyModifiers::SHIFT => {
            crossterm::event::KeyEvent {
                code,
                modifiers: KeyModifiers::ALT,
                ..key
            }
        }
        _ => key,
    }
}
/// Ctrl+j/k is an arrow where plain letters type text.
pub fn text_arrow(key: &crossterm::event::KeyEvent) -> Option<crossterm::event::KeyCode> {
    use crossterm::event::{KeyCode, KeyModifiers};
    vim_arrow(key.code).filter(|code| {
        key.modifiers == KeyModifiers::CONTROL && matches!(code, KeyCode::Up | KeyCode::Down)
    })
}
pub const COMMANDS: &[Command] = &[
    Command {
        key: 'o',
        russian: 'щ',
        label: ["Менеджер рабочих сессий", "Workspace manager"],
    },
    Command {
        key: '1',
        russian: '1',
        label: ["Панель проектов", "Projects panel"],
    },
    Command {
        key: '2',
        russian: '2',
        label: ["Панель диалога", "Dialogue panel"],
    },
    Command {
        key: '3',
        russian: '3',
        label: ["Панель открытых сессий", "Open chats panel"],
    },
    Command {
        key: '4',
        russian: '4',
        label: ["Панель заметки", "Note panel"],
    },
    Command {
        key: 'n',
        russian: 'т',
        label: ["Новый чат", "New chat"],
    },
    Command {
        key: '6',
        russian: '6',
        label: ["Новый чат Codex", "New Codex chat"],
    },
    Command {
        key: 's',
        russian: 'ы',
        label: ["Быстро переключить чат", "Switch chat quickly"],
    },
    Command {
        key: 'j',
        russian: 'о',
        label: ["Предыдущий чат", "Previous chat"],
    },
    Command {
        key: 'w',
        russian: 'ц',
        label: ["Следующий чат, ждущий ответа", "Next chat waiting for you"],
    },
    Command {
        key: 'f',
        russian: 'а',
        label: [
            "Поиск чатов · названия / всё содержимое",
            "Chat search · titles / full content",
        ],
    },
    Command {
        key: 'k',
        russian: 'л',
        label: ["Палитра команд", "Command palette"],
    },
    Command {
        key: 'h',
        russian: 'р',
        label: ["Все сочетания клавиш", "All keyboard shortcuts"],
    },
    Command {
        key: 'z',
        russian: 'я',
        label: ["Свернуть все проекты", "Collapse all projects"],
    },
    Command {
        key: 'm',
        russian: 'ь',
        label: ["Открыть / скрыть заметку", "Open / hide the note"],
    },
    Command {
        key: 'l',
        russian: 'д',
        label: ["Каталог заметок", "Notes catalog"],
    },
    Command {
        key: 'e',
        russian: 'у',
        label: [
            "Сохранить выделение в заметку",
            "Save the selection to the note",
        ],
    },
    Command {
        key: 'u',
        russian: 'г',
        label: [
            "Скрыть / показать список проектов",
            "Hide / show the project list",
        ],
    },
    Command {
        key: 'd',
        russian: 'в',
        label: [
            "Развернуть / восстановить чат",
            "Maximize / restore the chat",
        ],
    },
    Command {
        key: 'i',
        russian: 'ш',
        label: ["Панель агентов", "Agents panel"],
    },
    Command {
        key: 'y',
        russian: 'н',
        label: ["Оранжевый акцент вкл/выкл", "Orange accent on/off"],
    },
    Command {
        key: 'g',
        russian: 'п',
        label: ["Файлы и Git", "Files and Git"],
    },
    Command {
        key: 'p',
        russian: 'з',
        label: [
            "Проект: файлы, Git, тесты и терминал",
            "Project: files, Git, tests and terminal",
        ],
    },
    Command {
        key: 'b',
        russian: 'и',
        label: [
            "Вывод активного чата в Neovim (также Alt+V/М)",
            "Active chat output in Neovim (also Alt+V)",
        ],
    },
    Command {
        key: 'c',
        russian: 'с',
        label: ["Выделение мышью / мышь CLI", "Mouse selection / CLI mouse"],
    },
    Command {
        key: 'x',
        russian: 'ч',
        label: ["Закрыть активный чат", "Close the active chat"],
    },
    Command {
        key: 'q',
        russian: 'й',
        label: ["Выйти", "Quit"],
    },
];

pub fn fuzzy_score(text: &str, query: &str) -> Option<usize> {
    let text = text.to_lowercase();
    let mut remaining = text.as_str();
    let mut score = 0;
    for character in query
        .to_lowercase()
        .chars()
        .filter(|character| !character.is_whitespace())
    {
        let offset = remaining.find(character)?;
        score += remaining[..offset].chars().count();
        remaining = &remaining[offset + character.len_utf8()..];
    }
    Some(score)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbered_panels_only_reserve_exact_alt_press_or_repeat() {
        use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
        for digit in ['1', '2', '3', '4'] {
            let mut key = KeyEvent::new(KeyCode::Char(digit), KeyModifiers::ALT);
            assert!(numbered_panel(&key).is_some());
            key.kind = KeyEventKind::Repeat;
            assert!(numbered_panel(&key).is_some());
            key.kind = KeyEventKind::Release;
            assert!(numbered_panel(&key).is_none());
            for modifier in [
                KeyModifiers::NONE,
                KeyModifiers::CONTROL,
                KeyModifiers::ALT | KeyModifiers::CONTROL,
                KeyModifiers::ALT | KeyModifiers::SHIFT,
            ] {
                assert!(numbered_panel(&KeyEvent::new(KeyCode::Char(digit), modifier)).is_none());
            }
        }
        assert!(numbered_panel(&KeyEvent::new(KeyCode::Char('5'), KeyModifiers::ALT)).is_none());
    }
    #[test]
    fn fuzzy_unicode_and_rank() {
        assert_eq!(fuzzy_score("Новый чат", "нч"), Some(5));
        assert!(fuzzy_score("abc", "ca").is_none());
        assert!(fuzzy_score("abc", "ab") < fuzzy_score("a__bc", "ab"));
    }
    #[test]
    fn vim_keys_are_arrows_in_both_layouts() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        for (keys, arrow) in [
            ("hр", KeyCode::Left),
            ("jо", KeyCode::Down),
            ("kл", KeyCode::Up),
            ("lд", KeyCode::Right),
        ] {
            for c in keys.chars() {
                let key = |modifiers| KeyEvent::new(KeyCode::Char(c), modifiers);
                let moved = panel_arrow(key(KeyModifiers::ALT | KeyModifiers::SHIFT));
                assert_eq!(moved, KeyEvent::new(arrow, KeyModifiers::ALT));
                assert_eq!(panel_arrow(key(KeyModifiers::ALT)), key(KeyModifiers::ALT));
                assert_eq!(text_arrow(&key(KeyModifiers::NONE)), None);
                let vertical = matches!(arrow, KeyCode::Up | KeyCode::Down);
                assert_eq!(
                    text_arrow(&key(KeyModifiers::CONTROL)),
                    vertical.then_some(arrow)
                );
            }
        }
    }
    #[test]
    fn keys_unique() {
        let keys: std::collections::HashSet<_> =
            COMMANDS.iter().map(|command| command.key).collect();
        assert_eq!(keys.len(), COMMANDS.len());
        for command in COMMANDS {
            assert_eq!(
                crate::app::App::shortcut_character(command.russian),
                command.key
            );
        }
    }
}
