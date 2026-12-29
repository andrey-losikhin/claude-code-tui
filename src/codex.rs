use crate::{
    events::Usage,
    sessions::{FlowCandidates, FlowHints, Session, task_candidate},
};
use serde_json::Value;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};

pub fn root() -> Option<PathBuf> {
    let home = std::env::var_os("CODEX_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".codex")))?;
    home.is_absolute().then(|| home.join("sessions"))
}
// Desktop creates a separate working directory for each scratch chat.
pub fn scratch_chat(path: &Path) -> Option<(&str, u32)> {
    let day = path.parent()?;
    if day.parent()?.ends_with("Documents/Codex") {
        let date = day.file_name()?.to_str()?;
        if date.len() != 10
            || !date.bytes().enumerate().all(|(i, b)| match i {
                4 | 7 => b == b'-',
                _ => b.is_ascii_digit(),
            })
        {
            return None;
        }
        let name = path.file_name()?.to_str()?;
        let number = match name {
            "new-chat" => 1,
            _ => name.strip_prefix("new-chat-")?.parse().ok()?,
        };
        return Some((date, number));
    }
    None
}

pub fn native(id: &str) -> Option<&str> {
    let raw = id.strip_prefix("codex-")?;
    (uuid::Uuid::parse_str(raw).ok()?.to_string() == raw).then_some(raw)
}
pub fn is_codex(id: &str) -> bool {
    native(id).is_some() || id.starts_with("pending-codex-")
}
pub fn agent_icons() -> bool {
    std::env::var_os("CCT_AGENT_ICONS").is_some_and(|v| v == "1")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub usage: Usage,
    // When Codex reported the limits; the file time also moves on unrelated records.
    pub limits_at: Option<u64>,
    pub agents: std::collections::BTreeMap<String, String>,
    pub window: Option<u64>,
    pub event: Option<(&'static str, u64)>,
    /// Start of a chat opened in the Codex terminal interface.
    pub started: Option<u64>,
    /// Digest of the first user message.
    pub prompt: Option<u64>,
}

pub fn prompt_digest(text: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    text.trim().hash(&mut hasher);
    hasher.finish()
}

pub fn message(v: &Value) -> Option<String> {
    let p = &v["payload"];
    if v["type"] != "event_msg" {
        return None;
    }
    match event_kind(p)? {
        "user_message" | "agent_message" => {}
        _ => return None,
    }
    if let Some(text) = p["message"].as_str() {
        return Some(text.to_owned());
    }
    let text = p["item"]["content"]
        .as_array()?
        .iter()
        .filter_map(|part| part["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    (!text.is_empty()).then_some(text)
}

// Codex 0.177+ wraps messages in item_completed instead of dedicated events.
pub(crate) fn event_kind(p: &Value) -> Option<&str> {
    let kind = p["type"].as_str()?;
    if kind != "item_completed" {
        return Some(kind);
    }
    match p["item"]["type"].as_str()? {
        "UserMessage" => Some("user_message"),
        "AgentMessage" => Some("agent_message"),
        "SubAgentActivity" => Some("subagent_activity"),
        _ => None,
    }
}

// Shell writes are the only trace of a task created from free text.
fn written_states<'a>(input: &'a str, project: &'a Path) -> impl Iterator<Item = PathBuf> + 'a {
    let script = input.contains("write_text(")
        || input.contains("*** Update File: ")
        || input.contains("*** Add File: ");
    input
        .match_indices("state.md")
        .filter_map(move |(end, name)| {
            let end = end + name.len();
            let start = input[..end]
                .char_indices()
                .rfind(|(_, c)| c.is_whitespace() || "'\"`()=>".contains(*c))
                .map_or(0, |(i, c)| i + c.len_utf8());
            if !script && !input[..start].trim_end().ends_with('>') {
                return None;
            }
            let path = project.join(&input[start..end]);
            if !matches!(path.file_name()?.to_str()?, "state.md" | "flow-state.md") {
                return None;
            }
            let task = path.parent()?;
            let slug = task.file_name()?.to_str()?;
            Some(task.with_file_name(slug.strip_prefix("zc-").unwrap_or(slug)))
        })
}
fn label(v: &Value) -> Option<String> {
    Some(
        v.as_str()?
            .chars()
            .filter(|c| !c.is_control())
            .take(96)
            .collect(),
    )
    .filter(|s: &String| !s.is_empty())
}
fn chat_title(text: &str) -> Option<String> {
    let text = text.trim();
    if text.starts_with('<') || text.starts_with("# AGENTS.md instructions") {
        return None;
    }
    let text = text
        .split_once("## My request:")
        .map_or(text, |(_, request)| request.trim());
    let title: String = text
        .lines()
        .next()?
        .chars()
        .filter(|c| !c.is_control())
        .take(96)
        .collect();
    (!title.is_empty()).then_some(title)
}

// The index can be renamed independently of the cached rollout.
pub fn apply_titles(root: &Path, sessions: &mut [Session]) {
    let Some(home) = root.parent() else { return };
    let Ok(file) = std::fs::File::open(home.join("session_index.jsonl")) else {
        return;
    };
    let mut titles = std::collections::HashMap::new();
    for line in io::BufReader::new(file).lines().map_while(Result::ok) {
        let Ok(row) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(id) = row["id"].as_str()
            && let Some(name) = label(&row["thread_name"]).filter(|s| !s.trim().is_empty())
        {
            titles.insert(id.to_owned(), name);
        }
    }
    for session in sessions {
        if let Some(name) = native(&session.id).and_then(|id| titles.get(id)) {
            session.title.clone_from(name);
        }
    }
}

// RFC 3339 in UTC, the only form Codex writes.
fn unix_time(text: &str) -> Option<u64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let mut parts = date.split('-').chain(time.split('.').next()?.split(':'));
    let mut next = || parts.next()?.parse::<libc::c_int>().ok();
    // SAFETY: tm is plain data and all zeroes is a valid value.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = next()?.checked_sub(1900)?;
    tm.tm_mon = next()?.checked_sub(1)?;
    tm.tm_mday = next()?;
    tm.tm_hour = next()?;
    tm.tm_min = next()?;
    tm.tm_sec = next()?;
    // SAFETY: timegm only reads and normalizes our private tm.
    u64::try_from(unsafe { libc::timegm(&mut tm) }).ok()
}

fn observe_usage(usage: &mut Usage, p: &Value, context: &mut crate::flow::Context) {
    let info = &p["info"];
    if let Some(tokens) = info["last_token_usage"]["input_tokens"].as_u64() {
        context.tokens = tokens;
        usage.percentages[0] = info["model_context_window"]
            .as_u64()
            .filter(|n| *n > 0)
            .map(|n| (tokens.saturating_mul(100) / n).min(100) as u8);
    }
    for key in ["primary", "secondary"] {
        let w = &p["rate_limits"][key];
        let i = match w["window_minutes"].as_u64() {
            Some(300) => 1,
            Some(10080) => 2,
            _ => continue,
        };
        usage.percentages[i] = w["used_percent"]
            .as_f64()
            .map(|n| n.round().clamp(0., 100.) as u8);
        usage.resets_at[i - 1] = w["resets_at"].as_u64();
        usage.resets[i - 1] = usage.resets_at[i - 1].and_then(crate::events::local_reset);
    }
}
// Slugs a response offers to continue in a new chat; matched against the task later.
fn handoff_slugs(text: &str) -> Vec<String> {
    if let Some(slug) = text
        .strip_prefix("Состояние сохранено. Продолжение в новом диалоге: `$zc-flow ")
        .and_then(|rest| rest.strip_suffix('`'))
    {
        return vec![slug.to_owned()];
    }
    if !text.starts_with("Лимит контекста для переноса превышен.")
    {
        return Vec::new();
    }
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("$zc-flow "))
        .map(str::to_owned)
        .collect()
}

/// Parse state of one rollout, fed line by line so that only its new tail is read.
#[derive(Clone)]
pub(crate) struct Parser {
    stem: String,
    // A subagent or foreign rollout: it never becomes a chat.
    rejected: bool,
    snap: Snapshot,
    context: crate::flow::Context,
    title: Option<String>,
    input_title: Option<String>,
    flows: FlowCandidates,
    hints: FlowHints,
    id: Option<String>,
    project: Option<PathBuf>,
    branch: Option<String>,
    handoff: Vec<String>,
}

impl Parser {
    pub(crate) fn new(path: &Path) -> Self {
        Self {
            stem: path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_owned(),
            rejected: false,
            snap: Snapshot::default(),
            context: crate::flow::Context::default(),
            title: None,
            input_title: None,
            flows: FlowCandidates::default(),
            hints: FlowHints::default(),
            id: None,
            project: None,
            branch: None,
            handoff: Vec::new(),
        }
    }

    pub(crate) fn rejected(&self) -> bool {
        self.rejected
    }

    /// `start` is the offset of the line from the beginning of the rollout.
    pub(crate) fn line(&mut self, bytes: &[u8], start: u64) {
        if self.rejected {
            return;
        }
        let Ok(v) = serde_json::from_slice::<Value>(bytes) else {
            return;
        };
        let p = &v["payload"];
        match v["type"].as_str() {
            Some("session_meta") if self.id.is_none() => {
                let Some(raw) = p["id"].as_str() else {
                    self.rejected = true;
                    return;
                };
                let key = format!("codex-{raw}");
                if native(&key).is_none()
                    || !self.stem.ends_with(raw)
                    || p["source"].get("subagent").is_some()
                {
                    self.rejected = true;
                    return;
                }
                self.id = Some(key);
                self.project = p["cwd"]
                    .as_str()
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute());
                self.branch = label(&p["git"]["branch"]);
                if p["originator"] == "codex-tui" {
                    self.snap.started = p["timestamp"].as_str().and_then(unix_time);
                }
            }
            Some("response_item")
                if self.input_title.is_none() && p["type"] == "message" && p["role"] == "user" =>
            {
                self.input_title = p["content"].as_array().and_then(|parts| {
                    parts
                        .iter()
                        .filter(|part| part["type"] == "input_text")
                        .find_map(|part| chat_title(part["text"].as_str()?))
                });
            }
            Some("response_item")
                if !self.flows.is_definite()
                    && matches!(
                        p["type"].as_str(),
                        Some("custom_tool_call" | "function_call")
                    ) =>
            {
                if let Some(input) = p["input"].as_str().or_else(|| p["arguments"].as_str())
                    && let Some(project) = self.project.as_deref()
                {
                    self.hints.edits.extend(written_states(input, project));
                }
            }
            Some("turn_context") => {
                self.snap.usage.model = label(&p["model"]);
                self.snap.usage.effort = label(&p["effort"]);
            }
            Some("event_msg") => match event_kind(p) {
                Some("subagent_activity") => {
                    let item = &p["item"];
                    if let Some(id) = item["agent_thread_id"].as_str() {
                        match item["kind"].as_str() {
                            Some("started") => {
                                let name = item["agent_path"]
                                    .as_str()
                                    .and_then(|path| path.rsplit('/').next())
                                    .unwrap_or_default()
                                    .chars()
                                    .filter(|c| !c.is_control())
                                    .take(24)
                                    .collect::<String>();
                                self.snap.agents.insert(
                                    id.to_owned(),
                                    if name.is_empty() {
                                        "agent".into()
                                    } else {
                                        name
                                    },
                                );
                            }
                            Some("completed" | "errored" | "interrupted" | "shutdown") => {
                                self.snap.agents.remove(id);
                            }
                            _ => {}
                        }
                    }
                }
                Some("collab_agent_spawn_end") => {
                    if let Some(id) = p["new_thread_id"]
                        .as_str()
                        .and_then(|id| uuid::Uuid::parse_str(id).ok())
                    {
                        let name = label(&p["new_agent_nickname"])
                            .or_else(|| label(&p["new_agent_role"]))
                            .unwrap_or_else(|| "agent".into());
                        self.snap
                            .agents
                            .insert(id.to_string(), name.chars().take(24).collect());
                    }
                }
                Some("collab_close_end") => {
                    if let Some(id) = p["receiver_thread_id"].as_str() {
                        self.snap.agents.remove(id);
                    }
                }
                Some("collab_waiting_end") => {
                    if let Some(statuses) = p["statuses"].as_object() {
                        for (id, status) in statuses {
                            if status.get("completed").is_some()
                                || status.get("errored").is_some()
                                || matches!(
                                    status.as_str(),
                                    Some("shutdown" | "not_found" | "interrupted")
                                )
                            {
                                self.snap.agents.remove(id);
                            }
                        }
                    }
                }
                Some("task_started" | "turn_started") => {
                    self.handoff.clear();
                    self.snap.event = Some(("UserPromptSubmit", start));
                }
                Some("user_message") => {
                    let text = message(&v).unwrap_or_default();
                    let text = text.trim();
                    self.snap.prompt.get_or_insert_with(|| prompt_digest(text));
                    if self.title.is_none() {
                        self.title = chat_title(text)
                    }
                    let command = self.project.as_deref().and_then(|project| {
                        state_command(text, project)
                            .map(|slug| (slug, true))
                            .or_else(|| task_candidate(text))
                    });
                    if let Some((slug, definite)) = command {
                        self.flows.add(slug, definite);
                    }
                    self.handoff.clear();
                    self.snap.event = Some(("UserPromptSubmit", start));
                }
                Some("agent_message") => {
                    self.context.response_start = start;
                    self.handoff = handoff_slugs(message(&v).unwrap_or_default().trim());
                }
                Some("token_count") => {
                    if let Some(window) = p["info"]["model_context_window"]
                        .as_u64()
                        .filter(|n| *n > 0)
                    {
                        self.snap.window = Some(window);
                    }
                    observe_usage(&mut self.snap.usage, p, &mut self.context);
                    if p["rate_limits"].is_object() {
                        self.snap.limits_at = v["timestamp"].as_str().and_then(unix_time);
                    }
                }
                Some("task_complete" | "turn_complete") => self.snap.event = Some(("Stop", start)),
                Some("turn_aborted") => self.snap.event = Some(("Interrupt", start)),
                Some("error") => self.snap.event = Some(("StopFailure", start)),
                _ => {}
            },
            _ => {}
        }
    }

    pub(crate) fn finish(
        &self,
        path: &Path,
        updated_at: std::time::SystemTime,
        bound: Option<&str>,
    ) -> Option<Session> {
        let (Some(id), Some(project_path)) = (self.id.clone(), self.project.clone()) else {
            return None;
        };
        let flow = self.flows.resolve(&project_path, &self.hints);
        let mut context = self.context;
        context.handoff = bound
            .or(flow.as_deref())
            .is_some_and(|slug| self.handoff.iter().any(|offered| offered == slug));
        let title = self
            .title
            .clone()
            .or_else(|| self.input_title.clone())
            .unwrap_or_else(|| format!("Codex · {}", &id[id.len() - 8..]));
        Some(Session {
            id,
            project_path,
            history_path: Some(path.into()),
            title,
            custom_title: None,
            context,
            flow: bound.map(str::to_owned).or_else(|| flow.clone()),
            detected_flow: flow,
            git_branch: self.branch.clone(),
            updated_at,
            codex: Some(self.snap.clone()),
        })
    }
}

// A whole rollout at once, without the history cache.
#[cfg(test)]
fn parse(path: &Path) -> Option<Session> {
    let mut parser = Parser::new(path);
    let mut start = 0;
    for line in std::fs::read(path).unwrap().split(|byte| *byte == b'\n') {
        parser.line(line, start);
        start += line.len() as u64 + 1;
    }
    parser.finish(path, std::time::SystemTime::now(), None)
}

// Only an open rollout owned by this CLI (or its npm launcher child) identifies
// a new thread. Never pick the newest session in a shared working directory.
pub fn rollout(pid: u32) -> Option<PathBuf> {
    let root = root()?.canonicalize().ok()?;
    let children =
        std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap_or_default();
    let mut found = None;
    for process in
        std::iter::once(pid).chain(children.split_whitespace().filter_map(|s| s.parse().ok()))
    {
        let Ok(files) = std::fs::read_dir(format!("/proc/{process}/fd")) else {
            continue;
        };
        for fd in files.flatten() {
            let Ok(path) = std::fs::read_link(fd.path()) else {
                continue;
            };
            if path.starts_with(&root)
                && path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.starts_with("rollout-"))
                && path.extension().is_some_and(|s| s == "jsonl")
            {
                if found.as_ref().is_some_and(|old| old != &path) {
                    return None;
                }
                found = Some(path);
            }
        }
    }
    found
}

