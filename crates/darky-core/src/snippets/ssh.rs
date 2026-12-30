use super::*;

/// Darky-managed system-wide SSH defaults installed into the Android guest at
/// `/etc/ssh/ssh_config.d/10-darky.conf`. The drop-in keeps mobile connections
/// alive across network changes and reuses multiplexed sessions for a minute.
pub const DARKY_SSH_CONFIG: &str = concat!(
    "# Managed by Darky. Refreshed on guest runtime updates.\n",
    "Host *\n",
    "    ServerAliveInterval 30\n",
    "    ServerAliveCountMax 3\n",
    "    TCPKeepAlive yes\n",
    "    ControlMaster auto\n",
    "    ControlPath /tmp/ssh-%C\n",
    "    ControlPersist 60s\n",
);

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
    /// Launch `mosh` instead of plain `ssh` for interactive connections.
    #[serde(default)]
    pub use_mosh: bool,
    /// Local port forwards in `bind_port:host:host_port` or
    /// `bind_addr:port:host:port` form, emitted as `-L` options.
    #[serde(default)]
    pub local_forwards: Vec<String>,
    /// Dynamic SOCKS5 port emitted as `-D <port>`.
    #[serde(default)]
    pub dynamic_port: Option<u16>,
    /// Optional remote command passed to `ssh` (with `-t`) or `mosh`.
    #[serde(default)]
    pub remote_command: Option<String>,
}

pub(super) fn has_unsafe_chars(value: &str) -> bool {
    value.contains('\0') || value.chars().any(char::is_control)
}

pub(super) fn parse_port_text(text: &str) -> Option<u16> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse::<u16>().ok().filter(|port| *port != 0)
}

pub(super) fn valid_local_forward_spec(spec: &str) -> bool {
    if spec.is_empty()
        || spec.trim() != spec
        || has_unsafe_chars(spec)
        || spec.starts_with('-')
        || spec.chars().any(char::is_whitespace)
    {
        return false;
    }
    let Some(parts) = split_forward_tokens(spec) else {
        return false;
    };
    let validate_host = |host: &str| {
        if host.is_empty() || host.starts_with('-') || has_unsafe_chars(host) {
            return false;
        }
        if let Some(inner) = host.strip_prefix('[') {
            let Some(inner) = inner.strip_suffix(']') else {
                return false;
            };
            return !inner.is_empty() && inner.parse::<std::net::Ipv6Addr>().is_ok();
        }
        !host.contains('[') && !host.contains(']')
    };
    match parts.as_slice() {
        [bind_port, host, host_port] => {
            parse_port_text(bind_port).is_some()
                && validate_host(host)
                && parse_port_text(host_port).is_some()
        }
        [bind_addr, bind_port, host, host_port] => {
            validate_host(bind_addr)
                && parse_port_text(bind_port).is_some()
                && validate_host(host)
                && parse_port_text(host_port).is_some()
        }
        _ => false,
    }
}

fn split_forward_tokens(spec: &str) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_brackets = false;
    for ch in spec.chars() {
        if in_brackets {
            current.push(ch);
            if ch == ']' {
                in_brackets = false;
            }
            continue;
        }
        match ch {
            '[' => {
                if !current.is_empty() {
                    return None;
                }
                current.push(ch);
                in_brackets = true;
            }
            ']' => return None,
            ':' => {
                if current.is_empty() {
                    return None;
                }
                tokens.push(std::mem::take(&mut current));
            }
            _ => current.push(ch),
        }
    }
    if in_brackets || current.is_empty() {
        return None;
    }
    tokens.push(current);
    Some(tokens)
}

/// Bracket a bare IPv6 literal for SSH `-L` forward specifications.
pub(super) fn format_forward_host(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

pub(super) fn validate_ssh_token(label: &str, value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{label} must not be empty"));
    }
    if has_unsafe_chars(trimmed) || trimmed.bytes().any(|byte| byte.is_ascii_whitespace()) {
        return Err(format!("{label} contains control characters or whitespace"));
    }
    if trimmed.starts_with('-') {
        return Err(format!("{label} must not start with '-'"));
    }
    Ok(())
}

