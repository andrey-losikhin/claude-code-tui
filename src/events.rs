use std::collections::{HashMap, HashSet};
use std::io::{self, Read};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixDatagram;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Unknown,
    Working,
    Permission,
    Input,
    Ready,
    Error,
}
impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => tr!("открыт · статус неизвестен", "open · status unknown"),
            Self::Working => tr!("работает", "working"),
            Self::Permission => tr!("ждёт разрешения", "needs permission"),
            Self::Input => tr!("ждёт ввода", "needs input"),
            Self::Ready => tr!("готово", "ready"),
            Self::Error => tr!("ошибка", "error"),
        }
    }
}

#[derive(Default, Debug, Deserialize, Serialize)]
pub struct HookEvent {
    pub session_id: String,
    pub hook_event_name: String,
    #[serde(default)]
    pub notification_type: String,
    #[serde(default)]
    pub prompt_id: String,
    #[serde(default)]
    compact: bool,
    #[serde(default)]
    agent_id: String,
    #[serde(default)]
    agent_type: String,
    #[serde(default)]
    usage: Usage,
}

#[derive(Clone, Default, Debug, PartialEq, Deserialize, Serialize)]
pub struct Usage {
    pub percentages: [Option<u8>; 3],
    pub model: Option<String>,
    pub effort: Option<String>,
    pub resets: [Option<String>; 2],
    #[serde(default)]
    pub resets_at: [Option<u64>; 2],
}

// Window lengths, used to expire a value the CLI reported without a reset time.
const WINDOW_SECONDS: [u64; 2] = [5 * 3600, 7 * 86400];

/// Account-wide usage of one agent; index 0 is the 5 hour window, 1 the 7 day one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct AgentLimits {
    used: [Option<u8>; 2],
    resets_at: [Option<u64>; 2],
    // When the CLI reported the value.
    seen: [u64; 2],
}
impl AgentLimits {
    pub fn from_usage(usage: &Usage, seen: u64) -> Self {
        Self {
            used: [usage.percentages[1], usage.percentages[2]],
            resets_at: usage.resets_at,
            seen: [seen; 2],
        }
        .normalized()
    }
    // Equal windows must compare equal, or merging would depend on the order.
    fn normalized(mut self) -> Self {
        for index in 0..2 {
            self.used[index] = self.used[index].map(|used| used.min(100));
            if self.used[index].is_none() {
                self.resets_at[index] = None;
                self.seen[index] = 0;
            }
        }
        self
    }
    // Ordered by: alive, has a reset time, newer report, later reset, larger usage.
    // The newer report wins over the larger one: the account or plan may have changed.
    fn rank(&self, index: usize, now: u64) -> Option<(bool, bool, u64, u64, u8)> {
        let used = self.used[index]?;
        let reset = self.resets_at[index];
        let alive = match reset {
            Some(reset) => now < reset,
            None => now < self.seen[index].saturating_add(WINDOW_SECONDS[index]),
        };
        Some((
            alive,
            reset.is_some(),
            self.seen[index],
            reset.unwrap_or(0),
            used,
        ))
    }
    pub fn effective(&self, now: u64) -> [Option<u8>; 2] {
        [0, 1].map(|index| {
            self.rank(index, now)
                .filter(|rank| rank.0)
                .map(|rank| rank.4)
        })
    }
    pub fn reset(&self, index: usize) -> Option<u64> {
        self.resets_at[index]
    }
    pub fn merge(&mut self, other: &Self, now: u64) {
        for index in 0..2 {
            if other.rank(index, now) > self.rank(index, now) {
                self.used[index] = other.used[index];
                self.resets_at[index] = other.resets_at[index];
                self.seen[index] = other.seen[index];
            }
        }
    }
    // A repeated report only moves the observation time; do not rewrite the file for it.
    fn differs(&self, other: &Self) -> bool {
        self.used != other.used
            || self.resets_at != other.resets_at
            || (0..2).any(|index| self.seen[index].abs_diff(other.seen[index]) >= 60)
    }
}

fn read_limits(path: &std::path::Path) -> AgentLimits {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<AgentLimits>(&bytes).ok())
        .map(AgentLimits::normalized)
        .unwrap_or_default()
}

