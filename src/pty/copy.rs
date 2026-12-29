use super::*;
use std::time::{Duration, Instant};

pub(super) struct Click {
    id: String,
    point: (u16, u16),
    at: Instant,
    count: u8,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Quote,
    Fenced,
    Numbered,
}

#[derive(Clone, Copy, PartialEq)]
pub struct CopyBlock {
    pub row: u16,
    first: u16,
    last: u16,
    kind: Kind,
}

fn quote(line: &str) -> bool {
    let line = line.trim_start();
    let Some(rest) = line
        .strip_prefix(['●', '⏺', '•'])
        .map_or(line, str::trim_start)
        .strip_prefix(['│', '┃', '▎', '▏', '▌', '▍'])
    else {
        return false;
    };
    (rest.is_empty() || rest.starts_with(' ')) && !rest.contains(['│', '┃', '┆', '┊'])
}

/// How one screen row was laid out, to tell a soft wrap from a real line break.
pub(super) struct Row {
    pub quote: Option<(u16, u16)>,
    text: String,
    indent: u16,
    end: u16,
    /// Columns where the paragraph starts and where its continuation rows start.
    first: u16,
    hang: u16,
    item: bool,
}

impl Row {
    pub fn continue_paragraph(&mut self, previous: &Row) {
        (self.first, self.hang, self.item) = (previous.first, previous.hang, previous.item);
    }

    /// Claude breaks a row only when the next word does not fit in the terminal.
    pub fn continues(&self, previous: &Row, cols: u16) -> bool {
        let quoted = match (previous.quote, self.quote) {
            (Some((_, before)), Some((_, now))) if now <= before => true,
            (None, None) => false,
            _ => return false,
        };
        let Some(word) = self.text.split_whitespace().next() else {
            return false;
        };
        let (last, cols) = (usize::from(previous.end), usize::from(cols));
        // Allow a right margin of two columns; nested quotes wrap earlier by the inner bars.
        let margin = 3 + previous
            .quote
            .map_or(0, |(_, depth)| usize::from(depth - 1) * 2);
        if previous.text.is_empty()
            || last + word.chars().count() + margin < cols
            || cols.saturating_sub(last) > (cols / 3).max(20)
        {
            return false;
        }
        // A quoted list has no hanging indent; a nested quote loses its inner bar.
        let nested = previous.quote.map(|(_, depth)| depth) != self.quote.map(|(_, depth)| depth);
        let left = if quoted {
            previous.first
        } else {
            previous.hang
        };
        if !nested && !(left..=previous.hang + 2).contains(&self.indent) {
            return false;
        }
        // A dash can also continue a sentence, but not inside a list or at another indent.
        if self.item && (previous.item || self.indent != previous.hang) {
            return false;
        }
        let border = |c: char| ('\u{2500}'..='\u{259f}').contains(&c);
        if previous.text.contains(border) || self.text.contains(border) {
            return false;
        }
        quoted
            || previous.text.split_whitespace().nth(2).is_some()
                && !previous.text.contains("  ")
                && !self.text.contains("  ")
                && !previous.text.contains(" = ")
                && !previous
                    .text
                    .ends_with(['{', '}', '(', '[', ';', '\\', '|'])
                && !self
                    .text
                    .starts_with(['{', '}', '●', '⏺', '•', '❯', '›', '⎿'])
    }
}

/// Width of a list, message or prompt marker with its trailing space.
fn marker(text: &str) -> Option<u16> {
    let (mark, _) = text.split_once(' ')?;
    let number = mark
        .strip_suffix(['.', ')'])
        .is_some_and(|n| !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()));
    (number || matches!(mark, "-" | "*" | "•" | "●" | "⏺" | "❯" | "›"))
        .then(|| mark.chars().count() as u16 + 1)
}

fn numbered(line: &str) -> Option<(u32, &str)> {
    let (number, body) = line.trim_start().split_once(" │")?;
    if body.contains('│') {
        return None;
    }
    Some((number.parse().ok()?, body.strip_prefix(' ').unwrap_or(body)))
}