fn state_command<'a>(text: &'a str, project: &Path) -> Option<&'a str> {
    let path = Path::new(text.strip_prefix("$zc-flow продолжи по ")?);
    let local = if path.is_absolute() {
        path.strip_prefix(project).ok()?
    } else {
        path
    };
    let slug = local
        .to_str()?
        .strip_prefix(".docs/tasks/zc-")?
        .strip_suffix("/state.md")?;
    crate::flow::valid_slug(slug)
}

#[test]
fn state_command_stays_in_project() {
    let project = Path::new("/work");
    assert_eq!(
        state_command(
            "$zc-flow продолжи по /work/.docs/tasks/zc-demo/state.md",
            project
        ),
        Some("demo")
    );
    assert_eq!(
        state_command(
            "$zc-flow продолжи по /other/.docs/tasks/zc-demo/state.md",
            project
        ),
        None
    );
}

#[test]
fn desktop_rollout_uses_user_text_or_short_id() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let path = dir.join(format!("rollout-date-{id}.jsonl"));
    let meta = serde_json::json!({"type":"session_meta","payload":{"id":id,"cwd":"/demo"}});
    let load = |content: String| {
        std::fs::write(&path, content).unwrap();
        parse(&path).unwrap().title
    };
    assert_eq!(
        load(meta.to_string()),
        format!("Codex · {}", &id[id.len() - 8..])
    );
    let item = serde_json::json!({"type":"response_item","payload":{
        "type":"message","role":"user","content":[
          {"type":"input_text","text":"<environment_context>metadata</environment_context>"},
          {"type":"input_text","text":"# Files mentioned by the user:\nfile.png\n## My request:\nПочини запуск"}
        ]
    }});
    assert_eq!(load(format!("{meta}\n{item}\n")), "Почини запуск");
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn item_completed_rollout_keeps_flow_messages_and_agents() {
    use serde_json::json;
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let path = dir.join(format!("rollout-date-{id}.jsonl"));
    let item =
        |item: Value| json!({"type":"event_msg","payload":{"type":"item_completed","item":item}});
    let say =
        |kind: &str, text: &str| item(json!({"type":kind,"content":[{"type":"text","text":text}]}));
    let agent = |kind: &str, id: &str| {
        item(
            json!({"type":"SubAgentActivity","kind":kind,"agent_thread_id":id,"agent_path":"/root/review"}),
        )
    };
    let load = |rows: &[Value]| {
        let mut text = json!({"type":"session_meta","payload":{"id":id,"cwd":"/demo"}}).to_string();
        for row in rows {
            text.push_str(&format!("\n{row}"));
        }
        std::fs::write(&path, text).unwrap();
        parse(&path).unwrap()
    };
    let session = load(&[
        say("UserMessage", "$zc-flow demo"),
        agent("started", "a"),
        agent("started", "b"),
        agent("completed", "a"),
        say(
            "AgentMessage",
            "Лимит контекста для переноса превышен.\n$zc-flow demo",
        ),
    ]);
    assert_eq!(session.flow.as_deref(), Some("demo"));
    assert_eq!(session.title, "$zc-flow demo");
    assert!(session.context.handoff);
    let agents = session.codex.unwrap().agents;
    assert_eq!(
        agents.into_iter().collect::<Vec<_>>(),
        [("b".into(), "review".into())]
    );

    let exec = |input: &str| json!({"type":"response_item","payload":{"type":"custom_tool_call","input":input}});
    let start = say("UserMessage", "$zc-flow Исправить запуск");
    let flow = |input: &str| load(&[start.clone(), exec(input)]).flow;
    assert_eq!(flow("cat .docs/tasks/zc-fix/state.md"), None);
    assert_eq!(
        flow("cat > .docs/tasks/zc-fix/state.md <<'E'").as_deref(),
        Some("fix")
    );
    assert_eq!(
        flow("p=Path('/demo/.docs/tasks/zc-fix/state.md')\np.write_text(s)").as_deref(),
        Some("fix")
    );
    assert_eq!(flow("cat > /other/.docs/tasks/zc-fix/state.md"), None);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn state_path_after_a_multibyte_space_is_found() {
    let project = Path::new("/work");
    let found = |input| written_states(input, project).collect::<Vec<_>>();
    let expected = vec![project.join(".docs/tasks/demo")];
    assert_eq!(
        found("echo x >\u{a0}.docs/tasks/zc-demo/state.md"),
        expected
    );
    assert_eq!(found("echo x > .docs/tasks/zc-demo/state.md"), expected);
    assert!(found("см.\u{a0}state.md").is_empty());
}

#[test]
fn codex_time_is_utc_seconds() {
    assert_eq!(unix_time("1970-01-02T00:00:01.500Z"), Some(86_401));
    assert_eq!(unix_time("2026-12-24T16:13:02Z"), Some(1_798_128_782));
    for bad in [
        "",
        "2026-12-24",
        "2026-12-24T16:13Z",
        "xZ",
        "2026-12-24T16:13:02+03:00",
    ] {
        assert_eq!(unix_time(bad), None, "{bad}");
    }
}
