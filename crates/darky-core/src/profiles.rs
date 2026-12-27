//! Konsole-style terminal profiles persisted in `~/.config/darky/profiles.json`.

use crate::config::config_path;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BellMode {
    Haptic,
    Visual,
    Audible,
    #[default]
    Silent,
}

fn default_scrollback() -> usize {
    10_000
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub name: String,
    #[serde(default)]
    pub shell: Option<String>,
    #[serde(default)]
    pub command: Option<Vec<String>>,
    #[serde(default)]
    pub initial_cwd: Option<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub font_size: Option<f32>,
    #[serde(default)]
    pub cursor_style: Option<String>,
    #[serde(default = "default_scrollback")]
    pub scrollback_limit: usize,
    #[serde(default)]
    pub bell_mode: BellMode,
    #[serde(default)]
    pub tab_color: Option<String>,
}

impl Profile {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            shell: None,
            command: None,
            initial_cwd: None,
            env: HashMap::new(),
            theme: None,
            font_size: None,
            cursor_style: None,
            scrollback_limit: default_scrollback(),
            bell_mode: BellMode::Silent,
            tab_color: None,
        }
    }
}

/// Profiles live next to `config.json` (respecting `DARKY_CONFIG`).
pub fn profiles_path() -> PathBuf {
    config_path().with_file_name("profiles.json")
}

pub fn load_profiles_from(path: &Path) -> Vec<Profile> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        crate::config::backup_corrupt_file(path);
        return Vec::new();
    };
    if !value.is_array() && !value.is_object() {
        crate::config::backup_corrupt_file(path);
        return Vec::new();
    }
    let list = value
        .as_array()
        .cloned()
        .or_else(|| value.get("profiles").and_then(|v| v.as_array()).cloned())
        .unwrap_or_default();
    list.into_iter()
        .filter_map(|item| serde_json::from_value::<Profile>(item).ok())
        .filter(|profile| !profile.name.trim().is_empty())
        .collect()
}

pub fn save_profiles_to(path: &Path, profiles: &[Profile]) -> Result<(), String> {
    let mut sorted = profiles.to_vec();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let json = serde_json::to_string_pretty(&sorted)
        .map_err(|err| format!("could not encode profiles: {err}"))?;
    let mut bytes = json.into_bytes();
    bytes.push(b'\n');
    crate::config::write_atomic(path, &bytes)
}

pub fn load_profiles() -> Vec<Profile> {
    load_profiles_from(&profiles_path())
}

pub fn save_profiles(profiles: &[Profile]) -> Result<(), String> {
    save_profiles_to(&profiles_path(), profiles)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join("darky-profiles-tests")
            .join(format!("{name}-{}.json", std::process::id()))
    }

    #[test]
    fn profiles_roundtrip_all_fields() {
        let path = temp_path("roundtrip");
        let _ = fs::remove_file(&path);
        let mut work = Profile::new("Work");
        work.shell = Some("/bin/zsh".into());
        work.command = Some(vec!["-lc".into(), "exec zsh".into()]);
        work.initial_cwd = Some("/srv/app".into());
        work.env.insert("EDITOR".into(), "nvim".into());
        work.theme = Some("purple-light".into());
        work.font_size = Some(16.0);
        work.cursor_style = Some("bar".into());
        work.scrollback_limit = 42_000;
        work.bell_mode = BellMode::Haptic;
        work.tab_color = Some("#60a5fa".into());
        let mut play = Profile::new("Play");
        play.bell_mode = BellMode::Silent;
        play.scrollback_limit = 0;

        save_profiles_to(&path, &[work.clone(), play.clone()]).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        // Sorted by name on disk.
        assert!(raw.find("\"Play\"").unwrap() < raw.find("\"Work\"").unwrap());

        let loaded = load_profiles_from(&path);
        assert_eq!(loaded, vec![play, work]);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn profiles_accept_wrapped_list_and_skip_invalid_entries() {
        let path = temp_path("wrapped");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{"profiles":[
                {"name":"ok","scrollback_limit":7},
                {"name":"   "},
                {"name":"bad-font","font_size":"big"},
                42
            ]}"#,
        )
        .unwrap();
        let loaded = load_profiles_from(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "ok");
        assert_eq!(loaded[0].scrollback_limit, 7);
        assert_eq!(loaded[0].bell_mode, BellMode::Silent);
        let _ = fs::remove_file(&path);

        // Missing or corrupt files load as an empty list; corrupt files are
        // backed up before a later save can overwrite them.
        assert!(load_profiles_from(&path).is_empty());
        let mut backup = path.as_os_str().to_os_string();
        backup.push(".darky-backup");
        let backup = PathBuf::from(backup);
        let _ = fs::remove_file(&backup);
        fs::write(&path, "not json").unwrap();
        assert!(load_profiles_from(&path).is_empty());
        assert_eq!(fs::read_to_string(&backup).unwrap(), "not json");
        save_profiles_to(&path, &[Profile::new("fresh")]).unwrap();
        assert_eq!(load_profiles_from(&path).len(), 1);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(&backup);
    }
}
