use crate::app::{App, FocusPanel};
use crate::commands::COMMANDS;
use crate::theme::Theme;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};

const KEY_WIDTH: usize = 20;
const TWO_COLUMNS_FROM: u16 = 104;

struct Section {
    title: &'static str,
    /// Keys from the command registry, shown before the fixed rows.
    commands: &'static str,
    rows: Vec<(&'static str, &'static str)>,
}

fn sections() -> Vec<Section> {
    vec![
        Section {
            title: tr!("Панели", "Panels"),
            commands: "1234udzig",
            rows: vec![
                (
                    "Alt+←/→/↑/↓",
                    tr!("Перейти на соседнюю панель", "Go to the neighbouring panel"),
                ),
                (
                    "Alt+Shift+H/J/K/L",
                    tr!("То же без стрелок", "The same without arrows"),
                ),
                (
                    tr!("H/J/K/L (Р/О/Л/Д)", "H/J/K/L"),
                    tr!(
                        "Стрелки ←/↓/↑/→ в списках, выборе папки и просмотре",
                        "Arrows ←/↓/↑/→ in lists, the folder picker and previews"
                    ),
                ),
                (
                    "Ctrl+J / Ctrl+K",
                    tr!(
                        "Вниз / вверх в окнах с вводом текста и в справке",
                        "Down / up in windows with text input and in help"
                    ),
                ),
                (
                    tr!("Мышь", "Mouse"),
                    tr!(
                        "Клик выбирает, колесо листает, граница меняет размер",
                        "Click selects, wheel scrolls, dragging a border resizes"
                    ),
                ),
            ],
        },
        Section {
            title: tr!("Чаты", "Chats"),
            commands: "n6sjwfx",
            rows: vec![(
                "Alt+PgUp / PgDn",
                tr!(
                    "Предыдущий / следующий открытый чат",
                    "Previous / next open chat"
                ),
            )],
        },
        Section {
            title: tr!("Заметки и вывод", "Notes and output"),
            commands: "mlebc",
            rows: vec![
                (
                    ":w / :wq",
                    tr!(
                        "В заметке: сохранить / сохранить и закрыть",
                        "In a note: save / save and close"
                    ),
                ),
                (
                    tr!("Двойной клик", "Double click"),
                    tr!(
                        "Скопировать слово, тройной - абзац",
                        "Copy a word; triple click copies a paragraph"
                    ),
                ),
                (
                    tr!("Клик по ⧉", "Click on ⧉"),
                    tr!(
                        "Скопировать цитату или блок кода",
                        "Copy a quote or a code block"
                    ),
                ),
                (
                    tr!("Ctrl+клик", "Ctrl+click"),
                    tr!(
                        "Открыть файл проекта из текста чата",
                        "Open a project file mentioned in the chat"
                    ),
                ),
            ],
        },
        Section {
            title: tr!("Приложение", "Application"),
            commands: "khopyq",
            rows: vec![(
                tr!("Alt+K, «увед»", "Alt+K, \"notif\""),
                tr!(
                    "Уведомления и звук: включить или выключить",
                    "Notifications and sound: turn on or off"
                ),
            )],
        },
        Section {
            title: tr!(
                "Меню задач: Alt+Space или Alt+5, затем",
                "Task menu: Alt+Space or Alt+5, then"
            ),
            commands: "",
            rows: vec![
                (
                    tr!("D / В", "D"),
                    tr!("Продолжить задачу в Claude", "Continue the task in Claude"),
                ),
                (
                    tr!("X / Ч", "X"),
                    tr!("Продолжить задачу в Codex", "Continue the task in Codex"),
                ),
                (
                    "Shift+D / X / R",
                    tr!(
                        "То же и дописать своё сообщение",
                        "The same with your own message added"
                    ),
                ),
                (tr!("S / Ы", "S"), tr!("Все задачи", "All tasks")),
                (
                    tr!("N / Т", "N"),
                    tr!(
                        "Новый чат с выбором агента",
                        "New chat with a choice of agent"
                    ),
                ),
                (
                    tr!("T / Е", "T"),
                    tr!("Открытые чаты с просмотром", "Open chats with a preview"),
                ),
                (
                    tr!("R / К", "R"),
                    tr!(
                        "Ревью в Codex, затем разбор в Claude",
                        "Review in Codex, then triage in Claude"
                    ),
                ),
                (
                    tr!("B / И", "B"),
                    tr!("Привязать чат к задаче", "Link the chat to a task"),
                ),
                (
                    tr!("A / Ф", "A"),
                    tr!(
                        "Автоперенос активного чата вкл/выкл",
                        "Auto handoff of the active chat on/off"
                    ),
                ),
                (
                    tr!("F / А", "F"),
                    tr!(
                        "В поиске: группа задачи / все чаты",
                        "In search: task group / all chats"
                    ),
                ),
                (
                    tr!("C / С", "C"),
                    tr!(
                        "В поиске: копировать команду продолжения",
                        "In search: copy the continue command"
                    ),
                ),
            ],
        },
        Section {
            title: tr!("В списке проектов", "In the project list"),
            commands: "",
            rows: vec![
                ("↑/↓", tr!("Выбрать", "Select")),
                (
                    "←/→",
                    tr!(
                        "Свернуть / развернуть проект",
                        "Collapse / expand a project"
                    ),
                ),
                (
                    "Enter",
                    tr!(
                        "Открыть чат, раскрыть папку или задачу",
                        "Open a chat, expand a folder or a task"
                    ),
                ),
                (
                    tr!("O / Щ", "O"),
                    tr!("Возобновить выбранный чат", "Resume the selected chat"),
                ),
                (tr!("N / Т", "N"), tr!("Новый чат", "New chat")),
                (
                    tr!("F / А или /", "F or /"),
                    tr!(
                        "Поиск в списке, Esc сбрасывает",
                        "Search the list, Esc clears it"
                    ),
                ),
                (
                    tr!("R / К", "R"),
                    tr!("Переименовать чат", "Rename the chat"),
                ),
                (tr!("P / З", "P"), tr!("Закрепить чат", "Pin the chat")),
                (
                    tr!("M / Ь", "M"),
                    tr!("Модель для новых запусков", "Model for new launches"),
                ),
                (
                    tr!("X / Ч", "X"),
                    tr!("Скрыть проект из списка", "Hide the project from the list"),
                ),
                (
                    tr!("U / Г", "U"),
                    tr!(
                        "Вернуть только что скрытый проект",
                        "Restore the project just hidden"
                    ),
                ),
                ("Space", tr!("Меню задач", "Task menu")),
                ("Tab", tr!("Перейти в диалог", "Go to the dialogue")),
                ("?", tr!("Эта справка", "This help")),
            ],
        },
        Section {
            title: tr!("В открытых чатах", "In open chats"),
            commands: "",
            rows: vec![
                (
                    tr!("↑/↓ или J/K", "↑/↓ or J/K"),
                    tr!("Переключить чат", "Switch chat"),
                ),
                (
                    tr!("Alt+W / Ц", "Alt+W"),
                    tr!(
                        "К следующему чату, который ждёт вас",
                        "To the next chat waiting for you"
                    ),
                ),
                ("Enter", tr!("Перейти в диалог", "Go to the dialogue")),
                (
                    tr!("R / К", "R"),
                    tr!("Переименовать чат", "Rename the chat"),
                ),
            ],
        },
        Section {
            title: tr!(
                "Просмотр открытых чатов: Alt+Space, T",
                "Open chats preview: Alt+Space, T"
            ),
            commands: "",
            rows: vec![
                (
                    "J / K, ↑/↓",
                    tr!("Следующий / предыдущий", "Next / previous"),
                ),
                ("gg / G", tr!("Первый / последний", "First / last")),
                ("U / D", tr!("На 10 вверх / вниз", "10 up / down")),
                (
                    tr!("L или Enter", "L or Enter"),
                    tr!("Открыть чат", "Open the chat"),
                ),
                (
                    tr!("X или Delete", "X or Delete"),
                    tr!("Закрыть чат", "Close the chat"),
                ),
                ("Space", tr!("Просмотр на всю ширину", "Full-width preview")),
                (tr!("H, Q или Esc", "H, Q or Esc"), tr!("Назад", "Back")),
            ],
        },
        Section {
            title: tr!("Окно нового чата", "New chat window"),
            commands: "",
            rows: vec![
                (
                    "Enter",
                    tr!(
                        "Начать чат в выбранном проекте",
                        "Start a chat in the selected project"
                    ),
                ),
                (
                    tr!("Alt+W/Ц", "Alt+W"),
                    tr!(
                        "Начать чат в новом git worktree",
                        "Start a chat in a new git worktree"
                    ),
                ),
                (
                    tr!("Tab или →", "Tab or →"),
                    tr!("Выбрать папку в браузере", "Choose a folder in the browser"),
                ),
                (
                    tr!("Enter или →", "Enter or →"),
                    tr!(
                        "В браузере: открыть папку",
                        "In the browser: open the folder"
                    ),
                ),
                (
                    tr!("← или Backspace", "← or Backspace"),
                    tr!(
                        "В браузере: на уровень выше",
                        "In the browser: one level up"
                    ),
                ),
                (
                    "Space",
                    tr!(
                        "В браузере: начать чат здесь",
                        "In the browser: start a chat here"
                    ),
                ),
            ],
        },
        Section {
            title: tr!("Окно поиска чатов", "Chat search window"),
            commands: "",
            rows: vec![
                (
                    "Tab",
                    tr!(
                        "Запрос, галка, результаты, заметка",
                        "Query, checkbox, results, note"
                    ),
                ),
                (
                    "Space",
                    tr!(
                        "На галке: искать по всему содержимому",
                        "On the checkbox: search the full content"
                    ),
                ),
                (
                    "PgUp / PgDn",
                    tr!("Листать результаты", "Page through the results"),
                ),
                (
                    "Ctrl+H/J/K/L",
                    tr!(
                        "Стрелки; ←/→ в результатах и просмотре",
                        "Arrows; ←/→ in the results and preview"
                    ),
                ),
                ("Enter", tr!("Открыть чат", "Open the chat")),
                (
                    "→",
                    tr!(
                        "В результатах: показать совпадения в тексте",
                        "In the results: show matches in the text"
                    ),
                ),
                (
                    "← / →",
                    tr!(
                        "В просмотре: другое совпадение",
                        "In the preview: another match"
                    ),
                ),
                (
                    tr!("N / Т", "N"),
                    tr!(
                        "В результатах: показать заметку",
                        "In the results: show the note"
                    ),
                ),
            ],
        },
        Section {
            title: tr!(
                "Редактор проекта: Alt+P, затем Space и цифра",
                "Project editor: Alt+P, then Space and a digit"
            ),
            commands: "",
            rows: vec![
                ("1", tr!("Дерево файлов", "File tree")),
                (
                    "2 / 3 / 7",
                    tr!(
                        "Git: статус / изменения / в индексе",
                        "Git: status / changes / staged"
                    ),
                ),
                (
                    "4",
                    tr!("Запустить тесты или команду", "Run tests or a command"),
                ),
                ("5", tr!("Терминал", "Terminal")),
                (
                    "6 / 8",
                    tr!(
                        "Список worktree / создать новый",
                        "List worktrees / create one"
                    ),
                ),
                (
                    "gt / gT",
                    tr!("Следующая / предыдущая вкладка", "Next / previous tab"),
                ),
                (
                    "Ctrl+\\ Ctrl+N",
                    tr!("Выйти из ввода в терминале", "Leave terminal input mode"),
                ),
            ],
        },
    ]
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let last = lines.last_mut().expect("starts with one line");
        if last.is_empty() {
            last.push_str(word);
        } else if Span::raw(last.as_str()).width() + 1 + Span::raw(word).width() <= width {
            last.push(' ');
            last.push_str(word);
        } else {
            lines.push(word.to_owned());
        }
    }
    lines
}