#[derive(Default)]
pub struct LimitStore {
    path: Option<PathBuf>,
    current: AgentLimits,
    // Last report of each chat. An idle chat repeats old values, and that is not news.
    reported: HashMap<String, AgentLimits>,
}
impl LimitStore {
    pub fn load(path: Option<PathBuf>) -> Self {
        let current = path.as_deref().map(read_limits).unwrap_or_default();
        Self {
            path,
            current,
            reported: HashMap::new(),
        }
    }
    // Another TUI may have written newer values.
    pub fn refresh(&mut self, now: u64) {
        if let Some(path) = &self.path {
            self.current.merge(&read_limits(path), now);
        }
    }
    pub fn observe(&mut self, chat: &str, usage: &Usage, now: u64) {
        let report = AgentLimits::from_usage(usage, now);
        let previous = self.reported.insert(chat.to_owned(), report.clone());
        if previous.is_some_and(|p| p.used == report.used && p.resets_at == report.resets_at) {
            return;
        }
        let mut next = self.current.clone();
        next.merge(&report, now);
        if !next.differs(&self.current) {
            return;
        }
        if let Some(path) = &self.path {
            // Another TUI shares the file, so merge with it before replacing it.
            next.merge(&read_limits(path), now);
            if let Ok(bytes) = serde_json::to_vec(&next) {
                let _ = crate::config::write_private(path, &bytes);
            }
        }
        self.current = next;
    }
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

#[derive(Default)]
struct Monitor {
    codex_event: Option<(&'static str, u64)>,
    started: Option<Instant>,
    elapsed: Option<Duration>,
    agents: std::collections::BTreeMap<String, (String, Instant)>,
    usage: Usage,
}

#[derive(Default)]
pub struct Activity {
    pub states: HashMap<String, Status>,
    pub unread: HashSet<String>,
    monitors: HashMap<String, Monitor>,
    prompts: HashMap<String, String>,
    claude_limits: LimitStore,
    codex_limits: AgentLimits,
}
impl Activity {
    pub fn load_limits(&mut self, path: Option<PathBuf>) {
        self.claude_limits = LimitStore::load(path);
    }
    // Limits belong to the account, so a report counts even after its chat has closed.
    pub fn observe_limits(&mut self, event: &HookEvent) {
        if event.hook_event_name == "Usage" {
            self.claude_limits
                .observe(&event.session_id, &event.usage, unix_now());
        }
    }
    pub fn refresh_limits(&mut self) {
        self.claude_limits.refresh(unix_now());
    }
    pub fn set_codex_limits(&mut self, limits: AgentLimits) {
        self.codex_limits = limits;
    }
    pub fn limits(&self, codex: bool) -> &AgentLimits {
        if codex {
            &self.codex_limits
        } else {
            &self.claude_limits.current
        }
    }
    pub fn codex_update(
        &mut self,
        id: &str,
        snap: &crate::codex::Snapshot,
        fresh: bool,
    ) -> Option<HookEvent> {
        let monitor = self.monitors.entry(id.to_owned()).or_default();
        if crate::config::usage_enabled() {
            monitor.usage = snap.usage.clone();
        }
        monitor
            .agents
            .retain(|key, _| snap.agents.contains_key(key));
        for (key, name) in &snap.agents {
            monitor
                .agents
                .entry(key.clone())
                .or_insert_with(|| (name.clone(), Instant::now()));
        }
        let event = snap.event?;
        let previous = monitor.codex_event.replace(event);
        if previous == Some(event) {
            return None;
        }
        let update = HookEvent {
            session_id: id.into(),
            hook_event_name: event.0.into(),
            ..Default::default()
        };
        if previous.is_none() && !fresh {
            self.apply(update, true);
            None
        } else {
            Some(update)
        }
    }
    pub fn usage(&self, id: &str) -> Option<&Usage> {
        self.monitors.get(id).map(|m| &m.usage)
    }

    pub fn agents(&self, id: &str) -> impl Iterator<Item = (&str, u64)> {
        self.monitors
            .get(id)
            .into_iter()
            .flat_map(|m| m.agents.values())
            .map(|(name, start)| (name.as_str(), start.elapsed().as_secs()))
    }

