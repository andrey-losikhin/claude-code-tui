use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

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
            Some("Не задан HOME для настроек".into()),
        );
    };
    match fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(config) => (config, None),
            Err(error) => (
                UserConfig::default(),
                Some(format!("Настройки повреждены: {error}")),
            ),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => (UserConfig::default(), None),
        Err(error) => (
            UserConfig::default(),
            Some(format!("Не удалось прочитать настройки: {error}")),
        ),
    }
}

pub fn save(config: &UserConfig) -> io::Result<()> {
    let path = config_path().ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "HOME/XDG_CONFIG_HOME is not set")
    })?;
    let bytes = serde_json::to_vec_pretty(config).map_err(io::Error::other)?;
    write_private(&path, &bytes)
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
