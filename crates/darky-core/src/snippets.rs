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
    pub fn new(name: impl Into<String>, group: impl Into<String>, command: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            group: group.into(),
            command: command.into(),
            auto_enter: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SshHost {
    pub name: String,
    #[serde(default)]
    pub hostname: Option<String>,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub identity_file: Option<String>,
    /// User-created bookmark flag (parsed `~/.ssh/config` entries stay read-only).
    #[serde(default)]
    pub bookmark: bool,
    /// Prefer SFTP (`sftp`) for connect/command unless overridden by the CLI.
    #[serde(default)]
    pub sftp: bool,
}

impl SshHost {
    /// Build the argument vector used to launch `ssh` without a shell.
    pub fn argv(&self) -> Vec<String> {
        self.argv_for(false)
    }

    /// Build the argument vector used to launch `sftp` without a shell.
    pub fn sftp_argv(&self) -> Vec<String> {
        self.argv_for(true)
    }

    /// Build the argument vector for either OpenSSH client.
    pub fn argv_for(&self, sftp: bool) -> Vec<String> {
        let mut args: Vec<String> = vec![if sftp { "sftp" } else { "ssh" }.into()];
        if let Some(port) = self.port {
            args.push(if sftp { "-P" } else { "-p" }.into());
            args.push(port.to_string());
        }
        if let Some(identity) = self.identity_file.as_deref().filter(|v| !v.is_empty()) {
            args.push("-i".into());
            args.push(identity.to_string());
        }
        let target = self
            .hostname
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(&self.name);
        if let Some(user) = self.user.as_deref().filter(|v| !v.is_empty()) {
            args.push(format!("{user}@{target}"));
        } else {
            args.push(target.to_string());
        }
        args
    }

    /// Build the `ssh` command line that connects to this host.
    pub fn command(&self) -> String {
        self.command_for(false)
    }

    /// Build the `sftp` command line that connects to this host.
    pub fn sftp_command(&self) -> String {
        self.command_for(true)
    }

    pub fn command_for(&self, sftp: bool) -> String {
        self.argv_for(sftp)
            .iter()
            .map(|part| shell_quote(part))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn shell_quote(value: &str) -> String {
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-./:@~".contains(c))
    {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnippetsFile {
    #[serde(default)]
    pub snippets: Vec<Snippet>,
    #[serde(default, alias = "sshHosts")]
    pub ssh_hosts: Vec<SshHost>,
}

pub fn snippets_path() -> PathBuf {
    config_path().with_file_name("snippets.json")
}

pub fn load_snippets_from(path: &Path) -> SnippetsFile {
    let Ok(raw) = fs::read_to_string(path) else {
        return SnippetsFile::default();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return SnippetsFile::default();
    };
    if let Some(list) = value.as_array() {
        let snippets = list
            .clone()
            .into_iter()
            .filter_map(|item| serde_json::from_value::<Snippet>(item).ok())
            .filter(|snippet| !snippet.name.trim().is_empty() && !snippet.command.is_empty())
            .collect();
        return SnippetsFile {
            snippets,
            ssh_hosts: Vec::new(),
        };
    }
    let mut parsed: SnippetsFile = serde_json::from_value(value).unwrap_or_default();
    parsed.snippets.retain(|s| !s.name.trim().is_empty() && !s.command.is_empty());
    parsed.ssh_hosts.retain(|h| !h.name.trim().is_empty());
    parsed
}

pub fn save_snippets_to(path: &Path, data: &SnippetsFile) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(data)
        .map_err(|err| format!("could not encode snippets: {err}"))?;
    let tmp = path.with_extension(format!("json.{}.darky-tmp", std::process::id()));
    fs::write(&tmp, format!("{json}\n"))
        .map_err(|err| format!("could not write {}: {err}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        format!("could not replace {}: {err}", path.display())
    })
}

pub fn load_snippets() -> SnippetsFile {
    load_snippets_from(&snippets_path())
}

pub fn save_snippets(data: &SnippetsFile) -> Result<(), String> {
    save_snippets_to(&snippets_path(), data)
}

/// Parse `Host` entries from an OpenSSH client configuration. Wildcard
/// patterns and negations are skipped because they are not concrete targets.
pub fn parse_ssh_config(raw: &str) -> Vec<SshHost> {
    let mut hosts: Vec<SshHost> = Vec::new();
    let mut current: Vec<SshHost> = Vec::new();
    let flush = |current: &mut Vec<SshHost>, hosts: &mut Vec<SshHost>| {
        hosts.append(current);
    };
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let key = parts.next().unwrap_or("").to_ascii_lowercase();
        let value = parts.next().unwrap_or("").trim();
        let value = value.trim_matches('"');
        match key.as_str() {
            "host" => {
                flush(&mut current, &mut hosts);
                for alias in value.split_whitespace() {
                    if alias.contains('*') || alias.contains('?') || alias.starts_with('!') {
                        continue;
                    }
                    current.push(SshHost {
                        name: alias.to_string(),
                        ..SshHost::default()
                    });
                }
            }
            "hostname" => {
                for host in &mut current {
                    host.hostname = Some(value.to_string());
                }
            }
            "user" => {
                for host in &mut current {
                    host.user = Some(value.to_string());
                }
            }
            "port" => {
                if let Ok(port) = value.parse::<u16>() {
                    for host in &mut current {
                        host.port = Some(port);
                    }
                }
            }
            "identityfile" => {
                for host in &mut current {
                    host.identity_file = Some(value.to_string());
                }
            }
            _ => {}
        }
    }
    flush(&mut current, &mut hosts);
    let mut seen = std::collections::HashSet::new();
    hosts.retain(|host| seen.insert(host.name.clone()));
    hosts
}

pub fn ssh_config_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".ssh/config"))
}

