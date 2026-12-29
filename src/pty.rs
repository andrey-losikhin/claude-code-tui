mod copy;
pub use copy::CopyBlock;
mod file_link;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread;

use crossterm::cursor::SetCursorStyle;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use vt100::{Color as VtColor, Parser};

struct ManagedSession {
    title: String,
    project_path: PathBuf,
    master: Box<dyn MasterPty + Send>,
    writer: InputWriter,
    child: Box<dyn Child + Send + Sync>,
    output: Receiver<Vec<u8>>,
    remainder: Vec<u8>,
    parser: Parser<CursorState>,
    stopped: Option<String>,
    launched: u64,
    /// Digest of the first message passed to Codex.
    prompt: Option<u64>,
}

// Keep only visible cells. Cloning the parser screen also copies 2,000 history rows.
#[derive(Clone)]
struct Viewport {
    size: (u16, u16),
    cells: Vec<Option<vt100::Cell>>,
    wrapped: Vec<bool>,
    cursor: Option<(u16, u16)>,
    style: SetCursorStyle,
}

impl Viewport {
    fn capture(screen: &vt100::Screen) -> Self {
        let (rows, cols) = screen_size(screen);
        let mut cells = Vec::with_capacity(usize::from(rows) * usize::from(cols));
        for row in 0..rows {
            for col in 0..cols {
                cells.push(screen.cell(row, col).cloned());
            }
        }
        Self {
            size: (rows, cols),
            cells,
            wrapped: (0..rows).map(|row| screen.row_wrapped(row)).collect(),
            cursor: (!screen.hide_cursor() && screen.scrollback() == 0)
                .then(|| screen.cursor_position()),
            style: cursor_style(screen),
        }
    }

    fn cell(&self, row: u16, col: u16) -> Option<&vt100::Cell> {
        self.cells
            .get(usize::from(row) * usize::from(self.size.1) + usize::from(col))
            .and_then(Option::as_ref)
    }
}

#[derive(Default)]
struct CursorState {
    pending: Option<(std::time::Instant, Viewport)>,
    /// Answers to terminal queries (DSR/DA) that the child waits for.
    replies: Vec<u8>,
}

fn dimension(value: u16) -> std::num::NonZeroU16 {
    std::num::NonZeroU16::new(value).unwrap_or(std::num::NonZeroU16::MIN)
}

fn screen_size(screen: &vt100::Screen) -> (u16, u16) {
    let (rows, cols) = screen.size();
    (rows.get(), cols.get())
}

fn cursor_style(screen: &vt100::Screen) -> SetCursorStyle {
    use vt100::CursorStyle;
    match screen.cursor_style() {
        CursorStyle::Default => SetCursorStyle::DefaultUserShape,
        CursorStyle::BlinkBlock => SetCursorStyle::BlinkingBlock,
        CursorStyle::SteadyBlock => SetCursorStyle::SteadyBlock,
        CursorStyle::BlinkUnderline => SetCursorStyle::BlinkingUnderScore,
        CursorStyle::SteadyUnderline => SetCursorStyle::SteadyUnderScore,
        CursorStyle::BlinkVerticalBar => SetCursorStyle::BlinkingBar,
        CursorStyle::SteadyVerticalBar => SetCursorStyle::SteadyBar,
    }
}

impl vt100::Callbacks for CursorState {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        first: Option<u8>,
        second: Option<u8>,
        params: &[&[u16]],
        command: char,
    ) {
        if first == Some(b'?') && second.is_none() && params.iter().any(|p| matches!(*p, [2026])) {
            match command {
                'h' if self.pending.is_none() => {
                    self.pending = Some((std::time::Instant::now(), Viewport::capture(screen)));
                }
                'l' => self.pending = None,
                _ => {}
            }
        }
        if first.is_none() && second.is_none() && self.replies.len() < 1024 {
            let param = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
            match (command, param) {
                ('n', 5) => self.replies.extend_from_slice(b"\x1b[0n"),
                ('n', 6) => {
                    let (row, col) = screen.cursor_position();
                    let reply = format!("\x1b[{};{}R", row + 1, col + 1);
                    self.replies.extend_from_slice(reply.as_bytes());
                }
                ('c', 0) => self.replies.extend_from_slice(b"\x1b[?62;22c"),
                _ => {}
            }
        }
    }
}

/// Non-blocking PTY input: a dedicated thread performs the (possibly blocking) writes,
/// so a child that stops reading stdin cannot freeze the whole UI.
struct InputWriter {
    queue: SyncSender<Vec<u8>>,
    queued: Arc<AtomicUsize>,
}

impl InputWriter {
    fn spawn(mut writer: Box<dyn Write + Send>) -> Self {
        let (queue, receiver) = mpsc::sync_channel::<Vec<u8>>(512);
        let queued = Arc::new(AtomicUsize::new(0));
        let pending = queued.clone();
        thread::spawn(move || {
            while let Ok(bytes) = receiver.recv() {
                let result = writer.write_all(&bytes).and_then(|()| writer.flush());
                pending.fetch_sub(bytes.len(), Ordering::Relaxed);
                if result.is_err() {
                    break;
                }
            }
        });
        Self { queue, queued }
    }

    fn send(&self, bytes: &[u8]) -> io::Result<()> {
        // A bracketed paste must enter the queue with its closing marker.
        const LIMIT: usize = 512 * 4096;
        let full = || {
            io::Error::new(
                io::ErrorKind::WouldBlock,
                tr!(
                    "Ввод не отправлен: превышен лимит очереди PTY",
                    "Input not sent: the PTY queue is full"
                ),
            )
        };
        // Only the UI enqueues input. The writer can only reduce this count.
        if bytes.len() > LIMIT - self.queued.load(Ordering::Relaxed) {
            return Err(full());
        }
        self.queued.fetch_add(bytes.len(), Ordering::Relaxed);
        self.queue.try_send(bytes.to_vec()).map_err(|error| {
            self.queued.fetch_sub(bytes.len(), Ordering::Relaxed);
            match error {
                TrySendError::Full(_) => full(),
                TrySendError::Disconnected(_) => io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    tr!("процесс закрыл ввод", "the process closed its input"),
                ),
            }
        })
    }
}

#[derive(Clone, Debug)]
pub struct OpenSession {
    pub id: String,
    pub title: String,
    pub project_path: PathBuf,
    pub active: bool,
    pub running: bool,
}

#[derive(Default)]
pub struct PtyManager {
    sessions: HashMap<String, ManagedSession>,
    order: Vec<String>,
    // Closed sessions whose processes are still being stopped.
    closing: HashMap<String, thread::JoinHandle<()>>,
    active: Option<String>,
    selection: Option<DragSelection>,
    flash: Option<(std::time::Instant, DragSelection)>,
    click: Option<copy::Click>,
    raw_drag: bool,
    next_background: usize,
    backlog: bool,
    fresh: bool,
    pub hook_settings: Option<String>,
}

#[derive(PartialEq)]
enum CopyMode {
    Prose,
    Code,
    Raw,
}

struct DragSelection {
    id: String,
    screen: Viewport,
    area: Rect,
    start: (u16, u16),
    end: (u16, u16),
    dragged: bool,
}

impl DragSelection {
    fn point(&self, mouse: MouseEvent) -> (u16, u16) {
        let (rows, cols) = self.screen.size;
        (
            mouse
                .row
                .saturating_sub(self.area.y)
                .min(rows.saturating_sub(1)),
            mouse
                .column
                .saturating_sub(self.area.x)
                .min(cols.saturating_sub(1)),
        )
    }

    fn range(&self, row: u16) -> Option<(u16, u16)> {
        let (start, end) = if self.start <= self.end {
            (self.start, self.end)
        } else {
            (self.end, self.start)
        };
        if row < start.0 || row > end.0 {
            return None;
        }
        let (_, cols) = self.screen.size;
        let mut first = if row == start.0 { start.1 } else { 0 };
        let mut last = if row == end.0 {
            end.1.saturating_add(1).min(cols)
        } else {
            cols
        };
        if self
            .screen
            .cell(row, first)
            .is_some_and(|cell| cell.is_wide_continuation())
        {
            first = first.saturating_sub(1);
        }
        if last < cols
            && self
                .screen
                .cell(row, last)
                .is_some_and(|cell| cell.is_wide_continuation())
        {
            last += 1;
        }
        Some((first, last))
    }

