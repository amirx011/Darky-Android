//! Small offline CLI for managing SSH/SFTP bookmarks and launching clients.
//!
//! `darky` without a recognized subcommand continues to start the desktop
//! terminal. Commands are intentionally thin wrappers around
//! [`darky_core::snippets`] so the same bookmarks are shared with the UI.

use darky_core::snippets::{self, SnippetsFile, SshHost};
use std::path::Path;
use std::process::Command;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CliOutcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
    pub launch: Option<Vec<String>>,
}

fn ok(stdout: String) -> CliOutcome {
    CliOutcome {
        code: 0,
        stdout,
        stderr: String::new(),
        launch: None,
    }
}

fn cli_error(message: impl Into<String>) -> CliOutcome {
    CliOutcome {
        code: 1,
        stdout: String::new(),
        stderr: format!("{}\n", message.into()),
        launch: None,
    }
}

fn usage() -> String {
    let mut text = String::new();
    text.push_str("Usage: darky ssh <command> [options]\n");
    text.push_str("       darky sftp <command> [options]\n\n");
    text.push_str("Commands:\n");
    text.push_str(
        "  list                                  List bookmarked and ~/.ssh/config hosts\n",
    );
    text.push_str("  add NAME [--hostname H] [--user U] [--port P] [--identity FILE] [--sftp]\n");
    text.push_str("  remove NAME                           Remove a bookmark\n");
    text.push_str(
        "  import [FILE]                         Import concrete Host entries from ssh_config\n",
    );
    text.push_str("  command NAME [--sftp]                 Print the ssh/sftp command line\n");
    text.push_str("  connect NAME [--sftp]                 Launch ssh/sftp for a host\n");
    text
}

fn config_hosts(path: Option<&Path>) -> Vec<SshHost> {
    path.and_then(|path| std::fs::read_to_string(path).ok())
        .map(|raw| snippets::parse_ssh_config(&raw))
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
            other => return Err(format!("unknown add option: {other}")),
        }
        index += 1;
    }
    Ok(host)
}

/// Execute a parsed CLI request against explicit paths. Separated from
/// `run_cli` so unit tests never touch the user's real files or spawn ssh.
pub(crate) fn dispatch_cli(
    args: &[String],
    snippets_file: &Path,
    ssh_config: Option<&Path>,
) -> Option<CliOutcome> {
    let first = args.first()?;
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
            let raw = match std::fs::read_to_string(source) {
                Ok(raw) => raw,
                Err(err) => {
                    return Some(cli_error(format!(
                        "could not read {}: {err}",
                        source.display()
                    )))
                }
            };
            let imported = snippets::parse_ssh_config(&raw);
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
            })
        }
        other => Some(CliOutcome {
            code: 2,
            stdout: String::new(),
            stderr: format!("unknown ssh command: {other}\n{}", usage()),
            launch: None,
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

/// Entry point used by `main`: returns `None` if the desktop app should start.
pub fn run_cli(args: &[String]) -> Option<i32> {
    let snippets_file = snippets::snippets_path();
    let ssh_config = snippets::ssh_config_path();
    let outcome = dispatch_cli(args, &snippets_file, ssh_config.as_deref())?;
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
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn temp_paths(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir()
            .join("darky-cli-tests")
            .join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        (dir.join("snippets.json"), dir.join("ssh_config"))
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn add_list_command_remove_and_sftp() {
        let (snippets_file, ssh_config) = temp_paths("bookmarks");
        let add = dispatch_cli(
            &args(&[
                "ssh",
                "add",
                "prod",
                "--hostname",
                "prod.example.com",
                "--user",
                "deploy",
                "--port",
                "2222",
                "--identity",
                "~/.ssh/prod",
                "--sftp",
            ]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(add.code, 0, "{}", add.stderr);
        let listed =
            dispatch_cli(&args(&["ssh", "list"]), &snippets_file, Some(&ssh_config)).unwrap();
        assert!(listed
            .stdout
            .contains("prod\tdeploy@prod.example.com port=2222 sftp bookmark"));
        let command = dispatch_cli(
            &args(&["ssh", "command", "prod"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(
            command.stdout,
            "sftp -P 2222 -i ~/.ssh/prod -- deploy@prod.example.com\n"
        );
        let connect = dispatch_cli(
            &args(&["ssh", "connect", "prod"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(
            connect.launch.unwrap(),
            vec![
                "sftp",
                "-P",
                "2222",
                "-i",
                "~/.ssh/prod",
                "--",
                "deploy@prod.example.com"
            ]
        );
        let remove = dispatch_cli(
            &args(&["ssh", "remove", "prod"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(remove.code, 0);
        assert!(
            dispatch_cli(
                &args(&["ssh", "command", "prod"]),
                &snippets_file,
                Some(&ssh_config)
            )
            .unwrap()
            .code
                != 0
        );
        let _ = fs::remove_dir_all(snippets_file.parent().unwrap());
    }

    #[test]
    fn import_reads_concrete_ssh_config_hosts() {
        let (snippets_file, ssh_config) = temp_paths("import");
        fs::write(
            &ssh_config,
            "Host *\n  User nobody\nHost stage\n  HostName stage.example.com\n  User ops\n  Port 2200\n",
        )
        .unwrap();
        let imported = dispatch_cli(
            &args(&["sftp", "import", ssh_config.to_str().unwrap()]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(imported.code, 0, "{}", imported.stderr);
        assert!(imported.stdout.contains("imported 1 host"));
        let command = dispatch_cli(
            &args(&["sftp", "command", "stage"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(command.stdout, "sftp -P 2200 -- ops@stage.example.com\n");
        let data = snippets::load_snippets_from(&snippets_file);
        assert_eq!(data.ssh_hosts.len(), 1);
        assert!(data.ssh_hosts[0].bookmark);
        let _ = fs::remove_dir_all(snippets_file.parent().unwrap());
    }

    #[test]
    fn add_reports_updated_non_last_bookmark() {
        let (snippets_file, ssh_config) = temp_paths("update-bookmark");
        let first = dispatch_cli(
            &args(&["ssh", "add", "alpha", "--hostname", "alpha.example.com"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(first.code, 0, "{}", first.stderr);
        assert_eq!(first.stdout, "saved bookmark alpha\n");
        let second = dispatch_cli(
            &args(&["ssh", "add", "beta", "--hostname", "beta.example.com"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(second.code, 0, "{}", second.stderr);
        let updated = dispatch_cli(
            &args(&["sftp", "add", "alpha", "--hostname", "alpha2.example.com"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(updated.code, 0, "{}", updated.stderr);
        assert_eq!(updated.stdout, "saved bookmark alpha\n");
        let listed =
            dispatch_cli(&args(&["ssh", "list"]), &snippets_file, Some(&ssh_config)).unwrap();
        assert!(listed
            .stdout
            .contains("alpha\talpha2.example.com sftp bookmark"));
        let data = snippets::load_snippets_from(&snippets_file);
        assert_eq!(data.ssh_hosts.len(), 2);
        let _ = fs::remove_dir_all(snippets_file.parent().unwrap());
    }

    #[test]
    fn unknown_first_argument_defers_to_desktop() {
        assert!(dispatch_cli(&args(&["--version"]), Path::new("/tmp/nope"), None).is_none());
        assert!(dispatch_cli(&[], Path::new("/tmp/nope"), None).is_none());
    }
}
