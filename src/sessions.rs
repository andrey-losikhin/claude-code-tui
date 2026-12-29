use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub codex: Option<crate::codex::Snapshot>,
    pub id: String,
    pub project_path: PathBuf,
    pub history_path: Option<PathBuf>,
    pub title: String,
    pub custom_title: Option<String>,
    pub context: crate::flow::Context,
    /// The manual binding if there is one, otherwise `detected_flow`.
    pub flow: Option<String>,
    /// The task recognised from the history alone, restored on unbinding.
    pub detected_flow: Option<String>,
    pub git_branch: Option<String>,
    pub updated_at: SystemTime,
}

// A hand-edited config must not turn into a path outside the tasks folder.
pub(crate) fn binding<'a>(bindings: &'a HashMap<String, String>, id: &str) -> Option<&'a str> {
    bindings
        .get(id)
        .and_then(|slug| crate::flow::valid_slug(slug))
}

// Known before the file is read: a Codex rollout name ends with the thread id.
fn binding_key(path: &Path, codex: bool) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    if !codex {
        return Some(stem.to_owned());
    }
    let id = stem.get(stem.len().checked_sub(36)?..)?;
    Some(format!("codex-{id}"))
}

// Bytes before the cached offset that must be unchanged for a grown log to be continued.
const TAIL: usize = 64;

/// Parse state of one history file; `finish` turns it into a chat.
#[derive(Clone)]
enum LogParser {
    Claude(Box<ClaudeParser>),
    Codex(Box<crate::codex::Parser>),
}

impl LogParser {
    fn new(path: &Path, bound: Option<&str>, codex: bool) -> Self {
        if codex {
            Self::Codex(Box::new(crate::codex::Parser::new(path)))
        } else {
            Self::Claude(Box::new(ClaudeParser::new(path, bound.is_some())))
        }
    }

    fn line(&mut self, bytes: &[u8], start: u64) {
        match self {
            Self::Claude(parser) => parser.line(bytes, start),
            Self::Codex(parser) => parser.line(bytes, start),
        }
    }

    // Nothing appended to a rejected log can make it a chat.
    fn rejected(&self) -> bool {
        match self {
            Self::Claude(parser) => parser.rejected(),
            Self::Codex(parser) => parser.rejected(),
        }
    }

    fn finish(
        &self,
        path: &Path,
        project_hint: Option<&Path>,
        bound: Option<&str>,
        updated_at: SystemTime,
    ) -> Option<Session> {
        match self {
            Self::Claude(parser) => parser.finish(path, project_hint, bound, updated_at),
            Self::Codex(parser) => parser.finish(path, updated_at, bound),
        }
    }
}

struct CachedLog {
    len: u64,
    modified: SystemTime,
    // Device and inode: a file replaced under the same name is another log.
    file_id: (u64, u64),
    binding: Option<String>,
    // End of the last complete line, where reading resumes.
    offset: u64,
    tail: Vec<u8>,
    parser: LogParser,
    // `parser` plus the unterminated last line, which is read again once it grows.
    partial: Option<LogParser>,
}

impl CachedLog {
    fn matches(&self, metadata: &fs::Metadata, bound: Option<&str>) -> bool {
        self.file_id == (metadata.dev(), metadata.ino()) && self.binding.as_deref() == bound
    }

    // The project hint changes often and is not a part of the parse state.
    fn session(&self, path: &Path, hint: Option<&Path>) -> Option<Session> {
        self.partial.as_ref().unwrap_or(&self.parser).finish(
            path,
            hint,
            self.binding.as_deref(),
            self.modified,
        )
    }

    fn tail_matches(&self, file: &mut fs::File) -> bool {
        let mut found = vec![0; self.tail.len()];
        file.seek(SeekFrom::Start(self.offset - self.tail.len() as u64))
            .and_then(|_| file.read_exact(&mut found))
            .is_ok()
            && found == self.tail
    }

    // `len` bounds the read, so that bytes appended meanwhile are left for the next scan.
    fn read_to(&mut self, file: &mut fs::File, len: u64) -> io::Result<()> {
        self.partial = None;
        if self.parser.rejected() {
            return Ok(());
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut reader = io::BufReader::new(Read::take(file, len.saturating_sub(self.offset)));
        let mut line = Vec::new();
        loop {
            line.clear();
            if reader.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            #[cfg(test)]
            READ_BYTES.set(READ_BYTES.get() + line.len() as u64);
            let Some(body) = line.strip_suffix(b"\n") else {
                let mut partial = self.parser.clone();
                partial.line(&line, self.offset);
                self.partial = Some(partial);
                break;
            };
            self.parser.line(body, self.offset);
            self.offset += line.len() as u64;
            self.tail
                .extend_from_slice(&line[line.len().saturating_sub(TAIL)..]);
            let excess = self.tail.len().saturating_sub(TAIL);
            self.tail.drain(..excess);
            if self.parser.rejected() {
                break;
            }
        }
        Ok(())
    }
}

thread_local! {
    static HISTORY_CACHE: RefCell<HashMap<PathBuf, CachedLog>> = RefCell::new(HashMap::new());
}

#[cfg(test)]
thread_local! {
    static READ_BYTES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

type StageKey = (PathBuf, String);
type FileStamp = Option<(u64, SystemTime)>;
type CachedStage = ([FileStamp; 2], Option<String>);
thread_local! {
    static STAGE_CACHE: RefCell<HashMap<StageKey, CachedStage>> = RefCell::new(HashMap::new());
}

#[derive(Debug, Default, PartialEq)]
pub struct ScanResult {
    pub sessions: Vec<Session>,
    pub unreadable_files: usize,
    pub stages: HashMap<StageKey, String>,
}

// State files change without any new history, so they are stamped on every scan.
fn scan_stages(sessions: &[Session]) -> HashMap<StageKey, String> {
    let keys: HashSet<StageKey> = sessions
        .iter()
        .filter_map(|s| Some((s.project_path.clone(), s.flow.clone()?)))
        .collect();
    STAGE_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.retain(|key, _| keys.contains(key));
        keys.into_iter()
            .filter_map(|key| {
                let tasks = key.0.join(".docs/tasks");
                let stamps = [
                    tasks.join(&key.1).join("flow-state.md"),
                    tasks.join(format!("zc-{}", key.1)).join("state.md"),
                ]
                .map(|path| {
                    let meta = path.symlink_metadata().ok()?;
                    Some((meta.len(), meta.modified().ok()?))
                });
                let stage = match cache.get(&key) {
                    Some((cached, stage)) if *cached == stamps => stage.clone(),
                    _ => {
                        let stage = crate::flow::stage_label(&key.0, &key.1);
                        cache.insert(key.clone(), (stamps, stage.clone()));
                        stage
                    }
                };
                Some((key, stage?))
            })
            .collect()
    })
}

