use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct LayoutConfig {
    pub sidebar_percent: u16,
    pub chat_percent: u16,
    pub projects_percent: u16,
    #[serde(default)]
    pub sidebar_hidden: bool,
    pub monitor_visible: bool,
    pub project_visible: bool,
    pub right_width: u16,
}
impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            sidebar_percent: 32,
            chat_percent: 55,
            projects_percent: 0,
            sidebar_hidden: false,
            monitor_visible: false,
            project_visible: false,
            right_width: 32,
        }
    }
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct UserConfig {
    /// `ru` or `en`; without it the system locale decides.
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub orange_accent: bool,
    #[serde(default)]
    pub workspaces: Vec<crate::saved_workspaces::Snapshot>,
    #[serde(default)]
    pub projects: BTreeSet<PathBuf>,
    #[serde(default)]
    pub session_projects: HashMap<String, PathBuf>,
    #[serde(default)]
    pub hidden_projects: HashSet<PathBuf>,
    #[serde(default)]
    pub collapsed_projects: HashSet<PathBuf>,
    #[serde(default)]
    pub pinned_sessions: HashSet<String>,
    #[serde(default)]
    pub renamed_sessions: HashMap<String, String>,
    // Chats bound to a z-flow task by hand: session id to task slug.
    #[serde(default)]
    pub session_flows: HashMap<String, String>,
    #[serde(default)]
    pub selected_model: Option<String>,
    #[serde(default)]
    pub codex_model: Option<String>,
    #[serde(default)]
    pub desktop_notifications: bool,
    #[serde(default)]
    pub sound_notifications: bool,
    #[serde(default)]
    pub layout: LayoutConfig,
}

pub fn load() -> (UserConfig, Option<String>) {
    let Some(path) = config_path() else {
        return (
            UserConfig::default(),
            Some(
                tr!(
                    "Не задан HOME для настроек",
                    "HOME is not set for the settings"
                )
                .into(),
            ),
        );
    };
    match fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(config) => (config, None),
            Err(error) => (
                UserConfig::default(),
                Some(trf!(
                    "Настройки повреждены: {error}",
                    "The settings are damaged: {error}"
                )),
            ),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => (UserConfig::default(), None),
        Err(error) => (
            UserConfig::default(),
            Some(trf!(
                "Не удалось прочитать настройки: {error}",
                "Could not read the settings: {error}"
            )),
        ),
    }
}

/// Saves what changed since `base` over the current file, so that another window keeps its
/// own changes. Returns the merged settings.
pub fn save(base: &UserConfig, config: &UserConfig) -> io::Result<UserConfig> {
    let path = config_path().ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "HOME/XDG_CONFIG_HOME is not set")
    })?;
    save_to(&path, base, config)
}

fn save_to(path: &Path, base: &UserConfig, config: &UserConfig) -> io::Result<UserConfig> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // Held until the end of the function, so that two windows do not save at once.
    let lock = open_private(&path.with_extension("lock"))?;
    lock_file(&lock, true)?;
    let mine = serde_json::to_value(config).map_err(io::Error::other)?;
    let merged = match fs::read(path) {
        Ok(bytes) => {
            let mut theirs: Value = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
            let base = serde_json::to_value(base).map_err(io::Error::other)?;
            // A file of an older version lacks the newer settings: nobody removed them.
            if let (Some(theirs), Some(base)) = (theirs.as_object_mut(), base.as_object()) {
                for (key, value) in base {
                    theirs.entry(key).or_insert_with(|| value.clone());
                }
            }
            merge(Some(&base), Some(mine), Some(theirs)).unwrap_or_default()
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => mine,
        Err(error) => return Err(error),
    };
    let result = serde_json::from_value(merged.clone()).map_err(io::Error::other)?;
    write_private(
        path,
        &serde_json::to_vec_pretty(&merged).map_err(io::Error::other)?,
    )?;
    Ok(result)
}

/// Three-way merge: a side that did not change the value gives way to the other one.
fn merge(base: Option<&Value>, mine: Option<Value>, theirs: Option<Value>) -> Option<Value> {
    if mine.as_ref() == base || mine == theirs {
        return theirs;
    }
    if theirs.as_ref() == base {
        return mine;
    }
    match (mine, theirs) {
        (Some(Value::Object(mut mine)), Some(Value::Object(mut theirs))) => {
            let keys: BTreeSet<String> = mine.keys().chain(theirs.keys()).cloned().collect();
            Some(Value::Object(
                keys.into_iter()
                    .filter_map(|key| {
                        let base = base.and_then(|base| base.get(&key));
                        let value = merge(base, mine.remove(&key), theirs.remove(&key))?;
                        Some((key, value))
                    })
                    .collect(),
            ))
        }
        // Every list in the settings is a set; saved workspaces are told apart by id.
        (Some(Value::Array(mine)), Some(Value::Array(mut theirs))) => {
            let base = base.and_then(Value::as_array).cloned().unwrap_or_default();
            let same = |a: &Value, b: &Value| match (a.get("id"), b.get("id")) {
                (Some(a), Some(b)) => a == b,
                _ => a == b,
            };
            theirs.retain(|item| {
                mine.iter().any(|other| same(item, other))
                    || !base.iter().any(|other| same(item, other))
            });
            for item in mine {
                if base.contains(&item) {
                    continue;
                }
                match theirs.iter_mut().find(|other| same(&item, other)) {
                    Some(other) => *other = item,
                    None => theirs.push(item),
                }
            }
            Some(Value::Array(theirs))
        }
        (mine, _) => mine,
    }
}

