//! Read-only sidebar. One outstanding request, capped directory and Git output.
use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::Rect,
    text::Line,
    widgets::{Block, Paragraph},
};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
};

#[derive(Default, Clone, PartialEq, Eq)]
struct Query {
    root: PathBuf,
    dir: PathBuf,
    tab: usize,
}

struct Row(String, Option<PathBuf>);
#[derive(Default)]
pub struct Panel {
    query: Query,
    rows: Vec<Row>,
    offset: usize,
    pending: Option<mpsc::Receiver<(Query, Vec<Row>)>>,
    refresh: bool,
}

impl Panel {
    pub fn update(&mut self, root: Option<&Path>) -> bool {
        let root = root.unwrap_or(Path::new(""));
        if self.query.root != root {
            self.query = Query {
                root: root.into(),
                ..Default::default()
            };
            self.invalidate();
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok((query, rows)) if query == self.query && !self.refresh => {
                    self.rows = rows;
                    self.pending = None;
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) => return false,
                _ => self.pending = None,
            }
        }
        if self.refresh && !root.as_os_str().is_empty() {
            self.refresh = false;
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            let query = self.query.clone();
            let ui = thread::current();
            thread::spawn(move || {
                let rows = load(&query).unwrap_or_else(|e| vec![Row(e.to_string(), None)]);
                let _ = tx.send((query, rows));
                ui.unpark();
            });
        }
        false
    }

    pub fn invalidate(&mut self) {
        self.rows.clear();
        self.offset = 0;
        self.refresh = true;
    }

    pub fn mouse(
        &mut self,
        kind: crossterm::event::MouseEventKind,
        x: u16,
        y: u16,
        height: u16,
    ) -> Option<PathBuf> {
        use crossterm::event::{MouseButton, MouseEventKind::*};
        match kind {
            ScrollUp => self.offset = self.offset.saturating_sub(3),
            ScrollDown => {
                self.offset = (self.offset + 3).min(
                    self.rows
                        .len()
                        .saturating_sub(height.saturating_sub(3) as usize),
                )
            }
            Down(MouseButton::Left) if y == 1 => {
                self.query.tab = match x {
                    1..=6 => 0,
                    7..=10 => 1,
                    11..=15 => 2,
                    16..=21 => 3,
                    _ => return None,
                };
                self.invalidate();
            }
            Down(MouseButton::Left) if y >= 2 && y + 1 < height => {
                let row = self.rows.get(self.offset + y as usize - 2)?;
                let path = row.1.clone()?;
                if !row.0.starts_with('▸') {
                    return Some(self.query.root.join(path));
                }
                self.query.dir = path;
                self.invalidate();
            }
            _ => {}
        }
        None
    }

    pub fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        let mut lines = vec![Line::styled(
            "Files Git Diff Index",
            theme.project_heading(),
        )];
        if self.query.root.as_os_str().is_empty() {
            lines.push(tr!("Откройте чат", "Open a chat").into());
        } else if self.pending.is_some() {
            lines.push("…".into());
        } else if self.rows.is_empty() {
            lines.push(tr!("Пусто", "Empty").into());
        } else {
            lines.extend(
                self.rows
                    .iter()
                    .skip(self.offset)
                    .take(area.height as usize)
                    .map(|row| Line::raw(&row.0)),
            );
        }
        let title = [
            tr!("Файлы", "Files"),
            "Git status",
            "Git diff",
            "Git staged",
        ][self.query.tab];
        frame.render_widget(
            Paragraph::new(lines).block(
                Block::bordered()
                    .title(format!("{title} · Alt+G"))
                    .border_style(theme.panel_border())
                    .title_style(theme.panel_title()),
            ),
            area,
        );
    }
}

fn clean(s: &str) -> String {
    let mut label = String::new();
    for c in s.chars() {
        if c.is_control() || c == '\\' {
            label.extend(c.escape_default());
        } else {
            label.push(c);
        }
    }
    label
}

fn load(q: &Query) -> io::Result<Vec<Row>> {
    if q.tab == 0 {
        let mut rows = Vec::new();
        if let Some(parent) = q.dir.parent() {
            rows.push(Row("▸ ..".into(), Some(parent.into())));
        }
        let mut entries = std::fs::read_dir(q.root.join(&q.dir))?
            .take(1001)
            .collect::<io::Result<Vec<_>>>()?;
        let truncated = entries.len() > 1000;
        entries.truncate(1000);
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name();
            if name == ".git" {
                continue;
            }
            let ty = entry.file_type()?;
            let label = if ty.is_dir() { "▸" } else { " " };
            rows.push(Row(
                format!("{label} {}", clean(&name.to_string_lossy())),
                (ty.is_dir() || ty.is_file()).then(|| q.dir.join(name)),
            ));
        }
        if truncated {
            rows.push(Row("… (1000)".into(), None));
        }
        return Ok(rows);
    }
    let mut cmd = Command::new("git");
    cmd.current_dir(&q.root).args([
        "--no-optional-locks",
        "--no-pager",
        "-c",
        "core.fsmonitor=false",
    ]);
    if q.tab == 1 {
        cmd.args(["status", "--short", "--branch", "--ignore-submodules=all"]);
    } else {
        cmd.args([
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
        ]);
        if q.tab == 3 {
            cmd.arg("--cached");
        }
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut data = Vec::new();
    let result = child
        .stdout
        .take()
        .unwrap()
        .take(262145)
        .read_to_end(&mut data);
    let truncated = data.len() > 262144;
    if truncated || result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    if !truncated && !status.success() {
        return Err(io::Error::other(tr!(
            "Git недоступен",
            "Git is unavailable"
        )));
    }
    let mut rows: Vec<_> = String::from_utf8_lossy(&data)
        .lines()
        .take(4000)
        .map(|s| Row(clean(s), None))
        .collect();
    if truncated || rows.len() == 4000 {
        rows.push(Row("…".into(), None));
    }
    Ok(rows)
}

#[derive(Default)]
pub struct Performance {
    pub frames: u64,
    previous: Option<(std::time::Instant, u64)>,
}

impl Performance {
    pub fn update(&mut self, label: &mut String) {
        if self
            .previous
            .is_some_and(|(t, _)| t.elapsed().as_secs() < 1)
        {
            return;
        }
        let Ok(stat) = std::fs::read_to_string("/proc/self/stat") else {
            return;
        };
        let Some((_, fields)) = stat.rsplit_once(") ") else {
            return;
        };
        let mut fields = fields.split_whitespace().skip(11);
        let Some(cpu) = fields
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .zip(fields.next().and_then(|v| v.parse::<u64>().ok()))
            .map(|(a, b)| a + b)
        else {
            return;
        };
        let rss = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|line| line.starts_with("VmRSS:"))?
                    .split_whitespace()
                    .nth(1)?
                    .parse::<u64>()
                    .ok()
            });
        let now = std::time::Instant::now();
        if let Some((then, old)) = self.previous.replace((now, cpu))
            && let Some(rss) = rss
        {
            let secs = now.duration_since(then).as_secs_f64();
            // SAFETY: sysconf takes a constant and no pointers.
            let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
            if ticks > 0 {
                *label = format!(
                    "TUI {:.0} FPS · CPU {:.1}% · RAM {} MiB · ",
                    self.frames as f64 / secs,
                    cpu.saturating_sub(old) as f64 * 100.0 / ticks as f64 / secs,
                    rss / 1024
                );
            }
        }
        self.frames = 0;
    }
}