/// Lines of a section; with a query, only the rows (or the whole section) it matches.
fn section_lines(section: &Section, width: usize, query: &str, theme: Theme) -> Vec<Line<'static>> {
    let query = query.trim().to_lowercase();
    let whole = section.title.to_lowercase().contains(&query);
    let mut lines = vec![Line::from(Span::styled(
        section.title,
        theme.focused_border(true),
    ))];
    let commands = section.commands.chars().filter_map(|key| {
        let command = COMMANDS.iter().find(|command| command.key == key)?;
        Some((command.shortcut(), command.label()))
    });
    let rows = section
        .rows
        .iter()
        .map(|(key, label)| ((*key).to_owned(), *label));
    for (key, label) in commands.chain(rows) {
        if !whole && !key.to_lowercase().contains(&query) && !label.to_lowercase().contains(&query)
        {
            continue;
        }
        let mut key = key;
        for part in wrap(label, width.saturating_sub(KEY_WIDTH + 4)) {
            lines.push(Line::from(vec![
                Span::styled(format!("  {key:<KEY_WIDTH$}"), theme.project_icon()),
                Span::raw(part),
            ]));
            key.clear();
        }
    }
    if lines.len() == 1 {
        return Vec::new();
    }
    lines.push(Line::default());
    lines
}

