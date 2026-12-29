use super::*;

impl Viewport {
    fn reference(&self, row: u16, col: u16) -> Option<String> {
        let (rows, cols) = self.size;
        if row >= rows || col >= cols {
            return None;
        }
        let mut first = row;
        while first > 0 && self.wrapped[usize::from(first - 1)] {
            first -= 1;
        }
        let mut text = String::new();
        let mut offset = 0;
        for y in first..rows {
            for x in 0..cols {
                let cell = self.cell(y, x)?;
                if cell.is_wide_continuation() {
                    continue;
                }
                if y == row && x <= col {
                    offset = text.len();
                }
                text.push_str(if cell.has_contents() {
                    cell.contents()
                } else {
                    " "
                });
            }
            if !self.wrapped[usize::from(y)] {
                break;
            }
        }
        reference_at(&text, offset).map(str::to_owned)
    }
}

fn reference_at(text: &str, offset: usize) -> Option<&str> {
    let (left, right) = text.split_at(offset);
    for quote in ['`', '"'] {
        if left.matches(quote).count() % 2 == 1
            && let Some(end) = right.find(quote)
        {
            return Some(&text[left.rfind(quote)? + 1..offset + end]);
        }
    }
    let delimiter = |c: char| c.is_whitespace() || "`\"'<>[]()".contains(c);
    let start = left.trim_end_matches(|c| !delimiter(c)).len();
    let end = offset + right.find(delimiter).unwrap_or(right.len());
    let path = text[start..end].trim_end_matches(['.', ',', ';', ':']);
    (offset < start + path.len()).then_some(path)
}

fn resolve(root: &Path, reference: &str) -> Option<(PathBuf, Option<u32>)> {
    let reference = reference.strip_prefix("file://").unwrap_or(reference);
    let number = |s: &str| s.parse::<u32>().ok().filter(|n| *n > 0);
    let mut path = reference;
    let mut line = None;
    if let Some((file, n)) = reference.rsplit_once("#L")
        && let Some(n) = number(n)
    {
        path = file;
        line = Some(n);
    } else {
        for _ in 0..2 {
            let Some((file, n)) = path.rsplit_once(':') else {
                break;
            };
            let Some(n) = number(n) else { break };
            path = file;
            line = Some(n);
        }
    }
    let root = root.canonicalize().ok()?;
    let file = root.join(path).canonicalize().ok()?;
    (file.starts_with(root) && file.is_file()).then_some((file, line))
}

impl PtyManager {
    pub fn edit_chat_file(
        &mut self,
        chat: &Self,
        mouse: MouseEvent,
        area: Rect,
        bounds: Rect,
    ) -> io::Result<bool> {
        let inner = area.inner(ratatui::layout::Margin::new(1, 1));
        let Some(session) = chat.active.as_ref().and_then(|id| chat.sessions.get(id)) else {
            return Ok(false);
        };
        let root = &session.project_path;
        let Some((file, line)) = selection_viewport(&session.parser)
            .reference(mouse.row - inner.y, mouse.column - inner.x)
            .and_then(|s| resolve(root, &s))
        else {
            return Ok(false);
        };
        let mut command = CommandBuilder::new("nvim");
        command.cwd(root);
        if let Some(line) = line {
            command.arg(format!("+{line}"));
        }
        command.arg("--");
        command.arg(file);
        self.spawn_session(
            "file".into(),
            tr!("Файл", "File").into(),
            root,
            command,
            bounds,
        )?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visible_references() {
        for (text, target) in [
            ("см. [src/main.rs:12](url)", "src/main.rs:12"),
            ("см. `src/my file.rs`.", "src/my file.rs"),
            ("см. src/main.rs#L42,", "src/main.rs#L42"),
        ] {
            assert_eq!(reference_at(text, text.find("src").unwrap()), Some(target));
        }
        assert_eq!(reference_at("x y", 1), None);
    }

    #[test]
    fn file_scope_and_line() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let root = dir.join("project");
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("a");
        std::fs::write(&file, "").unwrap();
        std::fs::write(dir.join("outside"), "").unwrap();
        std::os::unix::fs::symlink("../outside", root.join("link")).unwrap();
        for bad in ["../outside", "link", ".", "missing"] {
            assert!(resolve(&root, bad).is_none());
        }
        for reference in ["a:12:3", "a#L12", &format!("{}:12", file.display())] {
            assert_eq!(
                resolve(&root, reference),
                Some((file.canonicalize().unwrap(), Some(12)))
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