    pub fn metrics(&self, id: &str) -> String {
        let Some(m) = self.monitors.get(id) else {
            return String::new();
        };
        let mut parts = Vec::new();
        if let Some(time) = m.started.map(|t| t.elapsed()).or(m.elapsed) {
            parts.push(trf!("{}с", "{}s", time.as_secs()));
        }
        let [five_hours, week] =
            AgentLimits::from_usage(&m.usage, unix_now()).effective(unix_now());
        let percentages = [m.usage.percentages[0], five_hours, week];
        for (label, value) in [tr!("контекст", "context"), tr!("5ч", "5h"), tr!("7д", "7d")]
            .iter()
            .zip(percentages)
        {
            if let Some(percent) = value {
                parts.push(format!("{label} {percent}%"));
            }
        }
        if !m.agents.is_empty() {
            parts.push(trf!("агенты: {}", "agents: {}", m.agents.len()));
            for (name, start) in m.agents.values().take(3) {
                parts.push(trf!("{name} {}с", "{name} {}s", start.elapsed().as_secs()));
            }
        }
        parts.join(" · ")
    }
    pub fn retain_running(&mut self, running: impl Fn(&str) -> bool) {
        self.monitors.retain(|id, _| running(id));
    }
    pub fn apply(&mut self, event: HookEvent, visible: bool) -> bool {
        let id = event.session_id;
        let m = self.monitors.entry(id.clone()).or_default();
        match event.hook_event_name.as_str() {
            "Usage" => {
                m.usage = event.usage;
                return false;
            }
            "SessionStart" if event.compact => return false,
            "SessionStart" => {
                self.prompts.remove(&id);
                *m = Monitor::default();
            }
            "SubagentStart" | "SubagentStop" => {
                if event.hook_event_name == "SubagentStop" {
                    m.agents.remove(&event.agent_id);
                } else if !event.agent_id.is_empty() {
                    let name: String = event
                        .agent_type
                        .chars()
                        .filter(|c| c.is_alphanumeric() || "-_:".contains(*c))
                        .take(24)
                        .collect();
                    m.agents.entry(event.agent_id).or_insert_with(|| {
                        (
                            if name.is_empty() {
                                "agent".into()
                            } else {
                                name
                            },
                            Instant::now(),
                        )
                    });
                }
                return false;
            }
            _ => {}
        }
        if event.hook_event_name == "UserPromptSubmit" {
            m.started = Some(Instant::now());
            self.prompts.insert(id.clone(), event.prompt_id.clone());
        } else if !event.prompt_id.is_empty()
            && self
                .prompts
                .get(&id)
                .is_some_and(|prompt| !prompt.is_empty() && *prompt != event.prompt_id)
        {
            return false;
        }
        let state = match event.hook_event_name.as_str() {
            "SessionStart" | "Interrupt" => Status::Input,
            "UserPromptSubmit" | "PreToolUse" | "PostToolUse" | "PostToolUseFailure" => {
                Status::Working
            }
            "PermissionRequest" => Status::Permission,
            "Stop" => Status::Ready,
            "StopFailure" => Status::Error,
            "Notification" => match event.notification_type.as_str() {
                "permission_prompt" => Status::Permission,
                "idle_prompt" | "elicitation_dialog" | "elicitation_url" => Status::Input,
                _ => return false,
            },
            _ => return false,
        };
        if (matches!(state, Status::Ready | Status::Error)
            || event.hook_event_name == "Interrupt"
            || event.notification_type == "idle_prompt")
            && let Some(start) = m.started.take()
        {
            m.elapsed = Some(start.elapsed());
        }
        let previous = self.states.insert(id.clone(), state);
        let notify = !visible
            && matches!(
                state,
                Status::Ready | Status::Error | Status::Permission | Status::Input
            )
            && previous != Some(state);
        if notify {
            self.unread.insert(id);
        }
        notify
    }
    pub fn label(&self, id: &str) -> String {
        format!(
            "{}{}",
            if self.unread.contains(id) { "◆ " } else { "" },
            self.states.get(id).copied().unwrap_or_default().label()
        )
    }
}

pub struct EventBridge {
    socket: UnixDatagram,
    directory: PathBuf,
    pub settings: String,
}
impl EventBridge {
    pub fn new() -> io::Result<Self> {
        let executable = std::env::current_exe()?;
        let directory = std::env::temp_dir().join(format!("cct-{}", uuid::Uuid::new_v4()));
        std::fs::DirBuilder::new().mode(0o700).create(&directory)?;
        let path = directory.join("events.sock");
        let socket = match UnixDatagram::bind(&path) {
            Ok(socket) => socket,
            Err(error) => {
                let _ = std::fs::remove_dir(&directory);
                return Err(error);
            }
        };
        if let Err(error) = socket.set_nonblocking(true) {
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_dir(&directory);
            return Err(error);
        }
        let quote = |value: &str| format!("'{}'", value.replace('\'', "'\\''"));
        let command = format!(
            "{} --tui-hook {}",
            quote(&executable.to_string_lossy()),
            quote(&path.to_string_lossy())
        );
        let mut hooks = serde_json::Map::new();
        for event in [
            "SessionStart",
            "SubagentStart",
            "SubagentStop",
            "UserPromptSubmit",
            "Interrupt",
            "PreToolUse",
            "PermissionRequest",
            "PostToolUse",
            "PostToolUseFailure",
            "Notification",
            "Stop",
            "StopFailure",
        ] {
            hooks.insert(event.into(), serde_json::json!([{"matcher":"*", "hooks":[{"type":"command", "command":command, "timeout":2}]}]));
        }
        let mut settings = serde_json::json!({"hooks": hooks});
        if crate::config::usage_enabled() {
            let status = format!(
                "{} --tui-usage {}",
                quote(&executable.to_string_lossy()),
                quote(&path.to_string_lossy())
            );
            settings["statusLine"] = serde_json::json!({"type":"command","command":status});
        }
        Ok(Self {
            socket,
            directory,
            settings: settings.to_string(),
        })
    }
    pub fn drain(&self) -> Vec<HookEvent> {
        let mut events = Vec::new();
        let mut buffer = [0; 4096];
        for _ in 0..64 {
            match self.socket.recv(&mut buffer) {
                Ok(size) => {
                    if let Ok(event) = serde_json::from_slice(&buffer[..size]) {
                        events.push(event);
                    }
                }
                Err(_) => break,
            }
        }
        events
    }
}
impl Drop for EventBridge {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.directory.join("events.sock"));
        let _ = std::fs::remove_dir(&self.directory);
    }
}