fn blocks(lines: &[String]) -> Vec<CopyBlock> {
    let mut result = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let start = i;
        let line = lines[i].trim();
        i += 1;
        if let Some(marker) = ["```", "~~~"].into_iter().find(|m| line.starts_with(m)) {
            // The first visible fence can be the end of an offscreen block.
            let Some(len) = lines[i..]
                .iter()
                .position(|s| s.trim_start().starts_with(marker))
            else {
                continue;
            };
            if lines[i + len].trim() != marker {
                continue;
            }
            if len > 0 {
                result.push(CopyBlock {
                    row: start as u16,
                    first: i as u16,
                    last: (i + len - 1) as u16,
                    kind: Kind::Fenced,
                });
            }
            i += len + 1;
        } else if let Some((mut n, _)) = numbered(line) {
            while i < lines.len()
                && numbered(&lines[i]).is_some_and(|(next, _)| Some(next) == n.checked_add(1))
            {
                i += 1;
                n += 1;
            }
            if i - start >= 2 {
                result.push(CopyBlock {
                    row: start as u16,
                    first: start as u16,
                    last: (i - 1) as u16,
                    kind: Kind::Numbered,
                });
            }
        } else if quote(line) {
            while i < lines.len() && quote(&lines[i]) {
                i += 1;
            }
            result.push(CopyBlock {
                row: start as u16,
                first: start as u16,
                last: (i - 1) as u16,
                kind: Kind::Quote,
            });
        }
    }
    result
}

impl DragSelection {
    pub(super) fn layout(&self, row: u16) -> Row {
        let quote = self.quote_prefix(row);
        let cols = self.screen.size.1;
        let filled = |col: &u16| {
            self.screen.cell(row, *col).is_some_and(|cell| {
                cell.is_wide_continuation() || !cell.contents().trim().is_empty()
            })
        };
        let start = quote.map_or(0, |(end, _)| end);
        let indent = (start..cols).find(filled).unwrap_or(start);
        let end = (indent..cols)
            .rev()
            .find(filled)
            .map_or(indent, |col| col + 1);
        let text = self.columns_text(row, indent..end);
        let marker = marker(&text);
        Row {
            quote,
            indent,
            end,
            first: indent,
            hang: indent + marker.unwrap_or(0),
            // Message and prompt markers do not start a list.
            item: marker.is_some() && !text.starts_with(['●', '⏺', '❯', '›']),
            text,
        }
    }

    fn row_text(&self, row: u16) -> String {
        self.columns_text(row, 0..self.screen.size.1)
    }

    fn columns_text(&self, row: u16, columns: std::ops::Range<u16>) -> String {
        columns
            .filter_map(|col| self.screen.cell(row, col))
            .filter(|cell| !cell.is_wide_continuation())
            .map(|cell| {
                if cell.has_contents() {
                    cell.contents()
                } else {
                    " "
                }
            })
            .collect()
    }

    fn expand(&mut self, count: u8) -> bool {
        let (row, col) = self.start;
        let (rows, cols) = self.screen.size;
        if count == 2 {
            let word = |(row, x)| {
                self.screen.cell(row, x).is_some_and(|c| {
                    c.is_wide_continuation()
                        || c.contents()
                            .starts_with(|ch: char| ch.is_alphanumeric() || ch == '_')
                })
            };
            if !word((row, col)) {
                return false;
            }
            loop {
                let (r, c) = self.start;
                let prev = if c > 0 {
                    (r, c - 1)
                } else if r > 0 && self.screen.wrapped[usize::from(r - 1)] {
                    (r - 1, cols - 1)
                } else {
                    break;
                };
                if !word(prev) {
                    break;
                }
                self.start = prev;
            }
            loop {
                let (r, c) = self.end;
                let next = if c + 1 < cols {
                    (r, c + 1)
                } else if r + 1 < rows && self.screen.wrapped[usize::from(r)] {
                    (r + 1, 0)
                } else {
                    break;
                };
                if !word(next) {
                    break;
                }
                self.end = next;
            }
        } else {
            let line = self.row_text(row);
            let quoted = quote(&line);
            let same = |r| {
                let s = self.row_text(r);
                quote(&s) == quoted
                    && !s
                        .trim_matches([' ', '│', '┃', '▎', '▏', '▌', '▍'])
                        .is_empty()
                    && !["```", "~~~"].iter().any(|m| s.trim_start().starts_with(m))
            };
            if !same(row) {
                return false;
            }
            let (mut first, mut last) = (row, row);
            while first > 0 && same(first - 1) {
                first -= 1;
            }
            while last + 1 < rows && same(last + 1) {
                last += 1;
            }
            self.start = (first, 0);
            self.end = (last, cols - 1);
        }
        true
    }
}