/// Draws the list and returns how far it can scroll.
pub fn render(frame: &mut Frame, popup: Rect, scroll: u16, query: &str, theme: Theme) -> u16 {
    let block = Block::bordered()
        .border_style(theme.focused_border(true))
        .title(if query.is_empty() {
            tr!(
                "Справка по клавишам · наберите слово для поиска · ↑/↓ листать · Esc закрыть",
                "Keyboard help · type a word to search · ↑/↓ scroll · Esc close"
            )
            .to_owned()
        } else {
            trf!(
                "Справка по клавишам · поиск: {query} · Esc сбросить",
                "Keyboard help · search: {query} · Esc clear"
            )
        });
    let inner = block.inner(popup);
    frame.render_widget(Clear, popup);
    frame.render_widget(block, popup);
    let count = if query.is_empty() && inner.width >= TWO_COLUMNS_FROM {
        2
    } else {
        1
    };
    let areas = Layout::horizontal(vec![Constraint::Ratio(1, count); count as usize]).split(inner);
    let blocks: Vec<_> = sections()
        .iter()
        .map(|section| section_lines(section, usize::from(areas[0].width), query, theme))
        .collect();
    let half = blocks
        .iter()
        .map(Vec::len)
        .sum::<usize>()
        .div_ceil(count as usize);
    let mut columns = vec![Vec::new(); count as usize];
    let mut column = 0;
    for lines in blocks {
        if columns[column].len() >= half && column + 1 < columns.len() {
            column += 1;
        }
        columns[column].extend(lines);
    }
    if columns.iter().all(Vec::is_empty) {
        columns[0].push(Line::from(tr!("Ничего не найдено", "Nothing found")));
    }
    let longest = columns.iter().map(Vec::len).max().unwrap_or(0);
    let limit = longest
        .saturating_sub(usize::from(inner.height))
        .min(usize::from(u16::MAX)) as u16;
    for (lines, area) in columns.into_iter().zip(areas.iter()) {
        frame.render_widget(Paragraph::new(lines).scroll((scroll.min(limit), 0)), *area);
    }
    limit
}