    // Inspect the entire row even if the drag stops inside a table cell.
    // Returns the first column after the bars and the nesting depth.
    fn quote_prefix(&self, row: u16) -> Option<(u16, u16)> {
        let cols = self.screen.size.1;
        let at = |col| {
            self.screen
                .cell(row, col)
                .map_or("", |cell| cell.contents())
        };
        let blank = |col| at(col).trim().is_empty();
        let mut bar = (0..cols).find(|&col| !blank(col))?;
        // A reply that opens with a quote has the message bullet before the bar.
        if matches!(at(bar), "●" | "⏺" | "•") && blank(bar + 1) {
            bar = (bar + 1..cols).find(|&col| !blank(col))?;
        }
        if !matches!(at(bar), "│" | "┃" | "▎" | "▏" | "▌" | "▍") || !blank(bar + 1) {
            return None;
        }
        let (mut end, mut depth) = (bar + 2, 1);
        while matches!(at(end), "▎" | "▏" | "▌" | "▍") && blank(end + 1) {
            end += 2;
            depth += 1;
        }
        if (end..cols).any(|col| matches!(at(col), "│" | "┃" | "┆" | "┊")) {
            return None;
        }
        Some((end, depth))
    }

    fn text(&self) -> String {
        self.text_mode(CopyMode::Prose)
    }

    fn text_mode(&self, mode: CopyMode) -> String {
        let (rows, _) = self.screen.size;
        let mut output = String::new();
        let mut previous: Option<copy::Row> = None;
        for row in 0..rows {
            let Some((start, end)) = self.range(row) else {
                continue;
            };
            let mut text = String::new();
            let mut layout = self.layout(row);
            let start = if mode == CopyMode::Prose {
                start.max(layout.quote.map_or(0, |(end, _)| end))
            } else {
                start
            };
            let mut next = start;
            for col in start..end {
                let Some(cell) = self.screen.cell(row, col) else {
                    continue;
                };
                if cell.has_contents() && !cell.is_wide_continuation() {
                    text.extend(std::iter::repeat_n(
                        ' ',
                        usize::from(col.saturating_sub(next)),
                    ));
                    text.push_str(cell.contents());
                    next = col + if cell.is_wide() { 2 } else { 1 };
                }
            }
            let wrapped = self.screen.wrapped[usize::from(row)];
            if mode == CopyMode::Prose && (layout.quote.is_some() || !wrapped) {
                text.truncate(text.trim_end_matches(' ').len());
            }
            if let Some(previous) = &previous {
                if mode != CopyMode::Raw && self.screen.wrapped[usize::from(row - 1)] {
                    layout.continue_paragraph(previous);
                } else if mode == CopyMode::Prose && layout.continues(previous, self.screen.size.1)
                {
                    layout.continue_paragraph(previous);
                    output.push(' ');
                    text.drain(..text.len() - text.trim_start().len());
                } else {
                    output.push('\n');
                }
            }
            output.push_str(&text);
            previous = Some(layout);
        }
        output
    }
}

fn npm_bin() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| home.join(".local/share/npm-global/bin"))
}

