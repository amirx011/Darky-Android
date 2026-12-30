use super::*;

/// Clipboard redirection policy for an RDP host. CLIPRDR is only attached when
/// the host explicitly opts in (`Enabled`) and Darky is in the foreground.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum RdpClipboardPolicy {
    #[default]
    Disabled,
    Enabled,
}

impl RdpClipboardPolicy {
    pub fn enabled(self) -> bool {
        matches!(self, Self::Enabled)
    }
}

/// Saved RDP endpoint for `xrdp` / `gnome-remote-desktop` / Windows hosts.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RdpHost {
    pub name: String,
    #[serde(default)]
    pub hostname: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub domain: Option<String>,
    /// Requested desktop width/height; defaults to 1280x800.
    #[serde(default)]
    pub width: Option<u16>,
    #[serde(default)]
    pub height: Option<u16>,
    /// Allow server-driven `DISP` dynamic resize (Android rotation, split-screen,
    /// soft keyboard) when true. Defaults to true.
    #[serde(default = "default_dynamic_resize")]
    pub dynamic_resize: bool,
    #[serde(default)]
    pub clipboard: RdpClipboardPolicy,
    /// Optional SSH bookmark/config host to tunnel the RDP connection through.
    #[serde(default)]
    pub ssh_host: Option<String>,
    /// Local loopback port for the SSH `-L` tunnel (chosen automatically if unset).
    #[serde(default)]
    pub ssh_local_port: Option<u16>,
    /// Forward to server name/id instead of `hostname` (for SSH-aliased hosts).
    #[serde(default)]
    pub ssh_remote_host: Option<String>,
}

pub(super) fn default_dynamic_resize() -> bool {
    true
}

impl Default for RdpHost {
    fn default() -> Self {
        Self {
            name: String::new(),
            hostname: None,
            port: None,
            username: None,
            domain: None,
            width: None,
            height: None,
            dynamic_resize: true,
            clipboard: RdpClipboardPolicy::Disabled,
            ssh_host: None,
            ssh_local_port: None,
            ssh_remote_host: None,
        }
    }
}

pub const DEFAULT_RDP_PORT: u16 = 3389;
pub const DEFAULT_RDP_WIDTH: u16 = 1280;
pub const DEFAULT_RDP_HEIGHT: u16 = 800;

impl RdpHost {
    pub fn effective_hostname(&self) -> &str {
        self.hostname
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| self.name.trim())
    }

    pub fn effective_port(&self) -> u16 {
        self.port
            .filter(|port| *port != 0)
            .unwrap_or(DEFAULT_RDP_PORT)
    }

    pub fn effective_username(&self) -> Option<&str> {
        self.username
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }

    pub fn effective_domain(&self) -> Option<&str> {
        self.domain
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }

    pub fn desktop_size(&self) -> (u16, u16) {
        (
            self.width.filter(|value| *value != 0).unwrap_or(DEFAULT_RDP_WIDTH),
            self.height.filter(|value| *value != 0).unwrap_or(DEFAULT_RDP_HEIGHT),
        )
    }

    /// Validate bookmark fields before saving or connecting.
    pub fn validate(&self) -> Result<(), String> {
        validate_ssh_token("host name", &self.name)?;
        if let Some(hostname) = self.hostname.as_deref() {
            if !hostname.trim().is_empty() {
                validate_ssh_token("hostname", hostname)?;
            }
        }
        if let Some(port) = self.port {
            if port == 0 {
                return Err("port must be between 1 and 65535".to_string());
            }
        }
        if let Some(username) = self.username.as_deref() {
            if !username.trim().is_empty() {
                validate_ssh_token("username", username)?;
            }
        }
        if let Some(domain) = self.domain.as_deref() {
            if !domain.trim().is_empty() {
                validate_ssh_token("domain", domain)?;
            }
        }
        for (label, value) in [("width", self.width), ("height", self.height)] {
            if let Some(value) = value {
                if value == 0 || value > 8192 {
                    return Err(format!("{label} must be between 1 and 8192"));
                }
            }
        }
        if let Some(ssh_host) = self.ssh_host.as_deref() {
            if ssh_host.trim().is_empty() {
                return Err("ssh host must not be empty".to_string());
            }
            validate_ssh_token("ssh host", ssh_host)?;
        }
        if let Some(port) = self.ssh_local_port {
            if port == 0 {
                return Err("ssh local port must be between 1 and 65535".to_string());
            }
        }
        if let Some(remote) = self.ssh_remote_host.as_deref() {
            if !remote.trim().is_empty() {
                validate_ssh_token("ssh remote host", remote)?;
            }
        }
        Ok(())
    }

    /// Safe loopback host to connect to: `127.0.0.1` when tunneled over SSH.
    pub fn connect_endpoint(&self) -> (String, u16) {
        if self.ssh_host.is_some() {
            let local_port = self.ssh_local_port.unwrap_or(DEFAULT_RDP_PORT);
            ("127.0.0.1".to_string(), local_port)
        } else {
            (self.effective_hostname().to_string(), self.effective_port())
        }
    }

    /// Build the local forward spec `127.0.0.1:<local>:<remote>:<rdp_port>`
    /// for SSH tunneling.
    pub fn ssh_forward_spec(&self, local_port: u16) -> Result<String, String> {
        if local_port == 0 {
            return Err("ssh local port must be between 1 and 65535".to_string());
        }
        let remote = self
            .ssh_remote_host
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| self.effective_hostname());
        validate_ssh_token("rdp host", remote)?;
        let remote = super::ssh::format_forward_host(remote);
        let spec = format!("127.0.0.1:{local_port}:{remote}:{}", self.effective_port());
        if !valid_local_forward_spec(&spec) {
            return Err(format!("invalid RDP tunnel forward: {spec:?}"));
        }
        Ok(spec)
    }
}
