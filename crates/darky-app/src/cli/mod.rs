//! Small offline CLI for managing SSH/SFTP bookmarks and launching clients.
//!
//! `darky` without a recognized subcommand continues to start the desktop
//! terminal. Commands are intentionally thin wrappers around
//! [`darky_core::snippets`] so the same bookmarks are shared with the UI.

use darky_core::snippets::{self, RdpClipboardPolicy, RdpHost, SnippetsFile, SshHost};
use std::path::Path;
use std::process::Command;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CliOutcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
    pub launch: Option<Vec<String>>,
    /// RDP bookmark the desktop app should open on launch.
    pub desktop_rdp: Option<String>,
}

fn ok(stdout: String) -> CliOutcome {
    CliOutcome {
        code: 0,
        stdout,
        stderr: String::new(),
        launch: None,
        desktop_rdp: None,
    }
}

fn cli_error(message: impl Into<String>) -> CliOutcome {
    CliOutcome {
        code: 1,
        stdout: String::new(),
        stderr: format!("{}\n", message.into()),
        launch: None,
        desktop_rdp: None,
    }
}

fn usage() -> String {
    let mut text = String::new();
    text.push_str("Usage: darky ssh <command> [options]\n");
    text.push_str("       darky sftp <command> [options]\n");
    text.push_str("       darky rdp <command> [options]\n\n");
    text.push_str("Commands:\n");
    text.push_str(
        "  list                                  List bookmarked and ~/.ssh/config hosts\n",
    );
    text.push_str(
        "  add NAME [--hostname H] [--user U] [--port P] [--identity FILE] [--sftp]\n",
    );
    text.push_str(
        "           [--mosh] [--local-forward SPEC]... [--dynamic-port PORT] [--remote-command CMD]\n",
    );
    text.push_str("  remove NAME                           Remove a bookmark\n");
    text.push_str(
        "  import [FILE]                         Import concrete Host entries from ssh_config\n",
    );
    text.push_str("  command NAME [--sftp]                 Print the ssh/sftp command line\n");
    text.push_str("  connect NAME [--sftp]                 Launch ssh/sftp for a host\n");
    text.push_str("  rdp list                              List saved RDP hosts\n");
    text.push_str(
        "  rdp add NAME [--hostname H] [--user U] [--domain D] [--port P] [--width W]\n",
    );
    text.push_str(
        "          [--height H] [--clipboard] [--ssh HOST] [--ssh-local-port P]\n",
    );
    text.push_str(
        "          [--ssh-remote-host H] [--no-dynamic-resize]\n",
    );
    text.push_str("  rdp remove NAME                       Remove an RDP bookmark\n");
    text.push_str(
        "  rdp connect NAME                      Open Darky and connect to an RDP host\n",
    );
    text
}

fn config_hosts(path: Option<&Path>) -> Vec<SshHost> {
    path.map(snippets::parse_ssh_config_file)
        .unwrap_or_default()
}

fn find_host<'a>(data: &'a SnippetsFile, config: &'a [SshHost], name: &str) -> Option<&'a SshHost> {
    data.ssh_hosts
        .iter()
        .find(|host| host.name == name)
        .or_else(|| config.iter().find(|host| host.name == name))
}

fn parse_add_options(args: &[String], force_sftp: bool) -> Result<SshHost, String> {
    let Some(name) = args.first().filter(|name| !name.trim().is_empty()) else {
        return Err("add needs a host name".to_string());
    };
    let mut host = SshHost {
        name: name.clone(),
        bookmark: true,
        sftp: force_sftp,
        ..SshHost::default()
    };
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--hostname" | "--host" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--hostname needs a value".to_string())?;
                host.hostname = Some(value.clone());
            }
            "--user" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--user needs a value".to_string())?;
                host.user = Some(value.clone());
            }
            "--port" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--port needs a value".to_string())?;
                host.port = Some(
                    value
                        .parse::<u16>()
                        .map_err(|_| format!("invalid port: {value}"))?,
                );
            }
            "--identity" | "-i" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--identity needs a value".to_string())?;
                host.identity_file = Some(value.clone());
            }
            "--sftp" => host.sftp = true,
            "--mosh" => host.use_mosh = true,
            "--local-forward" | "--forward" | "-L" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--local-forward needs a value".to_string())?;
                host.local_forwards.push(value.clone());
            }
            "--dynamic-port" | "-D" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--dynamic-port needs a value".to_string())?;
                host.dynamic_port = Some(
                    value
                        .parse::<u16>()
                        .ok()
                        .filter(|port| *port != 0)
                        .ok_or_else(|| format!("invalid dynamic port: {value}"))?,
                );
            }
            "--remote-command" | "--command" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--remote-command needs a value".to_string())?;
                host.remote_command = Some(value.clone());
            }
            other => return Err(format!("unknown add option: {other}")),
        }
        index += 1;
    }
    host.validate()?;
    Ok(host)
}

