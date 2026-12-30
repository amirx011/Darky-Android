use crate::*;
use darky_core::snippets::{RdpHost, SshHost};
use darky_rdp::credentials::RdpCredentials;
use darky_rdp::scancodes::MouseButton as RdpMouseButton;
use darky_rdp::session::{RdpSession, RdpSessionConfig, TofuChallenge};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

pub(crate) struct RdpLaunch {
    pub(crate) session: RdpSession,
    pub(crate) tunnel: Option<RdpTunnel>,
}

pub(crate) type RdpLaunchReceiver = std::sync::mpsc::Receiver<Result<RdpLaunch, String>>;

pub(crate) fn spawn_rdp_launch(
    config: RdpSessionConfig,
    argv: Vec<String>,
    wake: Arc<dyn Fn() + Send + Sync>,
) -> Result<RdpLaunchReceiver, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("darky-rdp-launch".to_string())
        .spawn(move || {
            let result = (|| {
                let tunnel = spawn_rdp_tunnel(&argv)?;
                let session = RdpSession::spawn(config)?;
                Ok(RdpLaunch {
                    session,
                    tunnel: Some(tunnel),
                })
            })();
            let _ = tx.send(result);
            wake();
        })
        .map_err(|err| format!("could not start RDP launcher: {err}"))?;
    Ok(rx)
}

/// Child `ssh -N -L` process backing an RDP-over-SSH tunnel. Killing the
/// child on drop guarantees the tunnel never outlives its RDP tab.
pub(crate) struct RdpTunnel {
    child: std::process::Child,
}