// This hook is observational: no stdout/permission decisions and always exits successfully.
/// Time left until a reset, rounded up to a minute.
pub fn until(reset: u64, now: u64) -> String {
    let minutes = reset.saturating_sub(now).div_ceil(60);
    let (days, hours) = (minutes / 1440, minutes / 60 % 24);
    match (days, hours) {
        (0, 0) => trf!("{minutes}м", "{minutes}m"),
        (0, _) => trf!("{hours}ч {}м", "{hours}h {}m", minutes % 60),
        _ => trf!("{days}д {hours}ч", "{days}d {hours}h"),
    }
}

pub fn local_reset(seconds: u64) -> Option<String> {
    let timestamp = libc::time_t::try_from(seconds).ok()?;
    if timestamp <= 0 {
        return None;
    }
    let mut result = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: localtime_r writes to our private tm, initialized on success.
    let time = unsafe {
        if libc::localtime_r(&timestamp, result.as_mut_ptr()).is_null() {
            return None;
        }
        result.assume_init()
    };
    Some(format!(
        "{:02}.{:02} {:02}:{:02}",
        time.tm_mday,
        time.tm_mon + 1,
        time.tm_hour,
        time.tm_min
    ))
}

pub fn emit_hook(path: &std::path::Path, usage: bool) {
    let mut bytes = Vec::new();
    if io::stdin()
        .take(2 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return;
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return;
    };
    let field = |name: &str| {
        value[name]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(128)
            .collect::<String>()
    };
    let percent = |path: &str| {
        value
            .pointer(path)?
            .as_f64()
            .filter(|n| *n >= 0.0)
            .map(|n| n.min(100.0).round() as u8)
    };
    let mut event = HookEvent {
        session_id: field("session_id"),
        hook_event_name: field("hook_event_name"),
        notification_type: field("notification_type"),
        prompt_id: field("prompt_id"),
        compact: value["source"] == "compact",
        agent_id: field("agent_id"),
        agent_type: field("agent_type"),
        usage: Usage::default(),
    };
    if usage {
        event.hook_event_name = "Usage".into();
        let label = |path: &str| {
            let text = value.pointer(path)?.as_str()?.trim();
            (!text.is_empty() && !text.chars().any(char::is_control))
                .then(|| text.chars().take(80).collect::<String>())
        };
        event.usage.model = label("/model/display_name").or_else(|| label("/model/id"));
        event.usage.effort = label("/effort/level");
        event.usage.resets_at = ["five_hour", "seven_day"]
            .map(|window| value["rate_limits"][window]["resets_at"].as_u64());
        event.usage.resets = event
            .usage
            .resets_at
            .map(|seconds| seconds.and_then(local_reset));
        event.usage.percentages = [
            percent("/context_window/used_percentage"),
            percent("/rate_limits/five_hour/used_percentage"),
            percent("/rate_limits/seven_day/used_percentage"),
        ];
    }
    if let (Ok(socket), Ok(bytes)) = (UnixDatagram::unbound(), serde_json::to_vec(&event)) {
        let _ = socket.set_nonblocking(true);
        let _ = socket.send_to(&bytes, path);
    }
}