// History root, project hints and manual task bindings.
type ScanRequest = (PathBuf, HashMap<String, PathBuf>, HashMap<String, String>);

// Keep filesystem work and the history cache on one worker, away from rendering.
pub struct HistoryScanner {
    requests: std::sync::mpsc::SyncSender<ScanRequest>,
    results: std::sync::mpsc::Receiver<io::Result<ScanResult>>,
    pending: bool,
}

impl HistoryScanner {
    pub fn new() -> Self {
        Self::with_scan(|root, hints, bindings| {
            scan_both(root, hints, bindings, crate::codex::root().as_deref())
        })
    }

    fn with_scan(
        scan: impl Fn(
            &Path,
            &HashMap<String, PathBuf>,
            &HashMap<String, String>,
        ) -> io::Result<ScanResult>
        + Send
        + 'static,
    ) -> Self {
        let (requests, receiver) = std::sync::mpsc::sync_channel::<ScanRequest>(1);
        let (sender, results) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            while let Ok((root, hints, bindings)) = receiver.recv() {
                if sender.send(scan(&root, &hints, &bindings)).is_err() {
                    break;
                }
            }
        });
        Self {
            requests,
            results,
            pending: false,
        }
    }

    pub fn request(
        &mut self,
        root: PathBuf,
        hints: HashMap<String, PathBuf>,
        bindings: HashMap<String, String>,
    ) {
        if !self.pending && self.requests.try_send((root, hints, bindings)).is_ok() {
            self.pending = true;
        }
    }

    pub fn take_result(&mut self) -> Option<io::Result<ScanResult>> {
        let result = self.results.try_recv().ok()?;
        self.pending = false;
        Some(result)
    }
}

pub fn default_history_path() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".claude/projects"))
}

#[cfg(test)]
pub fn scan_history(root: &Path, hints: &HashMap<String, PathBuf>) -> io::Result<ScanResult> {
    scan_both(root, hints, &HashMap::new(), None)
}
pub(crate) fn scan_both(
    root: &Path,
    project_hints: &HashMap<String, PathBuf>,
    bindings: &HashMap<String, String>,
    codex: Option<&Path>,
) -> io::Result<ScanResult> {
    let mut result = ScanResult::default();
    if root.exists() {
        scan_directory(root, &mut result, project_hints, bindings, false);
    }
    if let Some(root) = codex.filter(|p| p.is_dir()) {
        let start = result.sessions.len();
        scan_directory(root, &mut result, project_hints, bindings, true);
        crate::codex::apply_titles(root, &mut result.sessions[start..]);
    }
    let mut unique_sessions = HashMap::new();
    for session in result.sessions.drain(..) {
        match unique_sessions.entry(session.id.clone()) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(session);
            }
            std::collections::hash_map::Entry::Occupied(mut entry)
                if session_is_newer(&session, entry.get()) =>
            {
                entry.insert(session);
            }
            std::collections::hash_map::Entry::Occupied(_) => {}
        }
    }
    result.sessions = unique_sessions.into_values().collect();
    result.sessions.sort_by(|left, right| {
        right
            .updated_at
            .cmp(&left.updated_at)
            .then_with(|| left.project_path.cmp(&right.project_path))
            .then_with(|| left.id.cmp(&right.id))
    });
    result.stages = scan_stages(&result.sessions);
    Ok(result)
}

fn session_is_newer(candidate: &Session, current: &Session) -> bool {
    candidate.updated_at > current.updated_at
        || (candidate.updated_at == current.updated_at
            && (candidate.project_path.as_os_str(), candidate.id.as_str())
                < (current.project_path.as_os_str(), current.id.as_str()))
}

fn scan_directory(
    directory: &Path,
    result: &mut ScanResult,
    project_hints: &HashMap<String, PathBuf>,
    bindings: &HashMap<String, String>,
    codex: bool,
) {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(_) => {
            result.unreadable_files += 1;
            return;
        }
    };

    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                result.unreadable_files += 1;
                continue;
            }
        };

        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => {
                result.unreadable_files += 1;
                continue;
            }
        };

        if file_type.is_dir() {
            if entry.file_name() != "subagents" {
                scan_directory(&path, result, project_hints, bindings, codex);
            }
            continue;
        }

        if !file_type.is_file() || path.extension().is_none_or(|ext| ext != "jsonl") {
            continue;
        }

        let hint = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|id| project_hints.get(id))
            .map(PathBuf::as_path);
        if codex && !entry.file_name().to_string_lossy().starts_with("rollout-") {
            continue;
        }
        let key = binding_key(&path, codex);
        let bound = key.as_deref().and_then(|key| binding(bindings, key));
        match read_source(&path, hint, bound, codex) {
            Ok(Some(session)) => result.sessions.push(session),
            Ok(None) => {}
            Err(_) => result.unreadable_files += 1,
        }
    }
}