impl Drop for RdpTunnel {
    fn drop(&mut self) {
        #[cfg(target_os = "android")]
        darky_core::pty::terminate_android_guest_background(&mut self.child);
        #[cfg(not(target_os = "android"))]
        {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Per-tab state for an RDP session pane.
#[derive(Default)]
pub(crate) struct RdpTabState {
    /// Active bookmark/host metadata for this session (credentials are never
    /// persisted in the session snapshot).
    pub(crate) host: Option<RdpHost>,
    pub(crate) session: Option<RdpSession>,
    pub(crate) status: String,
    pub(crate) error: String,
    pub(crate) connected: bool,
    /// Pending TOFU certificate decision and the synchronous reply channel.
    pub(crate) pending_tofu: Option<(TofuChallenge, Sender<bool>)>,
    /// Set when the tab closes so a blocked TOFU prompt can abort promptly.
    pub(crate) close_flag: Option<std::sync::Arc<AtomicBool>>,
    /// Optional SSH tunnel child process tied to this tab.
    pub(crate) tunnel: Option<RdpTunnel>,
    /// Background tunnel/session launcher result for this tab.
    pub(crate) launch: Option<RdpLaunchReceiver>,
}

/// Password buffer for the credential modal backed by `zeroize`.
#[derive(Default)]
pub(crate) struct RdpPassword(darky_rdp::credentials::SecretBuffer);

impl RdpPassword {
    pub(crate) fn push_str(&mut self, text: &str) {
        self.0.push_str(text);
    }

    pub(crate) fn pop(&mut self) -> Option<char> {
        self.0.pop()
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn into_credentials(
        mut self,
        username: &str,
        domain: Option<&str>,
    ) -> RdpCredentials {
        RdpCredentials::new(username, domain.map(str::to_string), self.0.take())
    }
}

pub(crate) struct RdpCredentialPrompt {
    pub(crate) host: RdpHost,
    pub(crate) username: String,
    pub(crate) domain: String,
    pub(crate) password: RdpPassword,
    pub(crate) focus: RdpCredentialField,
    pub(crate) reconnect_tab_id: Option<usize>,
}

pub(super) fn rdp_field_next(field: RdpCredentialField) -> RdpCredentialField {
    match field {
        RdpCredentialField::Username => RdpCredentialField::Domain,
        RdpCredentialField::Domain => RdpCredentialField::Password,
        RdpCredentialField::Password => RdpCredentialField::Username,
    }
}

pub(super) fn rdp_field_prev(field: RdpCredentialField) -> RdpCredentialField {
    match field {
        RdpCredentialField::Username => RdpCredentialField::Password,
        RdpCredentialField::Domain => RdpCredentialField::Username,
        RdpCredentialField::Password => RdpCredentialField::Domain,
    }
}

pub(crate) fn rdp_mouse_button(button: MouseButton) -> Option<RdpMouseButton> {
    match button {
        MouseButton::Left => Some(RdpMouseButton::Left),
        MouseButton::Right => Some(RdpMouseButton::Right),
        MouseButton::Middle => Some(RdpMouseButton::Middle),
        _ => None,
    }
}

pub(crate) fn rdp_pixel_coord(value: f32, max: u32) -> u16 {
    let max = max.saturating_sub(1).min(u16::MAX as u32) as f32;
    value.round().clamp(0.0, max) as u16
}

/// Reserve an ephemeral loopback port for an SSH `-L` RDP tunnel. The
/// listener is closed immediately; the tunnel process binds the port next.
pub(crate) fn allocate_ephemeral_local_port() -> Result<u16, String> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
        .map_err(|err| format!("could not allocate local tunnel port: {err}"))?;
    let port = listener
        .local_addr()
        .map_err(|err| format!("could not read local tunnel port: {err}"))?
        .port();
    drop(listener);
    Ok(port)
}

/// Plan a host's optional SSH RDP tunnel, allocating an ephemeral loopback
/// port when the bookmark does not pin one. Never mutates `host`.
pub(crate) fn plan_rdp_connection(
    host: &RdpHost,
    ssh_hosts: &[SshHost],
) -> Result<Option<(u16, Vec<String>)>, String> {
    if host.ssh_host.is_none() {
        return Ok(None);
    }
    let ephemeral = if host.ssh_local_port.is_some() {
        None
    } else {
        Some(allocate_ephemeral_local_port()?)
    };
    plan_rdp_tunnel(host, ssh_hosts, ephemeral)
}

/// Build the SSH tunnel command for an RDP host. Uses the configured local
/// port when set, otherwise the supplied ephemeral port.
pub(crate) fn plan_rdp_tunnel(
    host: &RdpHost,
    ssh_hosts: &[SshHost],
    ephemeral_port: Option<u16>,
) -> Result<Option<(u16, Vec<String>)>, String> {
    let Some(ssh_name) = host.ssh_host.as_deref() else {
        return Ok(None);
    };
    let ssh_host = ssh_hosts
        .iter()
        .find(|candidate| candidate.name == ssh_name)
        .ok_or_else(|| format!("unknown SSH host for RDP tunnel: {ssh_name}"))?;
    let local_port = host
        .ssh_local_port
        .filter(|port| *port != 0)
        .or(ephemeral_port.filter(|port| *port != 0))
        .ok_or_else(|| "missing local port for SSH RDP tunnel".to_string())?;
    let remote = host
        .ssh_remote_host
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| host.effective_hostname());
    let argv = ssh_host.rdp_tunnel_argv(local_port, remote, host.effective_port())?;
    Ok(Some((local_port, argv)))
}

fn spawn_rdp_tunnel(argv: &[String]) -> Result<RdpTunnel, String> {
    if argv.is_empty() {
        return Err("empty SSH tunnel command".to_string());
    }
    #[cfg(target_os = "android")]
    let mut child = darky_core::pty::spawn_android_guest_background(argv)
        .map_err(|err| format!("could not start SSH RDP tunnel: {err}"))?;
    #[cfg(not(target_os = "android"))]
    let mut child = {
        let program = &argv[0];
        std::process::Command::new(program)
            .args(&argv[1..])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|err| format!("could not start SSH RDP tunnel: {err}"))?
    };
    let local_port = tunnel_local_port(argv).unwrap_or(0);
    if local_port != 0 {
        if let Err(err) = wait_for_tunnel_ready(&mut child, local_port) {
            #[cfg(target_os = "android")]
            darky_core::pty::terminate_android_guest_background(&mut child);
            #[cfg(not(target_os = "android"))]
            {
                let _ = child.kill();
                let _ = child.wait();
            }
            return Err(err);
        }
    }
    Ok(RdpTunnel { child })
}

fn tunnel_local_port(argv: &[String]) -> Option<u16> {
    let index = argv.iter().position(|arg| arg == "-L")?;
    let spec = argv.get(index + 1)?;
    let mut parts = spec.split(':');
    let _bind = parts.next()?;
    parts.next()?.parse().ok()
}

pub(super) fn wait_for_tofu_reply(
    wait: &std::sync::mpsc::Receiver<bool>,
    close_flag: &AtomicBool,
) -> bool {
    loop {
        match wait.recv_timeout(Duration::from_millis(25)) {
            Ok(answer) => return answer,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if close_flag.load(Ordering::SeqCst) {
                    return false;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// Close an RDP tab's session, pending TOFU prompt and SSH tunnel without
/// touching the UI thread's event loop. Safe to call from teardown paths where
/// a background TOFU thread may be blocked waiting for a reply.
pub(crate) fn close_rdp_tab_state(rdp: &mut RdpTabState) {
    if let Some(flag) = rdp.close_flag.take() {
        flag.store(true, Ordering::SeqCst);
    }
    if let Some((_, tx)) = rdp.pending_tofu.take() {
        let _ = tx.send(false);
    }
    if let Some(session) = rdp.session.take() {
        let _ = session.close();
        if let Err(err) = session.join() {
            eprintln!("darky: RDP session join failed: {err}");
        }
    }
    rdp.tunnel.take();
    rdp.launch.take();
}

/// Wait briefly for a freshly spawned SSH tunnel to listen on the local RDP
/// port. Fails fast if the child exits early.
pub(super) fn wait_for_tunnel_ready(
    child: &mut std::process::Child,
    local_port: u16,
) -> Result<(), String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("SSH RDP tunnel exited early: {status}"));
        }
        if std::net::TcpStream::connect_timeout(
            &std::net::SocketAddr::from(([127, 0, 0, 1], local_port)),
            Duration::from_millis(100),
        )
        .is_ok()
        {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!("SSH RDP tunnel exited early: {status}"));
            }
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err(format!(
                "SSH RDP tunnel did not listen on 127.0.0.1:{local_port} in time"
            ));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