impl SshHost {
    /// Validate bookmark fields before saving/launching. Unsafe control
    /// characters, option-looking values and malformed forwards are rejected.
    pub fn validate(&self) -> Result<(), String> {
        validate_ssh_token("host name", &self.name)?;
        if let Some(hostname) = self.hostname.as_deref() {
            if !hostname.trim().is_empty() {
                validate_ssh_token("hostname", hostname)?;
            }
        }
        if let Some(user) = self.user.as_deref() {
            if !user.trim().is_empty() {
                validate_ssh_token("user", user)?;
            }
        }
        if let Some(port) = self.port {
            if port == 0 {
                return Err("port must be between 1 and 65535".to_string());
            }
        }
        if let Some(identity) = self.identity_file.as_deref() {
            if !identity.trim().is_empty() {
                if has_unsafe_chars(identity) {
                    return Err("identity file contains control characters".to_string());
                }
                if identity.trim_start().starts_with('-') {
                    return Err("identity file must not start with '-'".to_string());
                }
            }
        }
        for (index, spec) in self.local_forwards.iter().enumerate() {
            if !valid_local_forward_spec(spec) {
                return Err(format!("invalid local forward at index {index}: {spec:?}"));
            }
        }
        if let Some(port) = self.dynamic_port {
            if port == 0 {
                return Err("dynamic port must be between 1 and 65535".to_string());
            }
        }
        if let Some(command) = self.remote_command.as_deref() {
            if command.trim().is_empty() || has_unsafe_chars(command) {
                return Err("remote command must not be empty or contain control characters"
                    .to_string());
            }
        }
        Ok(())
    }

    /// Build the argument vector used to launch `ssh` without a shell.
    pub fn argv(&self) -> Vec<String> {
        self.argv_for(false)
    }

    /// Build the argument vector used to launch `sftp` without a shell.
    pub fn sftp_argv(&self) -> Vec<String> {
        self.argv_for(true)
    }