fn flow_command(record: &serde_json::Value) -> Option<(&str, bool)> {
    if record.get("type")? != "user" || record["isSidechain"] == true || record["isMeta"] == true {
        return None;
    }
    let content = &record["message"]["content"];
    let text = content
        .as_str()
        .or_else(|| {
            let first = content.as_array()?.first()?;
            (first["type"] == "text").then(|| first["text"].as_str())?
        })?
        .trim();
    task_candidate(text)
}
// The flag is false for "/z-flow slug more text", a task only when it already exists.
pub(crate) fn task_candidate(text: &str) -> Option<(&str, bool)> {
    if let Some(slug) = task_command(text) {
        return Some((slug, true));
    }
    let slug = crate::flow::valid_slug(
        crate::flow::without_message(task_args(text)?)
            .split_whitespace()
            .next()?,
    )?;
    Some((slug, false))
}

/// Tasks named by commands, oldest first. Whether a task directory exists is asked
/// only when the chat is built, because it can appear without the history growing.
#[derive(Clone, Default)]
pub(crate) struct FlowCandidates(Vec<(String, bool)>);

impl FlowCandidates {
    pub(crate) fn add(&mut self, slug: &str, definite: bool) {
        if definite {
            self.0.clear();
        } else if self.0.last().is_some_and(|(last, _)| last == slug) {
            return;
        }
        self.0.push((slug.to_owned(), definite));
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    // A definite command drops everything before it, so it can only be the first one.
    pub(crate) fn is_definite(&self) -> bool {
        self.0.first().is_some_and(|(_, definite)| *definite)
    }

    pub(crate) fn resolve(&self, project: &Path, hints: &FlowHints) -> Option<String> {
        let tasks = project.join(".docs/tasks");
        self.0
            .iter()
            .rev()
            .find(|(slug, definite)| {
                *definite || tasks.join(slug).is_dir() || tasks.join(format!("zc-{slug}")).is_dir()
            })
            .map(|(slug, _)| slug.clone())
            .or_else(|| hints.clone().resolve(project))
    }
}
fn task_args(text: &str) -> Option<&str> {
    if let Some(rest) = text
        .strip_prefix("/z-flow ")
        .or_else(|| text.strip_prefix("$zc-flow "))
    {
        return Some(rest);
    }
    if let Some(rest) = text.strip_prefix("[$zc-flow](") {
        return Some(rest.split_once(')')?.1);
    }
    let rest = text
        .strip_prefix("<command-message>z-flow</command-message>")
        .unwrap_or(text)
        .trim_start();
    let (cmd, rest) = rest
        .strip_prefix("<command-name>")?
        .split_once("</command-name>")?;
    if !matches!(cmd, "z-flow" | "/z-flow") {
        return None;
    }
    Some(
        rest.trim_start()
            .strip_prefix("<command-args>")?
            .split_once("</command-args>")?
            .0,
    )
}
fn task_command(text: &str) -> Option<&str> {
    if let Some(rest) = text.strip_prefix("Продолжи задачу ") {
        let (slug, _) = rest.split_once(" по .docs/tasks/")?;
        return crate::flow::valid_slug(slug);
    }
    if let Some(rest) = text.strip_prefix(crate::flow::REVIEW_PROMPT) {
        let (slug, _) = rest.split_once(" по .docs/tasks/")?;
        return crate::flow::valid_slug(slug);
    }
    let tokens = crate::flow::without_message(task_args(text)?).split_whitespace();
    let slug = tokens
        .clone()
        .find_map(|t| t.strip_prefix("name:"))
        .or_else(|| {
            let mut positional = tokens.skip_while(|t| {
                t.starts_with("mode:")
                    || t.starts_with("auto:")
                    || t.starts_with("gates:")
                    || t.starts_with("plan:")
            });
            let first = positional.next()?;
            positional.all(|t| t.contains(':')).then_some(first)
        })?;
    crate::flow::valid_slug(slug)
}

#[derive(Clone, Default)]
pub(crate) struct FlowHints {
    slug: Option<String>,
    ambiguous: bool,
    pub(crate) edits: std::collections::HashSet<PathBuf>,
}

impl FlowHints {
    fn add(&mut self, slug: &str) {
        if let Some(previous) = &self.slug {
            self.ambiguous |= previous != slug;
        } else {
            self.slug = Some(slug.to_owned());
        }
    }

    fn observe(&mut self, record: &serde_json::Value) {
        if record["type"] != "assistant"
            || record["isSidechain"] == true
            || record["isMeta"] == true
        {
            return;
        }
        if let Some(slug) = crate::flow::handoff_slug(record) {
            self.add(slug);
        }
        let Some(blocks) = record["message"]["content"].as_array() else {
            return;
        };
        for block in blocks {
            if block["type"] == "tool_use"
                && block["name"] == "Bash"
                && let Some(command) = block["input"]["command"].as_str()
                && let Some((_, args)) = command.split_once("flow_tools.py state ")
                && let Some(task) = args.split_whitespace().next()
            {
                self.edits
                    .insert(task.trim_matches(['"', '\'']).trim_end_matches('/').into());
            }
            if block["type"] != "tool_use"
                || !matches!(block["name"].as_str(), Some("Write" | "Edit"))
            {
                continue;
            }
            let Some(file) = block["input"]["file_path"].as_str() else {
                continue;
            };
            let path = Path::new(file);
            if path.file_name().and_then(|f| f.to_str()) != Some("flow-state.md") {
                continue;
            }
            let Some(task) = path.parent() else { continue };
            self.edits.insert(task.to_owned());
        }
    }