fn parse_rdp_add_options(args: &[String]) -> Result<RdpHost, String> {
    let Some(name) = args.first().filter(|name| !name.trim().is_empty()) else {
        return Err("add needs an RDP host name".to_string());
    };
    let mut host = RdpHost {
        name: name.clone(),
        ..RdpHost::default()
    };
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--hostname" | "--host" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--hostname needs a value".to_string())?;
                host.hostname = Some(value.clone());
            }
            "--user" | "--username" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--username needs a value".to_string())?;
                host.username = Some(value.clone());
            }
            "--domain" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--domain needs a value".to_string())?;
                host.domain = Some(value.clone());
            }
            "--port" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--port needs a value".to_string())?;
                host.port = Some(
                    value
                        .parse::<u16>()
                        .ok()
                        .filter(|port| *port != 0)
                        .ok_or_else(|| format!("invalid port: {value}"))?,
                );
            }
            "--width" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--width needs a value".to_string())?;
                host.width = Some(
                    value
                        .parse::<u16>()
                        .map_err(|_| format!("invalid width: {value}"))?,
                );
            }
            "--height" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--height needs a value".to_string())?;
                host.height = Some(
                    value
                        .parse::<u16>()
                        .map_err(|_| format!("invalid height: {value}"))?,
                );
            }
            "--clipboard" => host.clipboard = RdpClipboardPolicy::Enabled,
            "--no-clipboard" => host.clipboard = RdpClipboardPolicy::Disabled,
            "--dynamic-resize" => host.dynamic_resize = true,
            "--no-dynamic-resize" | "--static-size" => host.dynamic_resize = false,
            "--ssh" | "--ssh-host" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--ssh needs a value".to_string())?;
                host.ssh_host = Some(value.clone());
            }
            "--ssh-local-port" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--ssh-local-port needs a value".to_string())?;
                host.ssh_local_port = Some(
                    value
                        .parse::<u16>()
                        .ok()
                        .filter(|port| *port != 0)
                        .ok_or_else(|| format!("invalid ssh local port: {value}"))?,
                );
            }
            "--ssh-remote-host" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--ssh-remote-host needs a value".to_string())?;
                host.ssh_remote_host = Some(value.clone());
            }
            other => return Err(format!("unknown rdp add option: {other}")),
        }
        index += 1;
    }
    host.validate()?;
    Ok(host)
}

fn upsert_rdp_host(data: &mut SnippetsFile, host: RdpHost) {
    if let Some(existing) = data
        .rdp_hosts
        .iter_mut()
        .find(|existing| existing.name == host.name)
    {
        *existing = host;
    } else {
        data.rdp_hosts.push(host);
    }
}

fn rdp_summary(host: &RdpHost) -> String {
    let target = host.effective_hostname();
    let mut parts = Vec::new();
    if let Some(user) = host.effective_username() {
        parts.push(format!("{user}@{target}"));
    } else {
        parts.push(target.to_string());
    }
    parts.push(format!("port={}", host.effective_port()));
    if let Some(domain) = host.effective_domain() {
        parts.push(format!("domain={domain}"));
    }
    if host.clipboard.enabled() {
        parts.push("clipboard".to_string());
    }
    if let Some(ssh) = host.ssh_host.as_deref() {
        match host.ssh_local_port {
            Some(port) => parts.push(format!("ssh={ssh}:{port}")),
            None => parts.push(format!("ssh={ssh}")),
        }
    }
    parts.join(" ")
}