/// Whether a chat with this agent can be started, looking where `spawn` looks.
pub fn agent_installed(codex: bool) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let name = if codex { "codex" } else { "claude" };
    std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .chain(npm_bin().filter(|_| codex))
        .any(|dir| {
            dir.join(name)
                .metadata()
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
}

impl PtyManager {
    pub fn start(
        &mut self,
        id: Option<&str>,
        title: String,
        project_path: &Path,
        launch: Launch<'_>,
        model: Option<&str>,
        size: Rect,
    ) -> io::Result<String> {
        if let Some(id) = id
            && let Some(session) = self
                .sessions
                .get_mut(id)
                .filter(|session| session.stopped.is_none())
        {
            session.title = title;
            self.active = Some(id.to_owned());
            return Ok(id.to_owned());
        }

        let session_id = id
            .map(str::to_owned)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        if matches!(launch, Launch::Codex(_)) || crate::codex::is_codex(&session_id) {
            let mut command = CommandBuilder::new("codex");
            // Desktop launchers may not inherit the shell's npm prefix.
            if let Some(npm) = npm_bin().filter(|npm| npm.join("codex").is_file())
                && let Some(path) = std::env::var_os("PATH")
                && let Ok(paths) = std::env::join_paths(std::env::split_paths(&path).chain([npm]))
            {
                command.env("PATH", paths);
            }
            if let Some(model) = model {
                command.arg(format!("--model={model}"));
            }
            command.cwd(project_path);
            let mut digest = None;
            let key = if matches!(launch, Launch::New) && session_id.starts_with("pending-codex-") {
                session_id
            } else if let Launch::Codex(prompt) = launch {
                if let Some(text) = prompt {
                    command.arg(text);
                    digest = Some(crate::codex::prompt_digest(text));
                }
                format!("pending-codex-{session_id}")
            } else {
                let native = crate::codex::native(&session_id).ok_or_else(|| {
                    io::Error::other(tr!(
                        "Codex ещё не записал ID",
                        "Codex has not written its ID yet"
                    ))
                })?;
                command.args(["resume", native]);
                session_id
            };
            let id = self.spawn_session(key, title, project_path, command, size)?;
            if let Some(session) = self.sessions.get_mut(&id) {
                session.prompt = digest;
            }
            return Ok(id);
        }
        let mut command = CommandBuilder::new("claude");
        command.cwd(project_path);
        if let Some(settings) = &self.hook_settings {
            command.arg("--settings");
            command.arg(settings);
        }
        if let Launch::Resume(resume_id) = launch {
            command.arg(format!("--resume={resume_id}"));
        } else {
            command.arg(format!("--session-id={session_id}"));
        }
        if let Some(model) = model {
            command.arg(format!("--model={model}"));
        }
        if let Launch::Flow(slug, source, message) = launch {
            let prompt = crate::flow::prompt(project_path, slug, false, source)?;
            command.arg(crate::flow::with_message(prompt, message));
        } else if let Launch::Prompt(prompt) = launch {
            command.arg(prompt);
        }
        self.spawn_session(session_id, title, project_path, command, size)
    }

    pub fn start_editor(
        &mut self,
        id: &str,
        file: &Path,
        cwd: &Path,
        size: Rect,
    ) -> io::Result<()> {
        if self.is_running(id) {
            self.active = Some(id.to_owned());
            return Ok(());
        }
        let mut command = CommandBuilder::new("nvim");
        command.cwd(cwd);
        // Russian is added only when its dictionary is installed: otherwise Neovim
        // would ask to download it inside the note pane.
        command.arg("-c");
        command.arg(
            "setlocal spell spelllang=en | \
             if globpath(&rtp, 'spell/ru.utf-8.spl') !=# '' | setlocal spelllang=ru,en | endif",
        );
        command.arg("--");
        command.arg(file);
        self.spawn_session(
            id.to_owned(),
            tr!("Заметка", "Note").to_owned(),
            cwd,
            command,
            size,
        )?;
        Ok(())
    }

    pub fn start_project(
        &mut self,
        id: &str,
        cwd: &Path,
        file: Option<&Path>,
        size: Rect,
    ) -> io::Result<()> {
        let mut command = CommandBuilder::new("nvim");
        command.cwd(cwd);
        // Keep project mappings local to this process. No project text is interpolated.
        for arg in [
            "--clean",
            "-i",
            "NONE",
            "-c",
            "let g:netrw_liststyle=3",
            "-c",
            "nnoremap <Space>1 :Explore .<CR>",
            "-c",
            "nnoremap <Space>2 :tabnew<CR>:terminal git --no-pager status --short --branch<CR>",
            "-c",
            "nnoremap <Space>3 :tabnew<CR>:terminal git --no-pager diff --color=always --no-ext-diff --no-textconv<CR>",
            "-c",
            "nnoremap <Space>4 :tabnew<CR>:terminal<Space>",
            "-c",
            "nnoremap <Space>5 :tabnew<CR>:terminal<CR>i",
            "-c",
            "nnoremap <Space>6 :tabnew<CR>:terminal git worktree list<CR>",
            "-c",
            "nnoremap <Space>7 :tabnew<CR>:terminal git --no-pager diff --cached --color=always --no-ext-diff --no-textconv<CR>",
            "-c",
            "nnoremap <Space>8 :tabnew<CR>:terminal git worktree add --<Space>",
        ] {
            command.arg(arg);
        }
        if let Some(file) = file {
            command.arg("--");
            command.arg(file);
        } else {
            command.arg("-c");
            command.arg("Explore .");
        }
        self.spawn_session(
            id.into(),
            tr!("Проект", "Project").into(),
            cwd,
            command,
            size,
        )?;
        Ok(())
    }

    pub fn start_output_viewer(&mut self, file: &Path, cwd: &Path, size: Rect) -> io::Result<()> {
        self.start_viewer(file, cwd, size, None)
    }
    pub fn start_search_viewer(
        &mut self,
        file: &Path,
        cwd: &Path,
        size: Rect,
        line: usize,
    ) -> io::Result<()> {
        self.start_viewer(file, cwd, size, Some(line))
    }
    fn start_viewer(
        &mut self,
        file: &Path,
        cwd: &Path,
        size: Rect,
        line: Option<usize>,
    ) -> io::Result<()> {
        let mut command = CommandBuilder::new("nvim");
        command.cwd(cwd);
        command.arg("-R");
        command.arg("-n");
        command.arg("-c");
        command.arg("setlocal buftype=nofile bufhidden=wipe noswapfile");
        command.arg("-c");
        command.arg(
            line.map(|line| format!("normal! {}Gzz", line.max(1)))
                .unwrap_or_else(|| "normal! G".into()),
        );
        command.arg("--");
        command.arg(file);
        self.spawn_session(
            "output-viewer".to_owned(),
            tr!("Вывод чата", "Chat output").to_owned(),
            cwd,
            command,
            size,
        )?;
        Ok(())
    }

    pub fn active_output(&self) -> Option<String> {
        let session = self.active.as_ref().and_then(|id| self.sessions.get(id))?;
        Some(screen_output(session.parser.screen()))
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.sessions
            .get(id)
            .is_some_and(|session| session.stopped.is_none())
    }

    pub fn select_active(&mut self, id: Option<&str>) {
        self.active = id
            .filter(|id| self.sessions.contains_key(*id))
            .map(str::to_owned);
    }

    pub fn running_ids(&self) -> Vec<String> {
        self.order
            .iter()
            .filter(|id| self.is_running(id))
            .cloned()
            .collect()
    }

    fn spawn_session(
        &mut self,
        session_id: String,
        title: String,
        project_path: &Path,
        command: CommandBuilder,
        size: Rect,
    ) -> io::Result<String> {
        // Two processes must not work with one chat at the same time.
        if let Some(worker) = self.closing.remove(&session_id) {
            let _ = worker.join();
        }
        let cols = size.width.saturating_sub(2).max(1);
        let rows = size.height.saturating_sub(2).max(1);
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(io::Error::other)?;

        let launched = crate::events::unix_now();
        let mut child = pair
            .slave
            .spawn_command(command)
            .map_err(io::Error::other)?;
        drop(pair.slave);

        let handles = (|| {
            let reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
            let writer = pair.master.take_writer().map_err(io::Error::other)?;
            Ok::<_, io::Error>((reader, InputWriter::spawn(writer)))
        })();
        let (reader, writer) = match handles {
            Ok(handles) => handles,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        let (sender, output) = mpsc::sync_channel(128);
        let ui = thread::current();
        thread::spawn(move || {
            read_output(reader, sender, &ui);
            ui.unpark();
        });

        if !self.order.contains(&session_id) {
            self.order.push(session_id.clone());
        }
        self.active = Some(session_id.clone());
        self.sessions.insert(
            session_id.clone(),
            ManagedSession {
                title,
                project_path: project_path.to_path_buf(),
                master: pair.master,
                writer,
                child,
                output,
                remainder: Vec::new(),
                parser: Parser::new_with_callbacks(
                    dimension(rows),
                    dimension(cols),
                    2_000,
                    CursorState::default(),
                ),
                stopped: None,
                launched,
                prompt: None,
            },
        );
        Ok(session_id)
    }

    pub fn bind_codex(
        &mut self,
        history: &[crate::sessions::Session],
        mut rebind: impl FnMut(&str, &str),
    ) {
        let started = self.started_chats(history);
        for old in self
            .order
            .iter_mut()
            .filter(|id| id.starts_with("pending-codex-"))
        {
            let Some(session) = self.sessions.get(old) else {
                continue;
            };
            let found = match session.child.process_id().and_then(crate::codex::rollout) {
                Some(path) => history.iter().find(|s| {
                    s.codex.is_some()
                        && s.history_path.as_ref().is_some_and(|p| {
                            p == &path
                                || (p.file_name() == path.file_name()
                                    && p.canonicalize().ok().as_ref() == Some(&path))
                        })
                }),
                None => started
                    .get(old)
                    .and_then(|id| history.iter().find(|s| s.id == *id)),
            };
            let Some(s) = found else {
                continue;
            };
            if self.sessions.contains_key(&s.id) {
                continue;
            }
            if self.active.as_ref() == Some(old) {
                self.active = Some(s.id.clone());
            }
            let session = self.sessions.remove(old).unwrap();
            self.sessions.insert(s.id.clone(), session);
            rebind(old, &s.id);
            *old = s.id.clone();
        }
    }

    /// Since 0.180 a Codex daemon writes the rollouts, so the chat process does not hold its
    /// own. Such chats are told apart by folder, start time and first message; a chat with
    /// more than one possible rollout stays unbound.
    fn started_chats(&self, history: &[crate::sessions::Session]) -> HashMap<String, String> {
        let pending: Vec<_> = self
            .sessions
            .iter()
            .filter(|(id, session)| id.starts_with("pending-codex-") && session.stopped.is_none())
            .collect();
        if pending.is_empty() {
            return HashMap::new();
        }
        let folder = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let chats: Vec<_> = history
            .iter()
            .filter(|s| !self.sessions.contains_key(&s.id))
            .filter_map(|s| {
                let snap = s.codex.as_ref()?;
                Some((s, snap.started?, snap.prompt?))
            })
            .collect();
        let fits = |session: &ManagedSession, chat: &(&crate::sessions::Session, u64, u64)| {
            chat.1 >= session.launched
                && match session.prompt {
                    Some(prompt) => prompt == chat.2,
                    // A chat started with a known message belongs to that window.
                    None => pending
                        .iter()
                        .all(|(_, other)| other.prompt != Some(chat.2)),
                }
                && folder(&chat.0.project_path) == folder(&session.project_path)
        };
        pending
            .iter()
            .filter_map(|(id, session)| {
                let mut fitting = chats.iter().filter(|chat| fits(session, chat));
                let (chat, ..) = fitting.next()?;
                let rivals = pending.iter().filter(|(_, other)| {
                    other.prompt == session.prompt
                        && folder(&other.project_path) == folder(&session.project_path)
                });
                (fitting.next().is_none() && rivals.count() == 1)
                    .then(|| ((*id).clone(), chat.id.clone()))
            })
            .collect()
    }

    pub fn rebind_tool(&mut self, old: &str, new: &str) {
        if self.sessions.contains_key(new) {
            return;
        }
        if let Some(session) = self.sessions.remove(old) {
            self.sessions.insert(new.into(), session);
            if let Some(id) = self.order.iter_mut().find(|id| *id == old) {
                *id = new.into();
            }
            if self.active.as_deref() == Some(old) {
                self.active = Some(new.into());
            }
        }
    }

    pub fn active_id(&self) -> Option<&str> {
        self.active.as_deref()
    }

    pub fn active_title(&self) -> Option<&str> {
        self.active
            .as_ref()
            .and_then(|id| self.sessions.get(id))
            .map(|session| session.title.as_str())
    }

    pub fn active_project_path(&self) -> Option<&Path> {
        self.active
            .as_ref()
            .and_then(|id| self.sessions.get(id))
            .map(|session| session.project_path.as_path())
    }

    pub fn open_sessions(&self) -> Vec<OpenSession> {
        self.order
            .iter()
            .filter_map(|id| {
                let session = self.sessions.get(id)?;
                Some(OpenSession {
                    id: id.clone(),
                    title: session.title.clone(),
                    project_path: session.project_path.clone(),
                    active: self.active.as_deref() == Some(id),
                    running: session.stopped.is_none(),
                })
            })
            .collect()
    }

    pub fn active_cursor(&self) -> Option<(u16, u16)> {
        let session = self.active.as_ref().and_then(|id| self.sessions.get(id))?;
        if let Some((_, frame)) = &session.parser.callbacks().pending {
            return frame.cursor;
        }
        let screen = session.parser.screen();
        if screen.hide_cursor() || screen.scrollback() > 0 {
            None
        } else {
            Some(screen.cursor_position())
        }
    }

    pub fn active_cursor_style(&self) -> SetCursorStyle {
        self.active
            .as_ref()
            .and_then(|id| self.sessions.get(id))
            .map(|session| {
                session.parser.callbacks().pending.as_ref().map_or_else(
                    || cursor_style(session.parser.screen()),
                    |(_, frame)| frame.style,
                )
            })
            .unwrap_or(SetCursorStyle::DefaultUserShape)
    }

    /// Puts the open chats in the given order of the same IDs.
    pub fn arrange(&mut self, order: Vec<String>) {
        debug_assert_eq!(order.len(), self.order.len());
        self.order = order;
    }

    pub fn cycle(&mut self, reverse: bool) -> bool {
        if self.order.is_empty() {
            return false;
        }
        let current = self
            .active
            .as_ref()
            .and_then(|id| self.order.iter().position(|item| item == id));
        let next = match (current, reverse) {
            (None, true) => self.order.len() - 1,
            (None, false) => 0,
            (Some(current), true) => (current + self.order.len() - 1) % self.order.len(),
            (Some(current), false) => (current + 1) % self.order.len(),
        };
        self.active = Some(self.order[next].clone());
        true
    }

    pub fn close_active(&mut self) -> io::Result<Option<String>> {
        let Some(id) = self.active.clone() else {
            return Ok(None);
        };
        self.close_id(&id)
    }

    pub fn close_id(&mut self, id: &str) -> io::Result<Option<String>> {
        let Some(session) = self.sessions.remove(id) else {
            return Ok(None);
        };
        self.closing.retain(|_, worker| !worker.is_finished());
        if session.stopped.is_none() {
            let worker = thread::spawn(move || {
                // Own the whole session: dropping the PTY sends newline/EOT to a live child.
                let mut session = session;
                terminate(vec![&mut session.child]);
            });
            self.closing.insert(id.to_owned(), worker);
        }
        self.order.retain(|session_id| session_id != id);
        if self.active_id() == Some(id) {
            self.active = None;
        }
        Ok(Some(id.to_owned()))
    }

    /// True when the last drain stopped on its time budget with output still queued.
    pub fn has_backlog(&self) -> bool {
        self.backlog
    }

    pub fn drain_output(&mut self) -> bool {
        let mut completed = false;
        // A busy child must not hold the UI until its queue becomes empty.
        // Parse the active child first, then rotate background children fairly.
        let mut ids: Vec<String> = self.active.iter().cloned().collect();
        let mut background: Vec<String> = self
            .order
            .iter()
            .filter(|id| self.active.as_ref() != Some(*id))
            .cloned()
            .collect();
        if !background.is_empty() {
            let offset = self.next_background % background.len();
            background.rotate_left(offset);
            self.next_background = (offset + 1) % background.len();
        }
        ids.extend(background);
        let start = std::time::Instant::now();
        let deadline = start + std::time::Duration::from_millis(14);
        self.backlog = false;
        let mut active_busy = false;
        let mut processed = false;
        for id in ids {
            let Some(session) = self.sessions.get_mut(&id) else {
                continue;
            };
            // Active output gets most of the budget so a CLI frame is rarely shown half-parsed;
            // hidden children are time-boxed so they cannot starve each other or the UI.
            let is_active = self.active.as_ref() == Some(&id);
            // Hidden children get more time when the active one has nothing queued.
            let share = std::time::Duration::from_millis(match (is_active, active_busy) {
                (true, _) => 8,
                (false, true) => 2,
                (false, false) => 6,
            });
            let session_deadline = deadline.min(std::time::Instant::now() + share);
            loop {
                if std::time::Instant::now() >= session_deadline {
                    self.backlog = true;
                    active_busy |= is_active;
                    break;
                }
                let bytes = if session.remainder.is_empty() {
                    let Ok(bytes) = session.output.try_recv() else {
                        break;
                    };
                    bytes
                } else {
                    std::mem::take(&mut session.remainder)
                };
                // A single read can contain many DECSETs. Check the budget after
                // possible frame starts without interpreting escape sequences here.
                let mut consumed = 0;
                for chunk in bytes.split_inclusive(|byte| *byte == b'h') {
                    session.parser.process(chunk);
                    consumed += chunk.len();
                    if consumed < bytes.len() && std::time::Instant::now() >= session_deadline {
                        session.remainder = bytes[consumed..].to_vec();
                        break;
                    }
                }
                processed |= is_active;
            }
            let state = session.parser.callbacks_mut();
            if state
                .pending
                .as_ref()
                .is_some_and(|(start, _)| start.elapsed() >= std::time::Duration::from_millis(150))
            {
                state.pending = None;
                processed |= is_active;
            }
            let replies = std::mem::take(&mut state.replies);
            if !replies.is_empty() {
                let _ = session.writer.send(&replies);
            }
            if session.stopped.is_none() {
                match session.child.try_wait() {
                    Ok(Some(status)) => {
                        session.stopped = Some(trf!("Завершён: {status}", "Exited: {status}"));
                        completed = true;
                    }
                    Ok(None) => {}
                    Err(error) => {
                        session.stopped =
                            Some(trf!("Ошибка процесса: {error}", "Process error: {error}"))
                    }
                }
            }
        }
        self.fresh |= processed;
        completed
    }

    /// True once if active child output was parsed since the last call (screen may differ).
    pub fn take_fresh_output(&mut self) -> bool {
        std::mem::take(&mut self.fresh)
    }

    pub fn remove_stopped(&mut self) {
        self.sessions.retain(|_, session| session.stopped.is_none());
        self.order.retain(|id| self.sessions.contains_key(id));
        if self
            .active
            .as_ref()
            .is_some_and(|id| !self.sessions.contains_key(id))
        {
            self.active = None;
        }
    }

    pub fn sync_titles(&mut self, mut resolve: impl FnMut(&str) -> Option<String>) {
        for (id, session) in &mut self.sessions {
            if let Some(title) = resolve(id) {
                session.title = title;
            }
        }
    }

    pub fn resize(&mut self, area: Rect) {
        let cols = area.width.saturating_sub(2).max(1);
        let rows = area.height.saturating_sub(2).max(1);
        if self.selection.as_ref().is_some_and(|selection| {
            selection.screen.size != (rows, cols)
                || selection.area.x != area.x.saturating_add(1)
                || selection.area.y != area.y.saturating_add(1)
        }) {
            self.clear_selection();
        }
        for session in self.sessions.values_mut() {
            if screen_size(session.parser.screen()) != (rows, cols) {
                session.parser.callbacks_mut().pending = None;
                let _ = session.master.resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                });
                session
                    .parser
                    .screen_mut()
                    .set_size(dimension(rows), dimension(cols));
            }
        }
    }

    pub fn send_key(&mut self, key: KeyEvent) -> io::Result<()> {
        self.clear_selection();
        let application_cursor = self
            .active
            .as_ref()
            .and_then(|id| self.sessions.get(id))
            .is_some_and(|session| session.parser.screen().application_cursor());
        if let Some(bytes) = encode_key(key, application_cursor) {
            self.send_bytes(&bytes)?;
        }
        Ok(())
    }

    pub fn send_paste(&mut self, text: &str) -> io::Result<()> {
        self.clear_selection();
        let bracketed = self
            .active
            .as_ref()
            .and_then(|id| self.sessions.get(id))
            .is_some_and(|session| session.parser.screen().bracketed_paste());
        self.send_bytes(&encode_paste(text, bracketed))
    }

    pub fn send_mouse(&mut self, mouse: MouseEvent, area: Rect) -> io::Result<()> {
        let Some(session) = self
            .active
            .as_ref()
            .and_then(|id| self.sessions.get_mut(id))
        else {
            return Ok(());
        };
        if session.stopped.is_some() {
            return Ok(());
        }
        let screen = session.parser.screen();
        if let Some(bytes) = encode_mouse(
            mouse,
            area,
            screen.mouse_protocol_mode(),
            screen.mouse_protocol_encoding(),
        ) {
            session.writer.send(&bytes)?;
        } else if screen.mouse_protocol_mode() == vt100::MouseProtocolMode::None {
            let scroll = screen.scrollback();
            let next = match mouse.kind {
                MouseEventKind::ScrollUp => scroll.saturating_add(3),
                MouseEventKind::ScrollDown => scroll.saturating_sub(3),
                _ => scroll,
            };
            session.parser.screen_mut().set_scrollback(next);
        }
        Ok(())
    }

    pub fn clear_selection(&mut self) {
        self.selection = None;
        self.flash = None;
        self.click = None;
    }

    pub fn select_mouse(&mut self, mouse: MouseEvent, area: Rect) -> (bool, Option<String>) {
        if self
            .selection
            .as_ref()
            .is_some_and(|selection| self.active.as_deref() != Some(&selection.id))
        {
            self.clear_selection();
        }
        let inner = area.inner(ratatui::layout::Margin::new(1, 1));
        if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
            self.selection = None;
            self.flash = None;
            self.raw_drag = mouse.modifiers.contains(KeyModifiers::SHIFT);
            if inner.contains((mouse.column, mouse.row).into())
                && let Some(session) = self.active.as_ref().and_then(|id| self.sessions.get(id))
            {
                let point = (mouse.row - inner.y, mouse.column - inner.x);
                self.selection = Some(DragSelection {
                    id: self.active.clone().unwrap(),
                    screen: selection_viewport(&session.parser),
                    area: inner,
                    start: point,
                    end: point,
                    dragged: false,
                });
            }
        } else if matches!(
            mouse.kind,
            MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left)
        ) {
            if let Some(selection) = &mut self.selection {
                selection.end = selection.point(mouse);
                selection.dragged |= selection.start != selection.end;
                if mouse.kind == MouseEventKind::Up(MouseButton::Left) {
                    let selection = self.selection.take().unwrap();
                    let text = self.finish_selection(selection);
                    return (text.is_some(), text);
                }
                return (true, None);
            }
        } else if matches!(
            mouse.kind,
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
        ) {
            self.clear_selection();
        }
        (false, None)
    }

    pub fn send_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        let Some(id) = &self.active else {
            return Ok(());
        };
        let Some(session) = self.sessions.get_mut(id) else {
            return Ok(());
        };
        if session.stopped.is_some() {
            return Ok(());
        }
        // There is no interactive shell to foreground a suspended CLI.
        if let Some(pid) = session.child.process_id()
            && let Ok(stat) = std::fs::read(format!("/proc/{pid}/stat"))
            && stat
                .rsplit(|b| *b == b')')
                .next()
                .is_some_and(|tail| tail.starts_with(b" T "))
        {
            signal_group(session.child.as_ref(), libc::SIGCONT);
        }
        session.parser.screen_mut().set_scrollback(0);
        session.writer.send(bytes)
    }

    pub fn active_lines(&self) -> Vec<Line<'static>> {
        self.session_lines(self.active_id())
    }

    pub fn session_lines(&self, id: Option<&str>) -> Vec<Line<'static>> {
        let Some(session) = id.and_then(|id| self.sessions.get(id)) else {
            return vec![Line::from(tr!(
                "Нет активной CLI-сессии",
                "No active CLI session"
            ))];
        };
        let selection = self
            .selection
            .as_ref()
            .filter(|selection| id == Some(&selection.id));
        let snapshot = selection.map(|selection| &selection.screen).or_else(|| {
            session
                .parser
                .callbacks()
                .pending
                .as_ref()
                .map(|(_, frame)| frame)
        });
        let screen = session.parser.screen();
        let (rows, cols) = snapshot.map_or_else(|| screen_size(screen), |frame| frame.size);
        let highlight = selection.or_else(|| {
            let (_, flash) = self.flash.as_ref()?;
            if id != Some(&flash.id) || flash.screen.size != (rows, cols) {
                return None;
            }
            // Never highlight unrelated text after a scroll or a repaint.
            for row in 0..rows {
                if let Some((start, end)) = flash.range(row) {
                    for col in start..end {
                        let current =
                            snapshot.map_or_else(|| screen.cell(row, col), |s| s.cell(row, col));
                        if current.map(|c| c.contents())
                            != flash.screen.cell(row, col).map(|c| c.contents())
                        {
                            return None;
                        }
                    }
                }
            }
            Some(flash)
        });
        let mut lines = Vec::with_capacity(rows as usize + usize::from(session.stopped.is_some()));
        for row in 0..rows {
            let mut spans: Vec<Span<'static>> = Vec::new();
            for col in 0..cols {
                let Some(cell) =
                    snapshot.map_or_else(|| screen.cell(row, col), |frame| frame.cell(row, col))
                else {
                    continue;
                };
                if cell.is_wide_continuation() {
                    continue;
                }
                let content = if cell.has_contents() {
                    cell.contents()
                } else {
                    " "
                };
                let mut style = Style::default()
                    .fg(map_color(cell.fgcolor()))
                    .bg(map_color(cell.bgcolor()));
                let mut modifiers = Modifier::empty();
                if cell.bold() {
                    modifiers |= Modifier::BOLD;
                }
                if cell.dim() {
                    modifiers |= Modifier::DIM;
                }
                if cell.italic() {
                    modifiers |= Modifier::ITALIC;
                }
                if cell.underline() {
                    modifiers |= Modifier::UNDERLINED;
                }
                if cell.inverse() {
                    modifiers |= Modifier::REVERSED;
                }
                style = style.add_modifier(modifiers);
                if highlight.is_some_and(|selection| {
                    selection.dragged
                        && selection
                            .range(row)
                            .is_some_and(|(start, end)| col >= start && col < end)
                }) {
                    style = if modifiers.contains(Modifier::REVERSED) {
                        style.remove_modifier(Modifier::REVERSED)
                    } else {
                        style.add_modifier(Modifier::REVERSED)
                    };
                }
                if let Some(last) = spans.last_mut().filter(|span| span.style == style) {
                    last.content.to_mut().push_str(content);
                } else {
                    spans.push(Span::styled(content.to_owned(), style));
                }
            }
            lines.push(Line::from(spans));
        }
        if let Some(status) = &session.stopped {
            lines.push(Line::from(status.clone()));
        }
        lines
    }
}