    pub(crate) fn resolve(mut self, project: &Path) -> Option<String> {
        let tasks = project.join(".docs/tasks");
        for task in std::mem::take(&mut self.edits) {
            let task = project.join(task);
            if task.parent() == Some(tasks.as_path())
                && let Some(slug) = task
                    .file_name()
                    .and_then(|s| s.to_str())
                    .and_then(crate::flow::valid_slug)
            {
                self.add(slug);
            }
        }
        self.slug.filter(|_| !self.ambiguous)
    }
}

#[cfg(test)]
fn read_session(path: &Path, hint: Option<&Path>) -> io::Result<Option<Session>> {
    read_source(path, hint, None, false)
}
fn read_source(
    path: &Path,
    project_hint: Option<&Path>,
    bound: Option<&str>,
    codex: bool,
) -> io::Result<Option<Session>> {
    // Most logs do not change between scans, so they are not even opened.
    let stat = fs::symlink_metadata(path)?;
    let cached = HISTORY_CACHE.with(|cache| {
        let cache = cache.borrow();
        let log = cache.get(path).filter(|log| {
            log.matches(&stat, bound)
                && log.len == stat.len()
                && stat.modified().is_ok_and(|time| time == log.modified)
        })?;
        Some(log.session(path, project_hint))
    });
    if let Some(session) = cached {
        return Ok(session);
    }
    let mut file = fs::File::open(path)?;
    let metadata = file.metadata()?;
    let updated_at = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let len = metadata.len();
    let file_id = (metadata.dev(), metadata.ino());
    // Taken out of the cache, so that a failed read leaves no half-updated entry.
    let cached = HISTORY_CACHE
        .with(|cache| cache.borrow_mut().remove(path))
        .filter(|log| log.matches(&metadata, bound));
    let log = match cached {
        Some(log) if log.len == len && log.modified == updated_at => log,
        cached => {
            let mut log = cached
                .filter(|log| len > log.len && log.tail_matches(&mut file))
                .unwrap_or_else(|| CachedLog {
                    len: 0,
                    modified: updated_at,
                    file_id,
                    binding: bound.map(str::to_owned),
                    offset: 0,
                    tail: Vec::new(),
                    parser: LogParser::new(path, bound, codex),
                    partial: None,
                });
            log.read_to(&mut file, len)?;
            log.len = len;
            log.modified = updated_at;
            log
        }
    };
    let session = log.session(path, project_hint);
    HISTORY_CACHE.with(|cache| cache.borrow_mut().insert(path.to_owned(), log));
    Ok(session)
}

#[derive(Clone)]
struct ClaudeParser {
    id: String,
    bound: bool,
    project_path: Option<PathBuf>,
    title: Option<String>,
    custom_title: Option<String>,
    context: crate::flow::Context,
    // Task named by the handoff phrase in the latest response.
    handoff: Option<String>,
    flows: FlowCandidates,
    hints: FlowHints,
    git_branch: Option<String>,
}

impl ClaudeParser {
    fn new(path: &Path, bound: bool) -> Self {
        Self {
            id: path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
                .to_owned(),
            bound,
            project_path: None,
            title: None,
            custom_title: None,
            context: crate::flow::Context::default(),
            handoff: None,
            flows: FlowCandidates::default(),
            hints: FlowHints::default(),
            git_branch: None,
        }
    }

    fn rejected(&self) -> bool {
        crate::codex::is_codex(&self.id)
    }

    // Whether anything so far ties the chat to a task, which makes usage worth reading.
    fn tracked(&self) -> bool {
        self.bound
            || !self.flows.is_empty()
            || self.hints.slug.is_some()
            || !self.hints.edits.is_empty()
    }

    // Claude can write only /rename metadata before a first prompt, or place cwd
    // after large startup records. Read metadata throughout the file, not a header.
    fn line(&mut self, bytes: &[u8], start: u64) {
        let Ok(line) = std::str::from_utf8(bytes) else {
            return;
        };
        if !(self.tracked() && (line.contains("\"usage\"") || line.contains("\"user\"")))
            && !line.contains("flow-state.md")
            && !line.contains("flow_tools.py state ")
            && !line.contains("Продолжи задачу ")
            && !line.contains("z-flow")
            && !line.contains("zc-flow")
            && !line.contains("\"customTitle\"")
            && !line.contains("\"aiTitle\"")
            && !(self.project_path.is_none() && line.contains("\"cwd\""))
            && !(self.title.is_none() && line.contains("\"slug\""))
            && !(self.git_branch.is_none() && line.contains("\"gitBranch\""))
        {
            return;
        }
        let Ok(record) = serde_json::from_str::<serde_json::Value>(line) else {
            return;
        };
        if record
            .get("sessionId")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|record_id| record_id != self.id)
        {
            return;
        }
        let field = |key: &str| {
            record
                .get(key)
                .and_then(serde_json::Value::as_str)
                .filter(|value| !value.is_empty())
        };
        if self.project_path.is_none() {
            self.project_path = field("cwd").map(PathBuf::from);
        }
        if let Some((slug, definite)) = flow_command(&record) {
            self.flows.add(slug, definite);
        }
        if !self.flows.is_definite() {
            self.hints.observe(&record);
        }
        if self.tracked() {
            self.context.observe(&record, start, &mut self.handoff);
        }
        if let Some(value) = field("customTitle") {
            self.custom_title = Some(value.to_owned());
        }
        if let Some(value) = field("aiTitle") {
            self.title = Some(value.to_owned());
        } else if self.title.is_none() {
            self.title = field("slug").map(str::to_owned);
        }
        if self.git_branch.is_none() {
            self.git_branch = field("gitBranch").map(str::to_owned);
        }
    }