/// Title and text of a desktop notification.
type Notice = (&'static str, String);

/// Says which agent and project need attention. The chat title stays private.
pub fn notice(codex: bool, project: &std::path::Path, state: Status) -> Notice {
    // The text is markup for most notification servers.
    let project = crate::ui::project_name(project)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    (
        if codex { "Codex" } else { "Claude Code" },
        format!("{project}: {}", state.label()),
    )
}

pub struct Notifier(std::sync::mpsc::SyncSender<(bool, bool, Notice)>);
impl Notifier {
    pub fn new() -> Self {
        let (sender, receiver) = std::sync::mpsc::sync_channel::<(bool, bool, Notice)>(8);
        std::thread::spawn(move || {
            while let Ok((desktop, sound, (title, text))) = receiver.recv() {
                if sound {
                    use std::io::Write;
                    let _ = io::stdout().write_all(b"\x07");
                }
                if desktop
                    && let Ok(mut child) = std::process::Command::new("notify-send")
                        .args(["--app-name=VertuhAI", "--", title, &text])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn()
                {
                    let start = std::time::Instant::now();
                    loop {
                        match child.try_wait() {
                            Ok(Some(_)) | Err(_) => break,
                            _ => {}
                        }
                        if start.elapsed() > std::time::Duration::from_secs(2) {
                            let _ = child.kill();
                            let _ = child.wait();
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                }
            }
        });
        Self(sender)
    }
    pub fn notify(&self, desktop: bool, sound: bool, notice: Notice) {
        if desktop || sound {
            let _ = self.0.try_send((desktop, sound, notice));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn event(name: &str) -> HookEvent {
        HookEvent {
            session_id: "id".into(),
            hook_event_name: name.into(),
            notification_type: String::new(),
            prompt_id: "p1".into(),
            compact: false,
            agent_id: "a1".into(),
            agent_type: "review".into(),
            usage: Usage::default(),
        }
    }
    #[test]
    fn compact_preserves_progress_and_cancellation_stops_timer() {
        for end in ["Stop", "Interrupt", "Notification"] {
            let mut activity = Activity::default();
            activity.apply(event("UserPromptSubmit"), true);
            activity.apply(event("SubagentStart"), true);
            let mut usage = event("Usage");
            usage.usage.percentages[0] = Some(42);
            activity.apply(usage, true);
            let mut compact = event("SessionStart");
            compact.compact = true;
            assert!(!activity.apply(compact, false));
            assert_eq!(activity.states["id"], Status::Working);
            assert!(activity.metrics("id").contains("review"));
            assert!(activity.metrics("id").contains("42%"));
            let mut finish = event(end);
            if end == "Notification" {
                finish.notification_type = "idle_prompt".into();
            }
            activity.apply(finish, true);
            assert!(activity.monitors["id"].started.is_none());
            assert!(activity.monitors["id"].elapsed.is_some());
        }
    }

    #[test]
    fn input_failure_and_notification_states() {
        let mut activity = Activity::default();
        activity.apply(event("SessionStart"), true);
        assert_eq!(activity.states["id"], Status::Input);
        activity.apply(event("UserPromptSubmit"), true);
        activity.apply(event("PostToolUseFailure"), true);
        assert_eq!(activity.states["id"], Status::Working);
        let mut notification = event("Notification");
        notification.notification_type = "permission_prompt".into();
        assert!(activity.apply(notification, false));
        assert_eq!(activity.states["id"], Status::Permission);
        let mut notification = event("Notification");
        notification.notification_type = "idle_prompt".into();
        activity.apply(notification, false);
        assert_eq!(activity.states["id"], Status::Input);
        activity.apply(event("StopFailure"), false);
        assert_eq!(activity.states["id"], Status::Error);
    }
    #[test]
    fn notice_names_agent_and_project() {
        assert_eq!(
            notice(true, std::path::Path::new("/work/a<b&c"), Status::Input),
            ("Codex", format!("a&lt;b&amp;c: {}", Status::Input.label()))
        );
    }
    #[test]
    fn time_until_reset() {
        for (seconds, text) in [
            (0, "0м"),
            (1, "1м"),
            (3_599, "1ч 0м"),
            (7_800, "2ч 10м"),
            (86_400, "1д 0ч"),
            (604_800, "7д 0ч"),
        ] {
            assert_eq!(until(1_000 + seconds, 1_000), text);
        }
        assert_eq!(until(1, 2), "0м");
    }

    #[test]
    fn statuses_and_unread() {
        let mut state = Activity::default();
        assert!(!state.apply(event("UserPromptSubmit"), false));
        assert_eq!(state.states["id"], Status::Working);
        assert!(state.apply(event("PermissionRequest"), false));
        assert!(!state.apply(event("PermissionRequest"), false));
        state.apply(event("PostToolUse"), true);
        assert!(!state.apply(event("Stop"), true));
        assert_eq!(state.states["id"], Status::Ready);
        let mut stale = event("StopFailure");
        stale.prompt_id = "old".into();
        assert!(!state.apply(stale, false));
        assert_eq!(state.states["id"], Status::Ready);
    }
    #[test]
    fn bridge_is_private_and_observational() {
        use std::os::unix::fs::PermissionsExt;
        let bridge = EventBridge::new().unwrap();
        assert_eq!(
            std::fs::metadata(&bridge.directory)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        let settings: serde_json::Value = serde_json::from_str(&bridge.settings).unwrap();
        assert!(settings.get("permissions").is_none());
        let path = bridge.directory.clone();
        drop(bridge);
        assert!(!path.exists());
    }

    fn window(index: usize, used: u8, resets_at: Option<u64>, seen: u64) -> AgentLimits {
        let mut usage = Usage::default();
        usage.percentages[index + 1] = Some(used);
        usage.resets_at[index] = resets_at;
        AgentLimits::from_usage(&usage, seen)
    }
    fn merged(left: &AgentLimits, right: &AgentLimits, now: u64) -> AgentLimits {
        let mut result = left.clone();
        result.merge(right, now);
        let mut reverse = right.clone();
        reverse.merge(left, now);
        assert_eq!(result, reverse);
        let mut again = result.clone();
        again.merge(left, now);
        again.merge(right, now);
        assert_eq!(result, again);
        result
    }
    fn limits_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn limits_effective_expires_at_reset_and_ttl() {
        let now = 1_000_000;
        for index in 0..2 {
            for (reset, alive) in [(now + 1, true), (now, false), (now - 1, false)] {
                let limits = window(index, 40, Some(reset), 0);
                assert_eq!(limits.effective(now)[index], alive.then_some(40));
            }
            let ttl = [5 * 3600, 7 * 86400][index];
            for (age, alive) in [(ttl - 1, true), (ttl, false), (ttl + 1, false)] {
                let limits = window(index, 40, None, now - age);
                assert_eq!(limits.effective(now)[index], alive.then_some(40));
            }
        }
    }

    #[test]
    fn limits_merge_prefers_later_reset_then_percent() {
        let now = 50;
        let later = merged(
            &window(0, 80, Some(100), 0),
            &window(0, 10, Some(200), 0),
            now,
        );
        assert_eq!(later.effective(now), [Some(10), None]);
        let larger = merged(
            &window(0, 40, Some(100), 0),
            &window(0, 70, Some(100), 0),
            now,
        );
        assert_eq!(larger.effective(now), [Some(70), None]);
        assert_eq!(window(0, 130, Some(100), 0).effective(now)[0], Some(100));
        let mixed = merged(
            &merged(
                &window(0, 80, Some(200), 0),
                &window(1, 5, Some(100), 0),
                now,
            ),
            &merged(
                &window(0, 90, Some(100), 0),
                &window(1, 6, Some(900), 0),
                now,
            ),
            now,
        );
        assert_eq!(mixed.effective(now), [Some(80), Some(6)]);
        let timed = merged(&window(0, 20, Some(100), 0), &window(0, 90, None, now), now);
        assert_eq!(timed.effective(now)[0], Some(20));
        let observed = merged(&window(0, 90, None, 10), &window(0, 20, None, 40), now);
        assert_eq!(observed.effective(now)[0], Some(20));
        let living = merged(&window(0, 90, Some(40), 0), &window(0, 20, None, now), now);
        assert_eq!(living.effective(now)[0], Some(20));
    }

    #[test]
    fn limits_file_is_private_and_ignores_garbage() {
        use std::os::unix::fs::PermissionsExt;
        let dir = limits_dir();
        let path = dir.join("limits.json");
        let mode = || std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        let mut usage = Usage {
            percentages: [None, Some(11), Some(22)],
            resets_at: [Some(200), Some(900)],
            ..Default::default()
        };
        let mut store = LimitStore::load(Some(path.clone()));
        store.observe("a", &usage, 50);
        assert_eq!(LimitStore::load(Some(path.clone())).current, store.current);
        assert_eq!(store.current.effective(50), [Some(11), Some(22)]);
        assert_eq!(mode(), 0o600);
        std::fs::write(&path, "{broken").unwrap();
        assert_eq!(
            LimitStore::load(Some(path.clone())).current,
            AgentLimits::default()
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        usage.percentages[1] = Some(12);
        store.observe("a", &usage, 50);
        assert_eq!(LimitStore::load(Some(path.clone())).current, store.current);
        assert_eq!(mode(), 0o600);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn limits_store_merges_with_other_process() {
        let dir = limits_dir();
        let path = dir.join("limits.json");
        let mut first = LimitStore::load(Some(path.clone()));
        let mut second = LimitStore::load(Some(path.clone()));
        let mut usage = Usage::default();
        usage.percentages[1] = Some(10);
        usage.resets_at[0] = Some(200);
        first.observe("a", &usage, 50);
        usage.percentages = [None, Some(80), Some(30)];
        usage.resets_at = [Some(100), Some(900)];
        second.observe("b", &usage, 50);
        let stored = LimitStore::load(Some(path)).current;
        assert_eq!(stored.effective(50), [Some(10), Some(30)]);
        assert_eq!(stored.reset(0), Some(200));
        assert_ne!(first.current, stored);
        first.refresh(50);
        assert_eq!(first.current, stored);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn newer_report_replaces_other_account_but_idle_repeat_does_not() {
        let mut store = LimitStore::default();
        let report = |used, reset| Usage {
            percentages: [None, None, Some(used)],
            resets_at: [None, Some(reset)],
            ..Default::default()
        };
        store.observe("old", &report(100, 900), 50);
        store.observe("new", &report(10, 300), 60);
        assert_eq!(store.current.effective(60), [None, Some(10)]);
        store.observe("old", &report(100, 900), 70);
        assert_eq!(store.current.effective(70), [None, Some(10)]);
        store.observe("old", &report(12, 300), 80);
        assert_eq!(store.current.effective(80), [None, Some(12)]);
    }

    #[test]
    fn chat_metrics_hide_a_window_after_its_reset() {
        let mut activity = Activity::default();
        activity.apply(
            HookEvent {
                session_id: "chat".into(),
                hook_event_name: "Usage".into(),
                usage: Usage {
                    percentages: [Some(1), Some(98), Some(33)],
                    resets_at: [Some(1), Some(unix_now() + 600)],
                    ..Default::default()
                },
                ..Default::default()
            },
            true,
        );
        assert_eq!(activity.metrics("chat"), "контекст 1% · 7д 33%");
    }
}