fn selection_viewport(parser: &Parser<CursorState>) -> Viewport {
    parser.callbacks().pending.as_ref().map_or_else(
        || Viewport::capture(parser.screen()),
        |(_, frame)| frame.clone(),
    )
}

fn screen_output(source: &vt100::Screen) -> String {
    let mut screen = source.clone();
    let (_, cols) = screen_size(&screen);
    screen.set_scrollback(usize::MAX);
    let history = screen.scrollback();
    let mut output = String::new();
    for offset in (1..=history).rev() {
        screen.set_scrollback(offset);
        output.push_str(&screen.rows(0, cols).next().unwrap_or_default());
        output.push('\n');
    }
    screen.set_scrollback(0);
    output.push_str(&screen.contents());
    output.push('\n');
    output
}

fn read_output(
    mut reader: Box<dyn Read + Send>,
    sender: mpsc::SyncSender<Vec<u8>>,
    ui: &thread::Thread,
) {
    let mut buffer = [0_u8; 8192];
    loop {
        match reader.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Ok(0) | Err(_) => break,
            Ok(count) => {
                if sender.send(buffer[..count].to_vec()).is_err() {
                    break;
                }
                ui.unpark();
            }
        }
    }
}

fn encode_mouse(
    mouse: MouseEvent,
    area: Rect,
    mode: vt100::MouseProtocolMode,
    encoding: vt100::MouseProtocolEncoding,
) -> Option<Vec<u8>> {
    use vt100::{MouseProtocolEncoding as Encoding, MouseProtocolMode as Mode};
    let inner = area.inner(ratatui::layout::Margin::new(1, 1));
    if mode == Mode::None || !inner.contains((mouse.column, mouse.row).into()) {
        return None;
    }
    let button_code = |button| -> u8 {
        match button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
        }
    };
    let mut button = match mouse.kind {
        MouseEventKind::Down(button) => button_code(button),
        MouseEventKind::Up(button) if mode != Mode::Press => button_code(button),
        MouseEventKind::Drag(button) if matches!(mode, Mode::ButtonMotion | Mode::AnyMotion) => {
            32 + button_code(button)
        }
        MouseEventKind::Moved if mode == Mode::AnyMotion => 35,
        MouseEventKind::ScrollUp => 64,
        MouseEventKind::ScrollDown => 65,
        MouseEventKind::ScrollLeft => 66,
        MouseEventKind::ScrollRight => 67,
        _ => return None,
    };
    if mouse.modifiers.contains(KeyModifiers::SHIFT) {
        button += 4;
    }
    if mouse.modifiers.contains(KeyModifiers::ALT) {
        button += 8;
    }
    if mouse.modifiers.contains(KeyModifiers::CONTROL) {
        button += 16;
    }
    let x = mouse.column - inner.x + 1;
    let y = mouse.row - inner.y + 1;
    let release = matches!(mouse.kind, MouseEventKind::Up(_));
    if encoding == Encoding::Sgr {
        Some(format!("\x1b[<{button};{x};{y}{}", if release { 'm' } else { 'M' }).into_bytes())
    } else {
        let button = if release { 3 + (button & 28) } else { button };
        let values = [u32::from(button + 32), u32::from(x) + 32, u32::from(y) + 32];
        let mut bytes = b"\x1b[M".to_vec();
        for value in values {
            if encoding == Encoding::Utf8 {
                let mut buffer = [0; 4];
                bytes.extend_from_slice(char::from_u32(value)?.encode_utf8(&mut buffer).as_bytes());
            } else {
                bytes.push(u8::try_from(value).ok()?);
            }
        }
        Some(bytes)
    }
}