/// Opens a file readable by its owner only, creating it if needed.
pub(crate) fn open_private(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
}

/// Locks the file until it is closed. Without `wait` a lock held elsewhere is an error.
pub(crate) fn lock_file(file: &fs::File, wait: bool) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let operation = libc::LOCK_EX | if wait { 0 } else { libc::LOCK_NB };
    // SAFETY: the descriptor belongs to `file`, which outlives the call.
    if unsafe { libc::flock(file.as_raw_fd(), operation) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Lists of open chats, one file per running window.
pub fn open_chats_dir() -> Option<PathBuf> {
    config_path().map(|path| path.with_file_name("open-chats"))
}

/// Atomically replaces `path` with a file readable by its owner only.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .expect("config file always has a parent directory");
    fs::create_dir_all(parent)?;

    let temp_path = path.with_extension(format!("json.{}.tmp", std::process::id()));
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp_path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(temp_path, path)
}

pub fn limits_path() -> Option<PathBuf> {
    config_path().map(|path| path.with_file_name("limits.json"))
}

pub fn usage_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| match std::env::var_os("CCT_USAGE") {
        Some(value) => value == "1",
        None => config_path().is_some_and(|path| path.with_file_name("usage-enabled").is_file()),
    })
}

fn config_path() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".config")))
        .map(|root| root.join("claude-code-tui").join("config.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_config_keeps_layout_and_opt_in_notifications() {
        let config: UserConfig = serde_json::from_str(r#"{"projects":[]}"#).unwrap();
        assert_eq!(config.layout.sidebar_percent, 32);
        assert_eq!(config.layout.chat_percent, 55);
        assert!(!config.desktop_notifications && !config.sound_notifications);
        let restored: UserConfig =
            serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(restored.layout.sidebar_percent, 32);
    }

    #[test]
    fn two_windows_keep_each_others_changes() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let path = root.join("config.json");
        let snapshot = |id: &str, name: &str| -> crate::saved_workspaces::Snapshot {
            serde_json::from_value(serde_json::json!({
                "id": id, "name": name, "chats": [], "active_chat": null, "visible_notes": [],
                "layout": LayoutConfig::default(), "maximized": false, "focus": "Projects",
                "model": null
            }))
            .unwrap()
        };
        let base = UserConfig {
            pinned_sessions: ["old".into(), "kept".into()].into(),
            workspaces: vec![snapshot("1", "one"), snapshot("2", "two")],
            ..Default::default()
        };
        fs::create_dir_all(&root).unwrap();
        fs::write(&path, "{}").unwrap();
        let base = save_to(&path, &UserConfig::default(), &base).unwrap();
        let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(saved["layout"].is_object(), "a new setting is written out");

        let mut first = base.clone();
        first.pinned_sessions.insert("first".into());
        first.pinned_sessions.remove("old");
        first.renamed_sessions.insert("a".into(), "A".into());
        first.workspaces[0].name = "renamed".into();
        first.layout.sidebar_percent = 40;
        save_to(&path, &base, &first).unwrap();

        // The second window still has the settings it started with.
        let mut second = base.clone();
        second.pinned_sessions.insert("second".into());
        second.renamed_sessions.insert("b".into(), "B".into());
        second.hidden_projects.insert("/p".into());
        second.workspaces.remove(1);
        second.workspaces.push(snapshot("3", "three"));
        second.layout.chat_percent = 70;
        let merged = save_to(&path, &base, &second).unwrap();

        let ids = |items: &[&str]| items.iter().map(|id| (*id).to_owned()).collect();
        assert_eq!(merged.pinned_sessions, ids(&["kept", "first", "second"]));
        assert_eq!(merged.renamed_sessions.len(), 2);
        assert!(merged.hidden_projects.contains(Path::new("/p")));
        let names: Vec<_> = merged.workspaces.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["renamed", "three"]);
        assert_eq!(merged.layout.sidebar_percent, 40);
        assert_eq!(merged.layout.chat_percent, 70);

        // A file broken by hand is reported, not overwritten.
        fs::write(&path, "{").unwrap();
        assert!(save_to(&path, &base, &second).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_config_and_usage_load_without_loss() {
        let usage: crate::events::Usage = serde_json::from_str(
            r#"{"percentages":[1,2,3],"model":"m","effort":null,"resets":["01.01 03:00",null]}"#,
        )
        .unwrap();
        assert_eq!(usage.percentages, [Some(1), Some(2), Some(3)]);
        assert_eq!(usage.model.as_deref(), Some("m"));
        assert_eq!(usage.resets[0].as_deref(), Some("01.01 03:00"));
        assert_eq!(usage.resets_at, [None, None]);

        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let path = root.join("config.json");
        let config: UserConfig = serde_json::from_str(
            r#"{"renamed_sessions":{"chat":"Name"},"layout":{"sidebar_percent":41,"chat_percent":60,"projects_percent":0,"monitor_visible":true,"project_visible":false,"right_width":50}}"#,
        )
        .unwrap();
        assert!(config.session_flows.is_empty());
        write_private(&path, &serde_json::to_vec_pretty(&config).unwrap()).unwrap();
        let restored: UserConfig = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(restored.session_flows.is_empty());
        assert_eq!(
            restored.renamed_sessions.get("chat").map(String::as_str),
            Some("Name")
        );
        assert_eq!(restored.layout.sidebar_percent, 41);
        assert_eq!(restored.layout.chat_percent, 60);
        assert_eq!(restored.layout.right_width, 50);
        assert!(restored.layout.monitor_visible);
        fs::remove_dir_all(root).unwrap();
    }
}
