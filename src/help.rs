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
    rows: &'static [(&'static str, &'static str)],
}

const SECTIONS: &[Section] = &[
    Section {
        title: "Панели",
        commands: "1234udzig",
        rows: &[
            ("Alt+←/→/↑/↓", "Перейти на соседнюю панель"),
            ("Alt+Shift+H/J/K/L", "То же без стрелок"),
            (
                "H/J/K/L (Р/О/Л/Д)",
                "Стрелки ←/↓/↑/→ в списках, выборе папки и просмотре",
            ),
            (
                "Ctrl+J / Ctrl+K",
                "Вниз / вверх в окнах с вводом текста и в справке",
            ),
            (
                "Мышь",
                "Клик выбирает, колесо листает, граница меняет размер",
            ),
        ],
    },
    Section {
        title: "Чаты",
        commands: "n6sjwfx",
        rows: &[("Alt+PgUp / PgDn", "Предыдущий / следующий открытый чат")],
    },
    Section {
        title: "Заметки и вывод",
        commands: "mlebc",
        rows: &[
            (":w / :wq", "В заметке: сохранить / сохранить и закрыть"),
            ("Двойной клик", "Скопировать слово, тройной - абзац"),
            ("Клик по ⧉", "Скопировать цитату или блок кода"),
            ("Ctrl+клик", "Открыть файл проекта из текста чата"),
        ],
    },
    Section {
        title: "Приложение",
        commands: "khopyq",
        rows: &[(
            "Alt+K, «увед»",
            "Уведомления и звук: включить или выключить",
        )],
    },
    Section {
        title: "Меню задач: Alt+Space или Alt+5, затем",
        commands: "",
        rows: &[
            ("D / В", "Продолжить задачу в Claude"),
            ("X / Ч", "Продолжить задачу в Codex"),
            ("Shift+D / X / R", "То же и дописать своё сообщение"),
            ("S / Ы", "Все задачи"),
            ("N / Т", "Новый чат с выбором агента"),
            ("T / Е", "Открытые чаты с просмотром"),
            ("R / К", "Ревью в Codex, затем разбор в Claude"),
            ("B / И", "Привязать чат к задаче"),
            ("A / Ф", "Автоперенос активного чата вкл/выкл"),
            ("F / А", "В поиске: группа задачи / все чаты"),
            ("C / С", "В поиске: копировать команду продолжения"),
        ],
    },
    Section {
        title: "В списке проектов",
        commands: "",
        rows: &[
            ("↑/↓", "Выбрать"),
            ("←/→", "Свернуть / развернуть проект"),
            ("Enter", "Открыть чат, раскрыть папку или задачу"),
            ("O / Щ", "Возобновить выбранный чат"),
            ("N / Т", "Новый чат"),
            ("F / А или /", "Поиск в списке, Esc сбрасывает"),
            ("R / К", "Переименовать чат"),
            ("P / З", "Закрепить чат"),
            ("M / Ь", "Модель для новых запусков"),
            ("X / Ч", "Скрыть проект из списка"),
            ("U / Г", "Вернуть только что скрытый проект"),
            ("Space", "Меню задач"),
            ("Tab", "Перейти в диалог"),
            ("?", "Эта справка"),
        ],
    },
    Section {
        title: "В открытых чатах",
        commands: "",
        rows: &[
            ("↑/↓ или J/K", "Переключить чат"),
            ("Alt+W / Ц", "К следующему чату, который ждёт вас"),
            ("Enter", "Перейти в диалог"),
            ("R / К", "Переименовать чат"),
        ],
    },
    Section {
        title: "Просмотр открытых чатов: Alt+Space, T",
        commands: "",
        rows: &[
            ("J / K, ↑/↓", "Следующий / предыдущий"),
            ("gg / G", "Первый / последний"),
            ("U / D", "На 10 вверх / вниз"),
            ("L или Enter", "Открыть чат"),
            ("X или Delete", "Закрыть чат"),
            ("Space", "Просмотр на всю ширину"),
            ("H, Q или Esc", "Назад"),
        ],
    },
    Section {
        title: "Окно нового чата",
        commands: "",
        rows: &[
            ("Enter", "Начать чат в выбранном проекте"),
            ("Alt+W/Ц", "Начать чат в новом git worktree"),
            ("Tab или →", "Выбрать папку в браузере"),
            ("Enter или →", "В браузере: открыть папку"),
            ("← или Backspace", "В браузере: на уровень выше"),
            ("Space", "В браузере: начать чат здесь"),
        ],
    },
    Section {
        title: "Окно поиска чатов",
        commands: "",
        rows: &[
            ("Tab", "Запрос, галка, результаты, заметка"),
            ("Space", "На галке: искать по всему содержимому"),
            ("PgUp / PgDn", "Листать результаты"),
            ("Ctrl+H/J/K/L", "Стрелки; ←/→ в результатах и просмотре"),
            ("Enter", "Открыть чат"),
            ("→", "В результатах: показать совпадения в тексте"),
            ("← / →", "В просмотре: другое совпадение"),
            ("N / Т", "В результатах: показать заметку"),
        ],
    },
    Section {
        title: "Редактор проекта: Alt+P, затем Space и цифра",
        commands: "",
        rows: &[
            ("1", "Дерево файлов"),
            ("2 / 3 / 7", "Git: статус / изменения / в индексе"),
            ("4", "Запустить тесты или команду"),
            ("5", "Терминал"),
            ("6 / 8", "Список worktree / создать новый"),
            ("gt / gT", "Следующая / предыдущая вкладка"),
            ("Ctrl+\\ Ctrl+N", "Выйти из ввода в терминале"),
        ],
    },
];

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
        Some((command.shortcut(), command.label))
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
            "Справка по клавишам · наберите слово для поиска · ↑/↓ листать · Esc закрыть".to_owned()
        } else {
            format!("Справка по клавишам · поиск: {query} · Esc сбросить")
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
    let blocks: Vec<_> = SECTIONS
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
        columns[0].push(Line::from("Ничего не найдено"));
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
            "Alt+H все клавиши · Enter открыть · N новый чат · F поиск · R имя · P закрепить · Space меню · Alt+Q выход"
        }
        FocusPanel::OpenSessions => {
            "Alt+H все клавиши · ↑/↓ или J/K чат · Alt+W ждущий чат · Enter в диалог · R имя · Alt+X закрыть"
        }
        FocusPanel::Dialogue => {
            "Alt+H все клавиши · Alt+Space меню · Alt+N новый чат · Alt+PgUp/PgDn чаты · Alt+M заметка · Alt+X закрыть"
        }
        FocusPanel::Notes => "Alt+H все клавиши · :w сохранить · Alt+M скрыть · Alt+↑ в чат",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    #[test]
    fn every_command_is_listed_once() {
        let mut listed: Vec<char> = SECTIONS.iter().flat_map(|s| s.commands.chars()).collect();
        let mut keys: Vec<char> = COMMANDS.iter().map(|command| command.key).collect();
        listed.sort_unstable();
        keys.sort_unstable();
        assert_eq!(listed, keys);
    }

    #[test]
    fn search_keeps_matching_rows_and_whole_sections() {
        let theme = Theme::from_environment();
        let count = |query: &str| -> Vec<usize> {
            SECTIONS
                .iter()
                .map(|section| section_lines(section, 200, query, theme).len())
                .filter(|lines| *lines > 0)
                .collect()
        };
        // A title, one row and a blank line.
        assert_eq!(count("WORKTREE"), [3, 3]);
        assert_eq!(count("окно поиска"), [10]);
        assert!(count("нет такого").is_empty());
        assert_eq!(count("").len(), SECTIONS.len());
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