fn encode_paste(text: &str, bracketed: bool) -> Vec<u8> {
    if bracketed {
        [
            b"\x1b[200~".as_slice(),
            text.as_bytes(),
            b"\x1b[201~".as_slice(),
        ]
        .concat()
    } else {
        text.as_bytes().to_vec()
    }
}

fn encode_key(key: KeyEvent, application_cursor: bool) -> Option<Vec<u8>> {
    let mut modifiers = key.modifiers;
    let code = if key.code == KeyCode::BackTab {
        modifiers.insert(KeyModifiers::SHIFT);
        KeyCode::Tab
    } else {
        key.code
    };
    let modifier_code = 1
        + u8::from(modifiers.contains(KeyModifiers::SHIFT))
        + 2 * u8::from(modifiers.contains(KeyModifiers::ALT))
        + 4 * u8::from(modifiers.contains(KeyModifiers::CONTROL))
        + 8 * u8::from(modifiers.contains(KeyModifiers::SUPER))
        + 16 * u8::from(modifiers.contains(KeyModifiers::HYPER))
        + 32 * u8::from(modifiers.contains(KeyModifiers::META));
    let csi_u = |code: u32| format!("\x1b[{code};{modifier_code}u").into_bytes();
    let navigation = match code {
        KeyCode::Up => Some('A'),
        KeyCode::Down => Some('B'),
        KeyCode::Right => Some('C'),
        KeyCode::Left => Some('D'),
        KeyCode::Home => Some('H'),
        KeyCode::End => Some('F'),
        _ => None,
    };
    if let Some(final_character) = navigation {
        return Some(if modifier_code > 1 {
            format!("\x1b[1;{modifier_code}{final_character}").into_bytes()
        } else if application_cursor {
            format!("\x1bO{final_character}").into_bytes()
        } else {
            format!("\x1b[{final_character}").into_bytes()
        });
    }
    let tilde_key = match code {
        KeyCode::Insert => Some(2),
        KeyCode::Delete => Some(3),
        KeyCode::PageUp => Some(5),
        KeyCode::PageDown => Some(6),
        KeyCode::F(5) => Some(15),
        KeyCode::F(6) => Some(17),
        KeyCode::F(7) => Some(18),
        KeyCode::F(8) => Some(19),
        KeyCode::F(9) => Some(20),
        KeyCode::F(10) => Some(21),
        KeyCode::F(11) => Some(23),
        KeyCode::F(12) => Some(24),
        _ => None,
    };
    if let Some(number) = tilde_key {
        return Some(if modifier_code > 1 {
            format!("\x1b[{number};{modifier_code}~").into_bytes()
        } else {
            format!("\x1b[{number}~").into_bytes()
        });
    }
    if let KeyCode::F(number @ 1..=4) = code {
        let final_character = char::from(b'P' + number - 1);
        return Some(if modifier_code > 1 {
            format!("\x1b[1;{modifier_code}{final_character}").into_bytes()
        } else {
            format!("\x1bO{final_character}").into_bytes()
        });
    }
    if code == KeyCode::Tab && modifiers == KeyModifiers::SHIFT {
        return Some(b"\x1b[Z".to_vec());
    }
    // Preserve distinctions such as Shift+Enter and Ctrl+Shift+letter with CSI-u.
    let extended = modifiers
        .intersects(KeyModifiers::SUPER | KeyModifiers::HYPER | KeyModifiers::META)
        || (modifiers.contains(KeyModifiers::SHIFT) && modifiers.contains(KeyModifiers::CONTROL));
    let mut bytes = match code {
        KeyCode::Char(character) if extended => {
            let character = if modifiers.contains(KeyModifiers::CONTROL) {
                crate::app::App::shortcut_character(character)
            } else {
                character
            };
            return Some(csi_u(u32::from(character)));
        }
        KeyCode::Char(character) if modifiers.contains(KeyModifiers::CONTROL) => {
            let character = crate::app::App::shortcut_character(character);
            let control = match character {
                'a'..='z' => character as u8 - b'a' + 1,
                ' ' | '@' | '2' => 0,
                '[' | '3' => 0x1b,
                '\\' | '4' => 0x1c,
                ']' | '5' => 0x1d,
                '^' | '6' => 0x1e,
                '_' | '/' | '7' => 0x1f,
                '8' => 0x7f,
                _ => return Some(csi_u(u32::from(character))),
            };
            vec![control]
        }
        KeyCode::Char(character) => {
            let mut encoded = [0; 4];
            character.encode_utf8(&mut encoded).as_bytes().to_vec()
        }
        KeyCode::Enter
            if modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::CONTROL) || extended =>
        {
            return Some(csi_u(13));
        }
        KeyCode::Enter => vec![b'\r'],
        KeyCode::Backspace
            if modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::CONTROL) || extended =>
        {
            return Some(csi_u(127));
        }
        KeyCode::Backspace => vec![0x7f],
        KeyCode::Tab
            if modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::CONTROL) || extended =>
        {
            return Some(csi_u(9));
        }
        KeyCode::Tab => vec![b'\t'],
        KeyCode::Esc
            if modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::CONTROL) || extended =>
        {
            return Some(csi_u(27));
        }
        KeyCode::Esc => vec![0x1b],
        _ => return None,
    };
    if modifiers.contains(KeyModifiers::ALT) {
        bytes.insert(0, 0x1b);
    }
    Some(bytes)
}