fn dispatch_rdp(
    args: &[String],
    snippets_file: &Path,
    ssh_config: Option<&Path>,
) -> Option<CliOutcome> {
    let Some(command) = args.first().map(String::as_str) else {
        return Some(CliOutcome {
            code: 2,
            stdout: String::new(),
            stderr: usage(),
            launch: None,
            desktop_rdp: None,
        });
    };
    if matches!(command, "help" | "--help" | "-h") {
        return Some(ok(usage()));
    }
    let tail = &args[1..];
    let mut data = snippets::load_snippets_from(snippets_file);
    match command {
        "list" => {
            let mut out = String::new();
            for host in &data.rdp_hosts {
                out.push_str(&format!("{}\t{}\n", host.name, rdp_summary(host)));
            }
            Some(ok(out))
        }
        "add" => {
            let host = match parse_rdp_add_options(tail) {
                Ok(host) => host,
                Err(err) => return Some(cli_error(err)),
            };
            let saved_name = host.name.clone();
            upsert_rdp_host(&mut data, host);
            if let Err(err) = snippets::save_snippets_to(snippets_file, &data) {
                return Some(cli_error(err));
            }
            Some(ok(format!("saved RDP bookmark {saved_name}\n")))
        }
        "remove" => {
            let Some(name) = tail.first() else {
                return Some(cli_error("remove needs an RDP host name"));
            };
            let before = data.rdp_hosts.len();
            data.rdp_hosts.retain(|host| host.name != *name);
            if data.rdp_hosts.len() == before {
                return Some(cli_error(format!("no RDP host named {name}")));
            }
            if let Err(err) = snippets::save_snippets_to(snippets_file, &data) {
                return Some(cli_error(err));
            }
            Some(ok(format!("removed RDP bookmark {name}\n")))
        }
        "connect" => {
            let Some(name) = tail.first() else {
                return Some(cli_error("connect needs an RDP host name"));
            };
            let Some(host) = data.rdp_hosts.iter().find(|host| host.name == *name) else {
                return Some(cli_error(format!("unknown RDP host: {name}")));
            };
            if let Err(err) = host.validate() {
                return Some(cli_error(err));
            }
            if let Some(ssh_name) = host.ssh_host.as_deref() {
                let config = config_hosts(ssh_config);
                let ssh_host = data
                    .ssh_hosts
                    .iter()
                    .chain(config.iter())
                    .find(|host| host.name == ssh_name);
                let Some(ssh_host) = ssh_host else {
                    return Some(cli_error(format!(
                        "unknown SSH host for RDP tunnel: {ssh_name}"
                    )));
                };
                let remote = host
                    .ssh_remote_host
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .unwrap_or_else(|| host.effective_hostname());
                let port = host.ssh_local_port.unwrap_or(0);
                if port == 0 {
                    // An ephemeral loopback port is allocated by the desktop
                    // app when the tunnel is actually started.
                    if let Err(err) = ssh_host.rdp_tunnel_argv(1, remote, host.effective_port()) {
                        return Some(cli_error(err));
                    }
                } else if let Err(err) =
                    ssh_host.rdp_tunnel_argv(port, remote, host.effective_port())
                {
                    return Some(cli_error(err));
                }
            }
            Some(CliOutcome {
                code: 0,
                stdout: String::new(),
                stderr: String::new(),
                launch: None,
                desktop_rdp: Some(host.name.clone()),
            })
        }
        other => Some(CliOutcome {
            code: 2,
            stdout: String::new(),
            stderr: format!("unknown rdp command: {other}\n{}", usage()),
            launch: None,
            desktop_rdp: None,
        }),
    }
}