    /// Build the argument vector for either OpenSSH client (or `mosh` for
    /// interactive `ssh` connections when [`SshHost::use_mosh`] is set).
    pub fn argv_for(&self, sftp: bool) -> Vec<String> {
        let port = self.port.filter(|port| *port != 0);
        let identity = self
            .identity_file
            .as_deref()
            .map(str::trim)
            .filter(|value| {
                !value.is_empty() && !has_unsafe_chars(value) && !value.starts_with('-')
            });
        let raw_target = self
            .hostname
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty() && !has_unsafe_chars(value))
            .or_else(|| {
                (!self.name.trim().is_empty() && !has_unsafe_chars(&self.name))
                    .then_some(self.name.as_str())
            });
        let target = raw_target
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| {
                self.name
                    .chars()
                    .filter(|ch| *ch != '\0' && !ch.is_control())
                    .collect()
            });
        let user = self.user.as_deref().map(str::trim).filter(|value| {
            !value.is_empty() && !has_unsafe_chars(value) && !value.starts_with('-')
        });
        // Terminate option parsing so a host name starting with `-` can never
        // be interpreted as an ssh/sftp option or ProxyCommand.
        let target_arg = match user {
            Some(user) => format!("{user}@{target}"),
            None => target,
        };

        if sftp {
            let mut args: Vec<String> = vec!["sftp".into()];
            if let Some(port) = port {
                args.push("-P".into());
                args.push(port.to_string());
            }
            if let Some(identity) = identity {
                args.push("-i".into());
                args.push(identity.to_string());
            }
            args.push("--".into());
            args.push(target_arg);
            return args;
        }

        let forwards: Vec<&str> = self
            .local_forwards
            .iter()
            .map(String::as_str)
            .filter(|spec| valid_local_forward_spec(spec))
            .collect();
        let dynamic_port = self.dynamic_port.filter(|port| *port != 0);
        let remote_command = self
            .remote_command
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty() && !has_unsafe_chars(value));

        if self.use_mosh {
            let mut inner: Vec<String> = vec!["ssh".into()];
            if let Some(port) = port {
                inner.push("-p".into());
                inner.push(port.to_string());
            }
            if let Some(identity) = identity {
                inner.push("-i".into());
                inner.push(identity.to_string());
            }
            for spec in forwards {
                inner.push("-L".into());
                inner.push(spec.to_string());
            }
            if let Some(port) = dynamic_port {
                inner.push("-D".into());
                inner.push(port.to_string());
            }
            let ssh_command = inner
                .iter()
                .map(|part| shell_quote(part))
                .collect::<Vec<_>>()
                .join(" ");
            let mut args: Vec<String> = vec![
                "mosh".into(),
                format!("--ssh={ssh_command}"),
                "--".into(),
                target_arg,
            ];
            if let Some(command) = remote_command {
                args.push("--".into());
                args.push(command.to_string());
            }
            args
        } else {
            let mut args: Vec<String> = vec!["ssh".into()];
            if let Some(port) = port {
                args.push("-p".into());
                args.push(port.to_string());
            }
            if let Some(identity) = identity {
                args.push("-i".into());
                args.push(identity.to_string());
            }
            for spec in forwards {
                args.push("-L".into());
                args.push(spec.to_string());
            }
            if let Some(port) = dynamic_port {
                args.push("-D".into());
                args.push(port.to_string());
            }
            if remote_command.is_some() {
                args.push("-t".into());
            }
            args.push("--".into());
            args.push(target_arg);
            if let Some(command) = remote_command {
                args.push(command.to_string());
            }
            args
        }
    }

    /// Build a non-interactive `ssh -N -L` argv that forwards a local RDP port
    /// to `rdp_host:rdp_port` through this SSH host. Used to tunnel RDP over SSH.
    pub fn rdp_tunnel_argv(
        &self,
        local_port: u16,
        rdp_host: &str,
        rdp_port: u16,
    ) -> Result<Vec<String>, String> {
        self.validate()?;
        if local_port == 0 || rdp_port == 0 {
            return Err("tunnel ports must be between 1 and 65535".to_string());
        }
        validate_ssh_token("rdp host", rdp_host)?;
        let forward_host = format_forward_host(rdp_host);
        let forward = format!("127.0.0.1:{local_port}:{forward_host}:{rdp_port}");
        if !valid_local_forward_spec(&forward) {
            return Err(format!("invalid RDP tunnel forward: {forward:?}"));
        }
        let port = self.port.filter(|port| *port != 0);
        let identity = self
            .identity_file
            .as_deref()
            .map(str::trim)
            .filter(|value| {
                !value.is_empty() && !has_unsafe_chars(value) && !value.starts_with('-')
            });
        let target = self
            .hostname
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty() && !has_unsafe_chars(value))
            .unwrap_or(self.name.trim());
        let user = self.user.as_deref().map(str::trim).filter(|value| {
            !value.is_empty() && !has_unsafe_chars(value) && !value.starts_with('-')
        });
        let target_arg = match user {
            Some(user) => format!("{user}@{target}"),
            None => target.to_string(),
        };
        let mut args: Vec<String> = vec!["ssh".into(), "-N".into()];
        if let Some(port) = port {
            args.push("-p".into());
            args.push(port.to_string());
        }
        if let Some(identity) = identity {
            args.push("-i".into());
            args.push(identity.to_string());
        }
        args.push("-o".into());
        args.push("BatchMode=yes".into());
        args.push("-o".into());
        args.push("ExitOnForwardFailure=yes".into());
        args.push("-L".into());
        args.push(forward);
        args.push("--".into());
        args.push(target_arg);
        Ok(args)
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

pub(super) fn shell_quote(value: &str) -> String {
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-./:@~".contains(c))
    {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}