fn map_color(color: VtColor) -> Color {
    match color {
        VtColor::Default => Color::Reset,
        VtColor::Idx(index) => Color::Indexed(index),
        VtColor::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

impl Drop for PtyManager {
    fn drop(&mut self) {
        // Stop children before closing the PTY master; portable-pty
        // sends newline/EOT while dropping the master.
        terminate(
            self.sessions
                .values_mut()
                .filter(|session| session.stopped.is_none())
                .map(|session| &mut session.child)
                .collect(),
        );
        for (_, worker) in self.closing.drain() {
            let _ = worker.join();
        }
    }
}

fn signal_group(child: &(dyn Child + Send + Sync), signal: i32) {
    if let Some(pid) = child.process_id().and_then(|pid| i32::try_from(pid).ok()) {
        // The child is a session leader (portable-pty calls setsid), so its pid is
        // the process group id; this also reaches MCP servers and hooks it spawned.
        // SAFETY: kill(2) takes plain integers and has no memory-safety preconditions.
        unsafe {
            libc::kill(-pid, signal);
        }
    }
}

/// SIGTERM the whole group, wait briefly, then SIGKILL whatever is left.
fn terminate(mut children: Vec<&mut Box<dyn Child + Send + Sync>>) {
    for child in &children {
        signal_group(child.as_ref(), libc::SIGTERM);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    while !children.is_empty() && std::time::Instant::now() < deadline {
        children.retain_mut(|child| !matches!(child.try_wait(), Ok(Some(_)) | Err(_)));
        if !children.is_empty() {
            thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    for child in children {
        signal_group(child.as_ref(), libc::SIGKILL);
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(test)]
mod mouse_tests {
    use super::*;
    #[test]
    fn cursor_shape_follows_vt100_without_replaying_unknown_sequences() {
        let mut parser = Parser::new(dimension(3), dimension(12), 0);
        parser.process(b"\x1b[6 q");
        assert_eq!(cursor_style(parser.screen()), SetCursorStyle::SteadyBar);
        parser.process(b"\x1b[99 q");
        assert_eq!(cursor_style(parser.screen()), SetCursorStyle::SteadyBar);
        parser.process(b"\x1b[2 q");
        assert_eq!(cursor_style(parser.screen()), SetCursorStyle::SteadyBlock);
        parser.process(b"\x1b[0 q");
        assert_eq!(
            cursor_style(parser.screen()),
            SetCursorStyle::DefaultUserShape
        );
    }

    #[test]
    fn blocked_write_counts_towards_input_limit() {
        struct Blocked(SyncSender<()>, Receiver<()>);
        impl Write for Blocked {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.0.send(()).unwrap();
                self.1.recv().unwrap();
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (started, waiting) = mpsc::sync_channel(1);
        let (release, blocked) = mpsc::sync_channel(1);
        let writer = InputWriter::spawn(Box::new(Blocked(started, blocked)));
        let paste = vec![b'x'; 512 * 4096];
        writer.send(&paste).unwrap();
        waiting
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        let result = writer.send(&paste);
        release.send(()).unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::WouldBlock);
    }

    #[test]
    fn interrupted_read_keeps_streaming() {
        struct Stream(u8);
        impl Read for Stream {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.0 += 1;
                match self.0 {
                    1 => (&b"first "[..]).read(buf),
                    2 => Err(io::ErrorKind::Interrupted.into()),
                    3 => (&b"second"[..]).read(buf),
                    _ => Ok(0),
                }
            }
        }
        let (sender, output) = mpsc::sync_channel(4);
        read_output(Box::new(Stream(0)), sender, &thread::current());
        let mut parser = Parser::new(dimension(3), dimension(20), 0);
        for bytes in output {
            parser.process(&bytes);
        }
        assert_eq!(parser.screen().contents(), "first second");
    }

    #[test]
    fn terminal_queries_are_answered_and_input_queue_is_bounded() {
        let mut parser =
            Parser::new_with_callbacks(dimension(10), dimension(20), 0, CursorState::default());
        parser.process(b"ab\x1b[6n\x1b[5n\x1b[c\x1b[?u");
        assert_eq!(
            parser.callbacks().replies,
            b"\x1b[1;3R\x1b[0n\x1b[?62;22c".to_vec()
        );
        let (queue, receiver) = mpsc::sync_channel(1);
        let writer = InputWriter {
            queue,
            queued: Arc::default(),
        };
        let paste = encode_paste(&"x".repeat(4096), true);
        writer.send(&paste).unwrap();
        assert_eq!(receiver.try_recv().unwrap(), paste);
        writer.queued.store(512 * 4096 - 4096, Ordering::Relaxed);
        assert_eq!(
            writer.send(&paste).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert!(receiver.try_recv().is_err());
        assert!(writer.send(b"x").is_ok());
        assert_eq!(
            writer.send(b"y").unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }
    #[test]
    fn translated_mouse_coordinates_and_modes() {
        use vt100::{MouseProtocolEncoding as Encoding, MouseProtocolMode as Mode};
        let area = Rect::new(30, 5, 70, 20);
        let mouse = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 33,
            row: 8,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(
            encode_mouse(mouse, area, Mode::ButtonMotion, Encoding::Sgr).unwrap(),
            b"\x1b[<0;3;3M"
        );
        assert_eq!(
            encode_mouse(
                MouseEvent {
                    kind: MouseEventKind::Up(MouseButton::Left),
                    ..mouse
                },
                area,
                Mode::ButtonMotion,
                Encoding::Sgr
            )
            .unwrap(),
            b"\x1b[<0;3;3m"
        );
        assert!(encode_mouse(mouse, area, Mode::None, Encoding::Sgr).is_none());
        assert!(
            encode_mouse(
                MouseEvent {
                    column: 30,
                    ..mouse
                },
                area,
                Mode::ButtonMotion,
                Encoding::Sgr
            )
            .is_none()
        );
        assert!(
            encode_mouse(
                MouseEvent {
                    kind: MouseEventKind::Drag(MouseButton::Left),
                    ..mouse
                },
                area,
                Mode::PressRelease,
                Encoding::Sgr
            )
            .is_none()
        );
    }
}

#[cfg(test)]
mod keyboard_tests {
    use super::*;

    #[test]
    fn copy_joins_terminal_wraps_and_wrapped_prose() {
        let copy = |input: &str, row| {
            let mut parser =
                Parser::new_with_callbacks(dimension(5), dimension(20), 0, CursorState::default());
            parser.process(input.as_bytes());
            DragSelection {
                id: "chat".to_owned(),
                screen: selection_viewport(&parser),
                area: Rect::new(0, 0, 20, 5),
                start: (row, 19),
                end: (0, 0),
                dragged: true,
            }
            .text()
        };
        assert_eq!(
            copy(
                "  │ Проверяем код   \r\n  │ снова.\r\n  │\r\n  │ Новый абзац",
                3
            ),
            "Проверяем код снова.\n\nНовый абзац"
        );
        assert_eq!(
            copy("https://example.com/abc", 1),
            "https://example.com/abc"
        );
        assert_eq!(
            copy("Это текст из чата,\r\n  продолжение.\r\n\r\nНовый абзац", 3),
            "Это текст из чата, продолжение.\n\nНовый абзац"
        );
        assert_eq!(
            copy("    let x = some_var\r\n    next()", 1),
            "    let x = some_var\n    next()"
        );
    }

    #[test]
    fn copy_removes_quote_bars_but_keeps_table_cells_and_paragraphs() {
        let mut parser =
            Parser::new_with_callbacks(dimension(5), dimension(20), 0, CursorState::default());
        parser.process(
            "  │ Это текст из РФ\r\n  │ продолжение\r\n  │\r\n  ▎ Абзац\r\n│ A │ B │".as_bytes(),
        );
        let mut selection = DragSelection {
            id: "chat".to_owned(),
            screen: selection_viewport(&parser),
            area: Rect::new(0, 0, 20, 5),
            start: (0, 0),
            end: (4, 2),
            dragged: true,
        };
        assert_eq!(
            selection.text(),
            "Это текст из РФ продолжение\n\nАбзац\n│ A"
        );
        selection.start = (0, 8);
        selection.end = (1, 7);
        assert_eq!(selection.text(), "текст из РФ прод");
    }

    #[test]
    fn copy_reflows_claude_layout() {
        let copy = |width: u16, input: &str| {
            let mut parser = Parser::new_with_callbacks(
                dimension(12),
                dimension(width),
                0,
                CursorState::default(),
            );
            parser.process(input.replace('\n', "\r\n").as_bytes());
            DragSelection {
                id: "chat".to_owned(),
                screen: selection_viewport(&parser),
                area: Rect::new(0, 0, width, 12),
                start: (0, 0),
                end: (input.lines().count() as u16 - 1, width - 1),
                dragged: true,
            }
            .text()
        };
        // Continuations can start with capitals, digits, brackets, quotes, dashes or paths.
        assert_eq!(
            copy(
                40,
                "● Обычный абзац: проверка, где есть\n  Заглавные слова, а также ещё числа\n  42456, скобки и пояснения в тексте\n  (вот такие), кавычки в этом тексте\n  «ёлочки», а также пути до файлов\n  /home/user/file.rs и ещё слова тут -\n  - конец.\n\n  Новый абзац"
            ),
            "● Обычный абзац: проверка, где есть Заглавные слова, а также ещё числа 42456, скобки и пояснения в тексте (вот такие), кавычки в этом тексте «ёлочки», а также пути до файлов /home/user/file.rs и ещё слова тут - - конец.\n\n  Новый абзац"
        );
        // The message bullet and nested bars belong to the quote decoration.
        assert_eq!(
            copy(
                40,
                "● ▎ Ответ начинается с этой цитаты и\n  ▎ (продолжается) дальше.\n  ▎\n  ▎ ▎ Вложенная цитата, тоже длинная и\n  ▎ Продолжение.\n  ▎ - пункт первый, который переносится\n  ▎ дальше, до самого правого края, тут\n  ▎ - пункт второй"
            ),
            "Ответ начинается с этой цитаты и (продолжается) дальше.\n\nВложенная цитата, тоже длинная и Продолжение.\n- пункт первый, который переносится дальше, до самого правого края, тут\n- пункт второй"
        );
        assert_eq!(
            copy(40, "  ▎ ▎ Вложенная цитата, длинная и\n  ▎ далее."),
            "Вложенная цитата, длинная и далее."
        );
        // Items stay separate even when the previous one fills the row.
        assert_eq!(
            copy(
                40,
                "  - Пункт списка, который занял строку\n  - Второй пункт, который переносится\n    Дальше и заканчивается ровно у края\n  - Третий\n  1. Номерной пункт, который переносим\n     Дальше\n  2. Второй"
            ),
            "  - Пункт списка, который занял строку\n  - Второй пункт, который переносится Дальше и заканчивается ровно у края\n  - Третий\n  1. Номерной пункт, который переносим Дальше\n  2. Второй"
        );
        for kept in [
            "  let value = some_function(first_arg);\n  return value",
            "  if first_value and second_value or {\n  return value",
            "  name        size       modified_at_1\n  Cargo       12         yesterday",
            "  Короткая строка текста\n  Ещё одна строка",
            "────────────────────────────────────────\n❯ ввод",
        ] {
            assert_eq!(copy(40, kept), kept);
        }
    }

    #[test]
    fn mouse_selection_is_linewise_reversible_clamped_and_unicode_safe() {
        let mut parser =
            Parser::new_with_callbacks(dimension(3), dimension(12), 0, CursorState::default());
        parser.process("alpha\r\nbeta\r\n界яend".as_bytes());
        parser.process(b"\x1b[?2026h\x1b[2J\x1b[HHIDDEN");
        assert!(parser.screen().contents().contains("HIDDEN"));
        let mut selection = DragSelection {
            id: "chat".to_owned(),
            screen: selection_viewport(&parser),
            area: Rect::new(50, 10, 12, 3),
            start: (0, 2),
            end: (1, 1),
            dragged: true,
        };
        assert_eq!(selection.text(), "pha\nbe");
        std::mem::swap(&mut selection.start, &mut selection.end);
        assert_eq!(selection.text(), "pha\nbe");
        let mouse = MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 0,
            row: 100,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(selection.point(mouse), (2, 0));
        selection.start = (2, 1);
        selection.end = (2, 2);
        assert_eq!(selection.text(), "界я");
        selection.end = (2, 0);
        assert_eq!(selection.text(), "界");
    }

    #[test]
    fn output_snapshot_includes_scrollback_and_screen_without_ansi_or_mutation() {
        let mut parser = Parser::new(dimension(3), dimension(30), 2000);
        parser.process(b"\x1b[31mfirst\x1b[0m\r\nsecond\r\nthird\r\nfourth");
        parser.screen_mut().set_scrollback(1);
        let output = screen_output(parser.screen());
        assert_eq!(output, "first\nsecond\nthird\nfourth\n");
        assert_eq!(parser.screen().scrollback(), 1);
        assert!(!output.contains('\x1b'));
    }

    fn encoded(code: KeyCode, modifiers: KeyModifiers) -> Vec<u8> {
        encode_key(KeyEvent::new(code, modifiers), false).unwrap()
    }

    #[test]
    fn enter_variants_are_distinct() {
        assert_eq!(encoded(KeyCode::Enter, KeyModifiers::NONE), b"\r");
        assert_eq!(encoded(KeyCode::Enter, KeyModifiers::SHIFT), b"\x1b[13;2u");
        assert_eq!(
            encoded(KeyCode::Enter, KeyModifiers::CONTROL),
            b"\x1b[13;5u"
        );
        assert_eq!(
            encoded(KeyCode::Enter, KeyModifiers::CONTROL | KeyModifiers::SHIFT),
            b"\x1b[13;6u"
        );
        assert_eq!(encoded(KeyCode::Enter, KeyModifiers::ALT), b"\x1b\r");
    }

    #[test]
    fn navigation_and_editing_preserve_modifiers() {
        assert_eq!(encoded(KeyCode::Left, KeyModifiers::CONTROL), b"\x1b[1;5D");
        assert_eq!(
            encoded(KeyCode::Right, KeyModifiers::CONTROL | KeyModifiers::SHIFT),
            b"\x1b[1;6C"
        );
        assert_eq!(
            encoded(KeyCode::PageDown, KeyModifiers::SHIFT),
            b"\x1b[6;2~"
        );
        assert_eq!(
            encoded(KeyCode::Delete, KeyModifiers::CONTROL),
            b"\x1b[3;5~"
        );
        assert_eq!(
            encoded(KeyCode::Backspace, KeyModifiers::CONTROL),
            b"\x1b[127;5u"
        );
        assert_eq!(encoded(KeyCode::BackTab, KeyModifiers::NONE), b"\x1b[Z");
        assert_eq!(
            encoded(KeyCode::Tab, KeyModifiers::CONTROL | KeyModifiers::SHIFT),
            b"\x1b[9;6u"
        );
        assert_eq!(encoded(KeyCode::F(5), KeyModifiers::CONTROL), b"\x1b[15;5~");
        assert_eq!(
            encode_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE), true).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(
            encode_key(KeyEvent::new(KeyCode::Up, KeyModifiers::CONTROL), true).unwrap(),
            b"\x1b[1;5A"
        );
    }

    #[test]
    fn printable_and_control_keys_keep_their_semantics() {
        assert_eq!(
            encoded(KeyCode::Char('Ж'), KeyModifiers::SHIFT),
            "Ж".as_bytes()
        );
        assert_eq!(encoded(KeyCode::Char('c'), KeyModifiers::CONTROL), b"\x03");
        assert_eq!(encoded(KeyCode::Char('с'), KeyModifiers::CONTROL), b"\x03");
        assert_eq!(
            encoded(
                KeyCode::Char('J'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            ),
            b"\x1b[106;6u"
        );
        assert_eq!(encoded(KeyCode::Char('p'), KeyModifiers::ALT), b"\x1bp");
        assert_eq!(
            encoded(
                KeyCode::Char('x'),
                KeyModifiers::CONTROL | KeyModifiers::ALT
            ),
            b"\x1b\x18"
        );
        assert_eq!(encoded(KeyCode::Char(' '), KeyModifiers::CONTROL), b"\x00");
    }

    #[test]
    fn multiline_paste_retains_content_and_child_paste_mode() {
        let text = "line one\nстрока два\n";
        assert_eq!(encode_paste(text, false), text.as_bytes());
        assert_eq!(
            encode_paste(text, true),
            format!("\x1b[200~{text}\x1b[201~").as_bytes()
        );
    }
}

pub enum Launch<'a> {
    New,
    Codex(Option<&'a str>),
    Resume(&'a str),
    Flow(&'a str, Option<crate::flow::StateSource>, &'a str),
    /// A new Claude chat with a ready first message.
    Prompt(&'a str),
}