/// Execute a parsed CLI request against explicit paths. Separated from
/// `run_cli` so unit tests never touch the user's real files or spawn ssh.
pub(crate) fn dispatch_cli(
    args: &[String],
    snippets_file: &Path,
    ssh_config: Option<&Path>,
) -> Option<CliOutcome> {
    let first = args.first()?;
    if first == "rdp" {
        return dispatch_rdp(&args[1..], snippets_file, ssh_config);
    }
    let (rest, mut force_sftp) = match first.as_str() {
        "ssh" => (&args[1..], false),
        "sftp" => (&args[1..], true),
        "list" | "add" | "remove" | "import" | "command" | "connect" => (args, false),
        _ => return None,
    };
    let Some(command) = rest.first().map(String::as_str) else {
        return Some(CliOutcome {
            code: 2,
            stdout: String::new(),
            stderr: usage(),
            launch: None,
            desktop_rdp: None,
        });
    };
    if matches!(command, "help" | "--help" | "-h") {
        return Some(ok(usage()));
    }
    let tail = &rest[1..];
    let mut data = snippets::load_snippets_from(snippets_file);
    let config = config_hosts(ssh_config);
    match command {
        "list" => {
            let mut seen = std::collections::HashSet::new();
            let mut out = String::new();
            for host in data.ssh_hosts.iter().chain(config.iter()) {
                if !seen.insert(host.name.clone()) {
                    continue;
                }
                let target = host
                    .hostname
                    .as_deref()
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or(&host.name);
                let mut parts = Vec::new();
                if let Some(user) = host.user.as_deref().filter(|v| !v.is_empty()) {
                    parts.push(format!("{user}@{target}"));
                } else {
                    parts.push(target.to_string());
                }
                if let Some(port) = host.port {
                    parts.push(format!("port={port}"));
                }
                if force_sftp || host.sftp {
                    parts.push("sftp".to_string());
                }
                if host.use_mosh && !(force_sftp || host.sftp) {
                    parts.push("mosh".to_string());
                }
                parts.push(if host.bookmark {
                    "bookmark".to_string()
                } else {
                    "ssh-config".to_string()
                });
                out.push_str(&format!("{}\t{}\n", host.name, parts.join(" ")));
            }
            Some(ok(out))
        }
        "add" => {
            let host = if force_sftp {
                // `darky sftp add` marks the bookmark as SFTP by default.
                let mut args_with_flag = tail.to_vec();
                if !args_with_flag.iter().any(|arg| arg == "--sftp") {
                    args_with_flag.push("--sftp".to_string());
                }
                match parse_add_options(&args_with_flag, true) {
                    Ok(host) => host,
                    Err(err) => return Some(cli_error(err)),
                }
            } else {
                match parse_add_options(tail, false) {
                    Ok(host) => host,
                    Err(err) => return Some(cli_error(err)),
                }
            };
            let saved_name = host.name.clone();
            upsert_host(&mut data, host);
            if let Err(err) = snippets::save_snippets_to(snippets_file, &data) {
                return Some(cli_error(err));
            }
            Some(ok(format!("saved bookmark {saved_name}\n")))
        }
        "remove" => {
            let Some(name) = tail.first() else {
                return Some(cli_error("remove needs a host name"));
            };
            let before = data.ssh_hosts.len();
            data.ssh_hosts.retain(|host| host.name != *name);
            if data.ssh_hosts.len() == before {
                return Some(cli_error(format!("no bookmark named {name}")));
            }
            if let Err(err) = snippets::save_snippets_to(snippets_file, &data) {
                return Some(cli_error(err));
            }
            Some(ok(format!("removed bookmark {name}\n")))
        }
        "import" => {
            let explicit = tail.first().map(Path::new);
            let source = explicit.or(ssh_config);
            let Some(source) = source else {
                return Some(cli_error("could not determine ssh_config path"));
            };
            if let Err(err) = std::fs::read_to_string(source) {
                return Some(cli_error(format!(
                    "could not read {}: {err}",
                    source.display()
                )));
            }
            let imported = snippets::parse_ssh_config_file(source);
            let count = imported.len();
            for mut host in imported {
                host.bookmark = true;
                upsert_host(&mut data, host);
            }
            if let Err(err) = snippets::save_snippets_to(snippets_file, &data) {
                return Some(cli_error(err));
            }
            Some(ok(format!(
                "imported {count} host(s) from {}\n",
                source.display()
            )))
        }
        "command" | "connect" => {
            let mut positional = Vec::new();
            for arg in tail {
                if arg == "--sftp" {
                    force_sftp = true;
                } else if arg.starts_with('-') {
                    return Some(cli_error(format!("unknown option: {arg}")));
                } else {
                    positional.push(arg.as_str());
                }
            }
            let Some(name) = positional.first() else {
                return Some(cli_error(format!("{command} needs a host name")));
            };
            let Some(host) = find_host(&data, &config, name) else {
                return Some(cli_error(format!("unknown host: {name}")));
            };
            let use_sftp = force_sftp || host.sftp;
            if command == "command" {
                let line = host.command_for(use_sftp);
                return Some(ok(format!("{line}\n")));
            }
            let argv = host.argv_for(use_sftp);
            Some(CliOutcome {
                code: 0,
                stdout: String::new(),
                stderr: String::new(),
                launch: Some(argv),
                desktop_rdp: None,
            })
        }
        other => Some(CliOutcome {
            code: 2,
            stdout: String::new(),
            stderr: format!("unknown ssh command: {other}\n{}", usage()),
            launch: None,
            desktop_rdp: None,
        }),
    }
}

fn upsert_host(data: &mut SnippetsFile, host: SshHost) {
    if let Some(existing) = data
        .ssh_hosts
        .iter_mut()
        .find(|existing| existing.name == host.name)
    {
        *existing = host;
    } else {
        data.ssh_hosts.push(host);
    }
}

static PENDING_RDP_CONNECT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub(crate) fn take_pending_rdp_connect() -> Option<String> {
    PENDING_RDP_CONNECT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
}

/// Entry point used by `main`: returns `None` if the desktop app should start.
pub fn run_cli(args: &[String]) -> Option<i32> {
    let snippets_file = snippets::snippets_path();
    let ssh_config = snippets::ssh_config_path();
    let outcome = dispatch_cli(args, &snippets_file, ssh_config.as_deref())?;
    if let Some(host) = outcome.desktop_rdp {
        *PENDING_RDP_CONNECT
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(host);
        return None;
    }
    if !outcome.stdout.is_empty() {
        print!("{}", outcome.stdout);
    }
    if !outcome.stderr.is_empty() {
        eprint!("{}", outcome.stderr);
    }
    if let Some(argv) = outcome.launch {
        let Some(program) = argv.first() else {
            return Some(1);
        };
        match Command::new(program).args(&argv[1..]).status() {
            Ok(status) => return Some(status.code().unwrap_or(1)),
            Err(err) => {
                eprintln!("darky: could not start {program}: {err}");
                return Some(127);
            }
        }
    }
    Some(outcome.code)
}


#[cfg(test)]
mod tests;
