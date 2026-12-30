//! Konsole-style quick commands (snippets) and an SSH bookmark manager.

use crate::config::config_path;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Snippet {
    pub name: String,
    #[serde(default)]
    pub group: String,
    pub command: String,
    /// `false` stages the command in the prompt without pressing Enter.
    #[serde(default = "default_auto_enter")]
    pub auto_enter: bool,
}

fn default_auto_enter() -> bool {
    true
}

impl Snippet {
    pub fn new(
        name: impl Into<String>,
        group: impl Into<String>,
        command: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            group: group.into(),
            command: command.into(),
            auto_enter: true,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnippetsFile {
    #[serde(default)]
    pub snippets: Vec<Snippet>,
    #[serde(default, alias = "sshHosts")]
    pub ssh_hosts: Vec<SshHost>,
    #[serde(default, alias = "rdpHosts")]
    pub rdp_hosts: Vec<RdpHost>,
}

pub fn snippets_path() -> PathBuf {
    config_path().with_file_name("snippets.json")
}

pub fn load_snippets_from(path: &Path) -> SnippetsFile {
    let Ok(raw) = fs::read_to_string(path) else {
        return SnippetsFile::default();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        crate::config::backup_corrupt_file(path);
        return SnippetsFile::default();
    };
    if let Some(list) = value.as_array() {
        let snippets = list
            .iter()
            .filter_map(|item| serde_json::from_value::<Snippet>(item.clone()).ok())
            .filter(|snippet| !snippet.name.trim().is_empty() && !snippet.command.is_empty())
            .collect();
        return SnippetsFile {
            snippets,
            ssh_hosts: Vec::new(),
            rdp_hosts: Vec::new(),
        };
    }
    if !value.is_object() {
        crate::config::backup_corrupt_file(path);
        return SnippetsFile::default();
    }
    let snippets = value
        .get("snippets")
        .and_then(|value| value.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|item| serde_json::from_value::<Snippet>(item.clone()).ok())
                .filter(|snippet| !snippet.name.trim().is_empty() && !snippet.command.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let ssh_hosts = value
        .get("ssh_hosts")
        .or_else(|| value.get("sshHosts"))
        .and_then(|value| value.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|item| serde_json::from_value::<SshHost>(item.clone()).ok())
                .filter(|host| !host.name.trim().is_empty())
                .collect()
        })
        .unwrap_or_default();
    let rdp_hosts = value
        .get("rdp_hosts")
        .or_else(|| value.get("rdpHosts"))
        .and_then(|value| value.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|item| serde_json::from_value::<RdpHost>(item.clone()).ok())
                .filter(|host| !host.name.trim().is_empty())
                .collect()
        })
        .unwrap_or_default();
    SnippetsFile {
        snippets,
        ssh_hosts,
        rdp_hosts,
    }
}

pub fn save_snippets_to(path: &Path, data: &SnippetsFile) -> Result<(), String> {
    let json = serde_json::to_string_pretty(data)
        .map_err(|err| format!("could not encode snippets: {err}"))?;
    let mut bytes = json.into_bytes();
    bytes.push(b'\n');
    crate::config::write_atomic(path, &bytes)
}

pub fn load_snippets() -> SnippetsFile {
    load_snippets_from(&snippets_path())
}

pub fn save_snippets(data: &SnippetsFile) -> Result<(), String> {
    save_snippets_to(&snippets_path(), data)
}

use ssh::*;

pub use ssh::{DARKY_SSH_CONFIG, SshHost};
pub use rdp::{RdpClipboardPolicy, RdpHost, DEFAULT_RDP_PORT, DEFAULT_RDP_WIDTH, DEFAULT_RDP_HEIGHT};
pub use ssh_config::{MAX_SSH_INCLUDE_DEPTH, parse_ssh_config, parse_ssh_config_with_path, parse_ssh_config_file, ssh_config_path, load_ssh_hosts};

mod rdp;
mod ssh;
mod ssh_config;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod phase2_tests;
#[cfg(test)]
mod phase4_tests;