impl PtyManager {
    pub fn copy_blocks(lines: &[Line<'_>]) -> Vec<CopyBlock> {
        blocks(
            &lines
                .iter()
                .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
                .collect::<Vec<_>>(),
        )
    }

    pub fn copy_block(&mut self, area: Rect, block: CopyBlock) -> Option<String> {
        let id = self.active.as_ref()?;
        let screen = selection_viewport(&self.sessions.get(id)?.parser);
        let selection = DragSelection {
            id: id.clone(),
            area: area.inner(ratatui::layout::Margin::new(1, 1)),
            start: (block.first, 0),
            end: (block.last, screen.size.1 - 1),
            screen,
            dragged: true,
        };
        let lines: Vec<_> = (0..selection.screen.size.0)
            .map(|row| selection.row_text(row))
            .collect();
        if !blocks(&lines).contains(&block) {
            return None;
        }
        self.clear_selection();
        let text = match block.kind {
            Kind::Quote => selection.text(),
            Kind::Fenced => selection.text_mode(CopyMode::Code),
            Kind::Numbered => lines[usize::from(block.first)..=usize::from(block.last)]
                .iter()
                .map(|line| numbered(line).unwrap().1.trim_end())
                .collect::<Vec<_>>()
                .join("\n"),
        };
        self.highlight(selection);
        Some(text)
    }

    pub fn expire_copy(&mut self) -> bool {
        if self
            .flash
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() >= Duration::from_millis(500))
        {
            self.flash = None;
            return true;
        }
        false
    }

    pub(super) fn highlight(&mut self, mut selection: DragSelection) {
        selection.dragged = true;
        self.flash = Some((Instant::now(), selection));
    }

    pub(super) fn finish_selection(&mut self, mut selection: DragSelection) -> Option<String> {
        if selection.dragged {
            self.click = None;
        } else {
            let count = self
                .click
                .as_ref()
                .filter(|prev| {
                    prev.id == selection.id
                        && prev.point == selection.start
                        && prev.at.elapsed() < Duration::from_millis(400)
                })
                .map_or(1, |prev| prev.count + 1);
            self.click = (count < 3).then(|| Click {
                id: selection.id.clone(),
                point: selection.start,
                at: Instant::now(),
                count,
            });
            if count == 1 || !selection.expand(count) {
                return None;
            }
        }
        let text = selection.text_mode(if self.raw_drag {
            CopyMode::Raw
        } else {
            CopyMode::Prose
        });
        self.highlight(selection);
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_fence_does_not_swallow_following_blocks() {
        let lines = [
            "```",
            "│ Quote",
            "```rust",
            "foo()",
            "```",
            "```js",
            "│ Next",
        ]
        .map(String::from);
        let buttons = blocks(&lines);
        assert_eq!(
            buttons
                .iter()
                .map(|b| (b.row, b.first, b.last))
                .collect::<Vec<_>>(),
            [(1, 1, 1), (2, 3, 3), (6, 6, 6)]
        );
    }

    #[test]
    fn word_and_code_cross_soft_wraps_but_raw_drag_keeps_them() {
        let mut parser =
            Parser::new_with_callbacks(dimension(3), dimension(5), 0, CursorState::default());
        parser.process(b"abcdefghij\r\nnext");
        let mut selection = DragSelection {
            id: "test".into(),
            screen: selection_viewport(&parser),
            area: Rect::new(0, 0, 5, 3),
            start: (1, 1),
            end: (1, 1),
            dragged: false,
        };
        assert!(selection.expand(2));
        assert_eq!(selection.text(), "abcdefghij");
        selection.end = (2, 3);
        assert_eq!(selection.text_mode(CopyMode::Code), "abcdefghij\nnext");
        assert_eq!(selection.text_mode(CopyMode::Raw), "abcde\nfghij\nnext");
    }

    #[test]
    fn flash_expires_without_holding_a_drag() {
        let parser =
            Parser::new_with_callbacks(dimension(2), dimension(10), 0, CursorState::default());
        let mut manager = PtyManager::default();
        manager.highlight(DragSelection {
            id: "test".into(),
            screen: selection_viewport(&parser),
            area: Rect::new(0, 0, 10, 2),
            start: (0, 0),
            end: (0, 3),
            dragged: true,
        });
        assert!(manager.selection.is_none());
        assert!(!manager.expire_copy());
        manager.flash.as_mut().unwrap().0 -= Duration::from_millis(500);
        assert!(manager.expire_copy());
        assert!(manager.flash.is_none());
    }
}