pub fn footer(app: &App) -> &'static str {
    match app.focused_panel {
        FocusPanel::Projects => {
            tr!(
                "Alt+H все клавиши · Enter открыть · N новый чат · F поиск · R имя · P закрепить · Space меню · Alt+Q выход",
                "Alt+H all keys · Enter open · N new chat · F search · R rename · P pin · Space menu · Alt+Q quit"
            )
        }
        FocusPanel::OpenSessions => {
            tr!(
                "Alt+H все клавиши · ↑/↓ или J/K чат · Alt+W ждущий чат · Enter в диалог · R имя · Alt+X закрыть",
                "Alt+H all keys · ↑/↓ or J/K chat · Alt+W waiting chat · Enter dialogue · R rename · Alt+X close"
            )
        }
        FocusPanel::Dialogue => {
            tr!(
                "Alt+H все клавиши · Alt+Space меню · Alt+N новый чат · Alt+PgUp/PgDn чаты · Alt+M заметка · Alt+X закрыть",
                "Alt+H all keys · Alt+Space menu · Alt+N new chat · Alt+PgUp/PgDn chats · Alt+M note · Alt+X close"
            )
        }
        FocusPanel::Notes => tr!(
            "Alt+H все клавиши · :w сохранить · Alt+M скрыть · Alt+↑ в чат",
            "Alt+H all keys · :w save · Alt+M hide · Alt+↑ chat"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    #[test]
    fn every_command_is_listed_once() {
        let mut listed: Vec<char> = sections().iter().flat_map(|s| s.commands.chars()).collect();
        let mut keys: Vec<char> = COMMANDS.iter().map(|command| command.key).collect();
        listed.sort_unstable();
        keys.sort_unstable();
        assert_eq!(listed, keys);
    }

    #[test]
    fn search_keeps_matching_rows_and_whole_sections() {
        let theme = Theme::from_environment();
        let count = |query: &str| -> Vec<usize> {
            sections()
                .iter()
                .map(|section| section_lines(section, 200, query, theme).len())
                .filter(|lines| *lines > 0)
                .collect()
        };
        // A title, one row and a blank line.
        assert_eq!(count("WORKTREE"), [3, 3]);
        assert_eq!(count("окно поиска"), [10]);
        assert!(count("нет такого").is_empty());
        assert_eq!(count("").len(), sections().len());
    }

    #[test]
    fn last_row_is_reachable_at_any_width() {
        for (width, height) in [(150, 40), (90, 24), (40, 12)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            let theme = Theme::from_environment();
            let mut limit = 0;
            terminal
                .draw(|frame| limit = render(frame, frame.area(), 0, "", theme))
                .unwrap();
            terminal
                .draw(|frame| {
                    render(frame, frame.area(), limit, "", theme);
                })
                .unwrap();
            let text: String = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect();
            assert!(text.contains("Ctrl+\\ Ctrl+N"), "{width}x{height}");
        }
    }
}