pub fn load_ssh_hosts() -> Vec<SshHost> {
    ssh_config_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|raw| parse_ssh_config(&raw))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join("darky-snippets-tests")
            .join(format!("{name}-{}.json", std::process::id()))
    }

    #[test]
    fn snippets_roundtrip_and_accept_plain_array() {
        let path = temp_path("roundtrip");
        let _ = fs::remove_file(&path);
        let mut stage = Snippet::new("Deploy", "ops", "make deploy");
        stage.auto_enter = false;
        let data = SnippetsFile {
            snippets: vec![stage.clone(), Snippet::new("Git status", "git", "git status")],
            ssh_hosts: vec![SshHost {
                name: "prod".into(),
                hostname: Some("prod.example.com".into()),
                user: Some("deploy".into()),
                port: Some(2222),
                identity_file: Some("~/.ssh/prod".into()),
                bookmark: true,
                sftp: false,
            }],
        };
        save_snippets_to(&path, &data).unwrap();
        let loaded = load_snippets_from(&path);
        assert_eq!(loaded, data);
        assert!(!loaded.snippets[0].auto_enter);
        assert_eq!(loaded.ssh_hosts[0].command(), "ssh -p 2222 -i ~/.ssh/prod deploy@prod.example.com");

        fs::write(
            &path,
            r#"[{"name":"ls","command":"ls -la"},{"name":"","command":"nope"},{"name":"bad"}]"#,
        )
        .unwrap();
        let from_array = load_snippets_from(&path);
        assert_eq!(from_array.snippets.len(), 1);
        assert_eq!(from_array.snippets[0].name, "ls");
        assert!(from_array.snippets[0].auto_enter);
        let _ = fs::remove_file(&path);
        assert!(load_snippets_from(&path).snippets.is_empty());
    }

    #[test]
    fn ssh_config_parses_concrete_hosts_and_skips_wildcards() {
        let raw = r#"
            # global comment
            Host *
                User fallback
                IdentityFile ~/.ssh/id_ed25519

            Host prod web-1
                HostName prod.example.com
                User deploy
                Port 2200

            Host staging
                Hostname stage.example.com
                IdentityFile ~/.ssh/stage

            Host !excluded *.internal
                User nobody
        "#;
        let hosts = parse_ssh_config(raw);
        let names: Vec<&str> = hosts.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, vec!["prod", "web-1", "staging"]);
        assert_eq!(hosts[0].hostname.as_deref(), Some("prod.example.com"));
        assert_eq!(hosts[0].user.as_deref(), Some("deploy"));
        assert_eq!(hosts[0].port, Some(2200));
        assert_eq!(hosts[1].command(), "ssh -p 2200 deploy@prod.example.com");
        assert_eq!(hosts[2].command(), "ssh -i ~/.ssh/stage stage.example.com");
        assert!(hosts.iter().all(|h| !h.bookmark));
    }

    #[test]
    fn sftp_argv_uses_uppercase_port_flag() {
        let host = SshHost {
            name: "files".into(),
            hostname: Some("files.example.com".into()),
            user: Some("ops".into()),
            port: Some(2222),
            identity_file: Some("~/.ssh/files".into()),
            bookmark: true,
            sftp: true,
        };
        assert_eq!(
            host.sftp_argv(),
            vec![
                "sftp",
                "-P",
                "2222",
                "-i",
                "~/.ssh/files",
                "ops@files.example.com"
            ]
        );
        assert_eq!(
            host.sftp_command(),
            "sftp -P 2222 -i ~/.ssh/files ops@files.example.com"
        );
        assert!(host.argv().starts_with(&["ssh".to_string(), "-p".to_string()]));
    }
}