    fn finish(
        &self,
        path: &Path,
        project_hint: Option<&Path>,
        bound: Option<&str>,
        updated_at: SystemTime,
    ) -> Option<Session> {
        if self.rejected() {
            return None;
        }
        let project_path = self
            .project_path
            .clone()
            .or_else(|| project_hint.map(Path::to_path_buf))?;
        let flow = self.flows.resolve(&project_path, &self.hints);
        // A command naming a task that does not exist (yet) ties the chat to nothing.
        let tied = bound.is_some()
            || flow.is_some()
            || self.hints.slug.is_some()
            || !self.hints.edits.is_empty();
        let mut context = if tied {
            self.context
        } else {
            crate::flow::Context::default()
        };
        context.handoff = self
            .handoff
            .as_deref()
            .is_some_and(|slug| bound.or(flow.as_deref()) == Some(slug));
        Some(Session {
            codex: None,
            history_path: Some(path.to_path_buf()),
            title: self
                .custom_title
                .clone()
                .or_else(|| self.title.clone())
                .unwrap_or_else(|| self.id.clone()),
            id: self.id.clone(),
            project_path,
            custom_title: self.custom_title.clone(),
            context,
            flow: bound.map(str::to_owned).or_else(|| flow.clone()),
            detected_flow: flow,
            git_branch: self.git_branch.clone(),
            updated_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn flow_commands_only() {
        let parse = |text: &str| {
            flow_command(&serde_json::json!({"type":"user","message":{"content":text}}))
                .filter(|(_, definite)| *definite)
                .map(|(slug, _)| slug.to_owned())
        };
        assert_eq!(parse("<command-message>z-flow</command-message>\n<command-name>/z-flow</command-name>\n<command-args>mode:lite name:t42-x</command-args>").as_deref(), Some("t42-x"));
        assert_eq!(parse("/z-flow demo").as_deref(), Some("demo"));
        assert_eq!(parse("/z-flow demo future:1").as_deref(), Some("demo"));
        let message = crate::flow::with_message("/z-flow demo".into(), "правь name:other\nтут");
        assert_eq!(parse(&message).as_deref(), Some("demo"));
        assert_eq!(
            crate::flow::with_message("/z-flow demo".into(), " \n"),
            "/z-flow demo"
        );
        assert_eq!(
            parse("[$zc-flow](/skills/zc-flow/SKILL.md) demo").as_deref(),
            Some("demo")
        );
        for bad in [
            "/z-flow ../bad",
            "/z-flow do something",
            "try /z-flow demo",
            "/z-flow auto:safe",
        ] {
            assert_eq!(parse(bad), None);
        }
    }

    #[test]
    fn existing_task_before_free_text_and_flow_tools_state() {
        use serde_json::json;
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir_all(root.join(".docs/tasks/old")).unwrap();
        fs::create_dir_all(root.join(".docs/tasks/zc-new")).unwrap();
        for (text, slug) in [
            ("/z-flow old fix the rest", Some("old")),
            ("$zc-flow new fix the rest", Some("new")),
            ("$zc-flow other fix the rest", None),
        ] {
            let mut flows = FlowCandidates::default();
            let (name, definite) = task_candidate(text).unwrap();
            flows.add(name, definite);
            assert_eq!(flows.resolve(&root, &FlowHints::default()).as_deref(), slug);
        }
        let path = root.join("chat.jsonl");
        let tool = json!({"type":"assistant","cwd":root,"message":{"content":[{
            "type":"tool_use","name":"Bash",
            "input":{"command":"python3 ~/x/flow_tools.py state .docs/tasks/old 3 done"}}]}});
        fs::write(&path, format!("{tool}\n")).unwrap();
        let session = read_session(&path, None).unwrap().unwrap();
        assert_eq!(session.flow.as_deref(), Some("old"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn late_project_overrides_hint_and_quoted_handoffs() {
        use serde_json::json;
        let path = std::env::temp_dir().join(format!("{}.jsonl", uuid::Uuid::new_v4()));
        let mut file = fs::File::create(&path).unwrap();
        for project in ["old", "actual"] {
            writeln!(file,"{}",json!({"type":"assistant","message":{"content":[{
                "type":"tool_use","name":"Edit","input":{"file_path":format!("/{project}/.docs/tasks/{project}/flow-state.md")}
            }]}})).unwrap();
        }
        for (prefix, meta) in [("> ", false), ("", true)] {
            writeln!(file,"{}",json!({"type":"assistant","isMeta":meta,"message":{"content":
                format!("{prefix}Состояние сохранено. Продолжение в новом диалоге: `/z-flow other`")
            }})).unwrap();
        }
        writeln!(file, "{}", json!({"cwd":"/actual"})).unwrap();
        let session = read_session(&path, Some(Path::new("/old")))
            .unwrap()
            .unwrap();
        assert_eq!(session.flow.as_deref(), Some("actual"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn infer_only_unambiguous_project_flows() {
        use serde_json::json;
        let path = std::env::temp_dir().join(format!("{}.jsonl", uuid::Uuid::new_v4()));
        let mut file = fs::File::create(&path).unwrap();
        let read = || read_session(&path, None).unwrap().unwrap().flow;
        let tool = |name: &str, project: &str, slug: &str, side: bool| {
            json!({
                "type":"assistant","cwd":"/db","isSidechain":side,
                "message":{"content":[{"type":"tool_use","name":name,
                    "input":{"file_path":format!("/{project}/.docs/tasks/{slug}/flow-state.md")}}]}
            })
        };
        for record in [
            tool("Read", "db", "other", false),
            tool("Write", "elsewhere", "other", false),
            tool("Edit", "db", "other", true),
            tool("Edit", "db", "bad slug", false),
            json!({"type":"assistant","aiTitle":"DBDeck 2","message":{"content":"try /z-flow other"}}),
        ] {
            writeln!(file, "{record}").unwrap();
        }
        assert_eq!(read(), None);
        writeln!(file, "{}", tool("Write", "db", "connection-tree", false)).unwrap();
        writeln!(file, "{}", tool("Edit", "db", "connection-tree", false)).unwrap();
        assert_eq!(read().as_deref(), Some("connection-tree"));
        writeln!(file, "{}", tool("Edit", "db", "another", false)).unwrap();
        assert_eq!(read(), None);
        writeln!(
            file,
            "{}",
            json!({"type":"user","message":{"content":"/z-flow mode:lite real"}})
        )
        .unwrap();
        assert_eq!(read().as_deref(), Some("real"));
        fs::remove_file(path).unwrap();
    }

    struct Logs {
        claude: PathBuf,
        codex: PathBuf,
    }

    impl Logs {
        // Scans with this thread's warm cache and compares with a cold one on a new
        // thread. Also returns how many history bytes the warm scan has read.
        fn check(&self, bindings: &HashMap<String, String>, step: &str) -> (ScanResult, u64) {
            let scan =
                || scan_both(&self.claude, &HashMap::new(), bindings, Some(&self.codex)).unwrap();
            let before = READ_BYTES.get();
            let warm = scan();
            let read = READ_BYTES.get() - before;
            let full = std::thread::scope(|threads| threads.spawn(scan).join().unwrap());
            assert_eq!(
                format!("{:?}", warm.sessions),
                format!("{:?}", full.sessions),
                "{step}"
            );
            assert_eq!(warm.stages, full.stages, "{step}");
            assert_eq!(warm.unreadable_files, full.unreadable_files, "{step}");
            (warm, read)
        }
    }

    fn row(value: serde_json::Value) -> String {
        format!("{value}\n")
    }

    fn append(path: &Path, bytes: &[u8]) {
        let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
        file.write_all(bytes).unwrap();
    }

    fn size(path: &Path) -> u64 {
        fs::metadata(path).unwrap().len()
    }

    fn chat<'a>(result: &'a ScanResult, id: &str) -> Option<&'a Session> {
        result.sessions.iter().find(|session| session.id == id)
    }

    #[test]
    fn incremental_scan_matches_full_after_append() {
        use serde_json::json;
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let logs = Logs {
            claude: root.join("claude"),
            codex: root.join("codex/sessions"),
        };
        let project = root.join("project");
        let task = project.join(".docs/tasks/later");
        for dir in [&logs.claude, &logs.codex, &project] {
            fs::create_dir_all(dir).unwrap();
        }
        let [main_id, sub_id, late_id] = [(); 3].map(|()| uuid::Uuid::new_v4().to_string());
        let rollout = |id: &str| logs.codex.join(format!("rollout-date-{id}.jsonl"));
        let codex_id = format!("codex-{main_id}");
        let none = HashMap::new();

        let claude_log = logs.claude.join("chat.jsonl");
        let command = row(json!({"type":"user","sessionId":"chat","cwd":project,
            "message":{"content":"/z-flow later fix it"}}));
        let usage = row(json!({"type":"assistant","sessionId":"chat",
            "message":{"usage":{"input_tokens":1000},"content":"ok"}}));
        fs::write(&claude_log, format!("{command}{usage}")).unwrap();
        let codex_log = rollout(&main_id);
        fs::write(
            &codex_log,
            [
                row(json!({"type":"session_meta","payload":{"id":main_id,"cwd":project}})),
                row(json!({"type":"event_msg",
                    "payload":{"type":"user_message","message":"$zc-flow later"}})),
                row(json!({"type":"event_msg","payload":{"type":"token_count",
                    "info":{"last_token_usage":{"input_tokens":500}}}})),
            ]
            .concat(),
        )
        .unwrap();

        let (result, read) = logs.check(&none, "first scan");
        assert_eq!(read, size(&claude_log) + size(&codex_log));
        assert_eq!(chat(&result, "chat").unwrap().flow, None);
        assert_eq!(logs.check(&none, "unchanged").1, 0);

        fs::create_dir_all(&task).unwrap();
        fs::write(task.join("flow-state.md"), "Stage: 3 Разработка").unwrap();
        let (result, read) = logs.check(&none, "task created");
        assert_eq!(read, 0);
        let session = chat(&result, "chat").unwrap();
        assert_eq!(session.flow.as_deref(), Some("later"));
        assert_eq!(session.context.tokens, 1000);
        assert_eq!(result.stages.len(), 1);

        fs::remove_dir_all(&task).unwrap();
        let (result, read) = logs.check(&none, "task removed");
        assert_eq!(read, 0);
        assert_eq!(chat(&result, "chat").unwrap().flow, None);
        fs::create_dir_all(&task).unwrap();

        let handoff = row(json!({"type":"assistant","sessionId":"chat","message":{
            "usage":{"input_tokens":2000},
            "content":"Состояние сохранено. Продолжение в новом диалоге: `/z-flow later`"}}));
        append(&claude_log, handoff.as_bytes());
        let (result, read) = logs.check(&none, "full line");
        assert_eq!(read, handoff.len() as u64);
        assert!(chat(&result, "chat").unwrap().context.handoff);

        let claude_line = row(json!({"type":"assistant","sessionId":"chat",
            "message":{"usage":{"input_tokens":3000},"content":"готово я"}}));
        let codex_line = row(json!({"type":"event_msg","payload":{"type":"agent_message",
            "message":"Состояние сохранено. Продолжение в новом диалоге: `$zc-flow later`"}}));
        // One byte into the two bytes of a Cyrillic letter.
        let claude_cut = claude_line.find('я').unwrap() + 1;
        let codex_cut = codex_line.find('я').unwrap() + 1;
        let (claude_start, codex_start) = (size(&claude_log), size(&codex_log));
        append(&claude_log, &claude_line.as_bytes()[..claude_cut]);
        append(&codex_log, &codex_line.as_bytes()[..codex_cut]);
        let (result, read) = logs.check(&none, "half line");
        assert_eq!(read, (claude_cut + codex_cut) as u64);
        assert_eq!(chat(&result, "chat").unwrap().context.tokens, 2000);
        assert!(!chat(&result, &codex_id).unwrap().context.handoff);

        append(&claude_log, &claude_line.as_bytes()[claude_cut..]);
        append(&codex_log, &codex_line.as_bytes()[codex_cut..]);
        let (result, read) = logs.check(&none, "rest of the line");
        assert_eq!(read, (claude_line.len() + codex_line.len()) as u64);
        let session = chat(&result, "chat").unwrap();
        assert_eq!(session.context.tokens, 3000);
        assert_eq!(session.context.response_start, claude_start);
        let session = chat(&result, &codex_id).unwrap();
        assert!(session.context.handoff);
        assert_eq!(session.context.response_start, codex_start);
        assert_eq!(session.context.tokens, 500);

        let bindings = HashMap::from([
            ("chat".to_owned(), "other".to_owned()),
            (codex_id.clone(), "other".to_owned()),
        ]);
        let (result, read) = logs.check(&bindings, "bound");
        assert_eq!(read, size(&claude_log) + size(&codex_log));
        for id in ["chat", codex_id.as_str()] {
            let session = chat(&result, id).unwrap();
            assert_eq!(session.flow.as_deref(), Some("other"));
            assert_eq!(session.detected_flow.as_deref(), Some("later"));
        }
        let (result, read) = logs.check(&none, "unbound");
        assert_eq!(read, size(&claude_log) + size(&codex_log));
        assert_eq!(
            chat(&result, "chat").unwrap().flow.as_deref(),
            Some("later")
        );

        let sub_log = rollout(&sub_id);
        let meta = row(json!({"type":"session_meta",
            "payload":{"id":sub_id,"cwd":project,"source":{"subagent":{}}}}));
        fs::write(&sub_log, &meta).unwrap();
        let sub_chat = format!("codex-{sub_id}");
        let (result, read) = logs.check(&none, "subagent appeared");
        assert_eq!(read, meta.len() as u64);
        assert!(chat(&result, &sub_chat).is_none());
        let message = row(json!({"type":"event_msg",
            "payload":{"type":"user_message","message":"work"}}));
        append(&sub_log, message.as_bytes());
        let (result, read) = logs.check(&none, "subagent grew");
        assert_eq!(read, 0);
        assert!(chat(&result, &sub_chat).is_none());

        let late_log = logs.claude.join("late.jsonl");
        fs::write(
            &late_log,
            row(json!({"type":"custom-title","sessionId":"late","customTitle":"Без папки"})),
        )
        .unwrap();
        let late_rollout = rollout(&late_id);
        fs::write(
            &late_rollout,
            row(json!({"type":"turn_context","payload":{"model":"m"}})),
        )
        .unwrap();
        let late_chat = format!("codex-{late_id}");
        let (result, _) = logs.check(&none, "no cwd");
        assert!(chat(&result, "late").is_none());
        assert!(chat(&result, &late_chat).is_none());
        append(
            &late_log,
            row(json!({"sessionId":"late","cwd":project})).as_bytes(),
        );
        append(
            &late_rollout,
            row(json!({"type":"session_meta","payload":{"id":late_id,"cwd":project}})).as_bytes(),
        );
        let (result, _) = logs.check(&none, "cwd appended");
        assert_eq!(chat(&result, "late").unwrap().title, "Без папки");
        assert!(chat(&result, &late_chat).is_some());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn incremental_scan_rereads_replaced_or_truncated_log() {
        use serde_json::json;
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let logs = Logs {
            claude: root.join("claude"),
            codex: root.join("missing"),
        };
        fs::create_dir_all(&logs.claude).unwrap();
        let path = logs.claude.join("chat.jsonl");
        // The marker is in every line, so a rewrite also changes the cached tail.
        let log = |marker: &str, filler: usize| {
            let title = row(json!({"sessionId":"chat","cwd":"/project","customTitle":marker}));
            let other = row(json!({"sessionId":"chat","type":"attachment",
                "text":marker.repeat(8)}));
            title + &other.repeat(filler)
        };
        let replace = |text: &str, modified: Option<SystemTime>| {
            let next = root.join("next");
            fs::write(&next, text).unwrap();
            if let Some(modified) = modified {
                let file = fs::File::options().write(true).open(&next).unwrap();
                file.set_modified(modified).unwrap();
            }
            fs::rename(next, &path).unwrap();
        };
        let none = HashMap::new();
        let check = |marker: &str, step: &str| {
            let (result, read) = logs.check(&none, step);
            assert_eq!(read, size(&path), "{step}");
            assert_eq!(result.sessions.len(), 1, "{step}");
            assert_eq!(result.sessions[0].title, marker, "{step}");
            let text = format!("{:?}", result.sessions);
            assert_eq!(text.matches("marker-").count(), 2, "{step}: {text}");
        };

        fs::write(&path, log("marker-0", 3)).unwrap();
        check("marker-0", "warm up");
        fs::write(&path, log("marker-1", 0)).unwrap();
        check("marker-1", "truncated");
        replace(&log("marker-2", 5), None);
        check("marker-2", "replaced by a longer file");
        fs::write(&path, log("marker-3", 8)).unwrap();
        check("marker-3", "tail rewritten in place");
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        replace(&log("marker-4", 8), Some(modified));
        check("marker-4", "replaced with the same length and time");

        fs::write(&path, "").unwrap();
        let (result, read) = logs.check(&none, "emptied");
        assert_eq!(read, 0);
        assert!(result.sessions.is_empty());
        // Shorter than the tail that is compared on the next growth.
        append(&path, b"{\"cwd\":\"/p\"}\n");
        let (result, _) = logs.check(&none, "short");
        assert_eq!(result.sessions[0].project_path, Path::new("/p"));
        let title = row(json!({"sessionId":"chat","customTitle":"after short"}));
        append(&path, title.as_bytes());
        let (result, read) = logs.check(&none, "grown from short");
        assert_eq!(read, title.len() as u64);
        assert_eq!(result.sessions[0].title, "after short");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn background_scan_does_not_block_or_queue_duplicate_work() {
        let (started, ready) = std::sync::mpsc::channel();
        let (release, blocked) = std::sync::mpsc::channel();
        let mut scanner = HistoryScanner::with_scan(move |_, _, _| {
            started.send(()).unwrap();
            blocked.recv().unwrap();
            Ok(ScanResult::default())
        });
        scanner.request(PathBuf::from("/synthetic"), HashMap::new(), HashMap::new());
        ready
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        scanner.request(PathBuf::from("/duplicate"), HashMap::new(), HashMap::new());
        assert!(scanner.take_result().is_none());
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            if let Some(result) = scanner.take_result() {
                assert!(result.unwrap().sessions.is_empty());
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(ready.try_recv().is_err());
    }

    #[test]
    fn new_project_hint_does_not_reread_the_log() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("chat.jsonl"),
            row(serde_json::json!({"sessionId":"chat","customTitle":"T"})),
        )
        .unwrap();
        assert!(
            scan_history(&root, &HashMap::new())
                .unwrap()
                .sessions
                .is_empty()
        );
        READ_BYTES.set(0);
        for project in ["/first", "/second"] {
            let hints = HashMap::from([("chat".to_owned(), PathBuf::from(project))]);
            let result = scan_history(&root, &hints).unwrap();
            assert_eq!(result.sessions[0].project_path, Path::new(project));
        }
        assert_eq!(READ_BYTES.get(), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn title_only_history_uses_known_project_and_cache_checks_hint() {
        let root = std::env::temp_dir().join(format!("claude-new-title-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("chat.jsonl");
        fs::write(&path, serde_json::json!({"type":"custom-title","sessionId":"chat","customTitle":"Named before prompt"}).to_string()).unwrap();
        assert!(read_session(&path, None).unwrap().is_none());
        let session = read_session(&path, Some(Path::new("/chosen/project")))
            .unwrap()
            .unwrap();
        assert_eq!(session.project_path, Path::new("/chosen/project"));
        assert_eq!(session.title, "Named before prompt");
        assert!(read_session(&path, None).unwrap().is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cwd_after_startup_records_is_read_and_beats_project_hint() {
        let root = std::env::temp_dir().join(format!("claude-late-cwd-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("chat.jsonl");
        let mut file = fs::File::create(&path).unwrap();
        for _ in 0..40 {
            writeln!(
                file,
                "{}",
                serde_json::json!({"type":"attachment","text":"x".repeat(2048)})
            )
            .unwrap();
        }
        writeln!(
            file,
            "{}",
            serde_json::json!({"type":"user","sessionId":"chat","cwd":"/actual/project"})
        )
        .unwrap();
        writeln!(file, "{}", serde_json::json!({"type":"custom-title","sessionId":"chat","customTitle":"Late project"})).unwrap();
        let session = read_session(&path, Some(Path::new("/fallback/project")))
            .unwrap()
            .unwrap();
        assert_eq!(session.project_path, Path::new("/actual/project"));
        assert_eq!(session.title, "Late project");
        drop(file);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn native_rename_reads_latest_title_after_large_messages_and_invalidates_cache() {
        let root = std::env::temp_dir().join(format!("claude-title-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("chat.jsonl");
        let mut file = fs::File::create(&path).unwrap();
        writeln!(
            file,
            "{}",
            serde_json::json!({"sessionId":"chat","cwd":"/project","aiTitle":"Generated"})
        )
        .unwrap();
        for _ in 0..40 {
            writeln!(
                file,
                "{}",
                serde_json::json!({"type":"assistant","message":"x".repeat(2048)})
            )
            .unwrap();
        }
        writeln!(
            file,
            "{}",
            serde_json::json!({"type":"custom-title","sessionId":"chat","customTitle":"111"})
        )
        .unwrap();
        assert_eq!(read_session(&path, None).unwrap().unwrap().title, "111");
        assert_eq!(read_session(&path, None).unwrap().unwrap().title, "111");
        writeln!(
            file,
            "{}",
            serde_json::json!({"type":"custom-title","sessionId":"chat","customTitle":"1111"})
        )
        .unwrap();
        writeln!(
            file,
            "{}",
            serde_json::json!({"type":"ai-title","sessionId":"chat","aiTitle":"Later generated"})
        )
        .unwrap();
        writeln!(
            file,
            "{}",
            serde_json::json!({"type":"custom-title","sessionId":"other","customTitle":"Wrong"})
        )
        .unwrap();
        write!(file, "{{\"customTitle\":").unwrap();
        let session = read_session(&path, None).unwrap().unwrap();
        assert_eq!(session.title, "1111");
        assert_eq!(session.custom_title.as_deref(), Some("1111"));
        drop(file);
        fs::remove_dir_all(root).unwrap();
    }
}
