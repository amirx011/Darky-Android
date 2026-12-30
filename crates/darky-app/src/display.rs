//! Shared local Wayland display runtime: embedded compositor lifecycle plus
//! lazy XWayland spawning for the Android guest and desktop builds.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use darky_display::{DisplayConfig, DisplayFrame, DisplayServerHandle};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Child;
#[cfg(not(target_os = "android"))]
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};

pub(crate) const WAYLAND_DISPLAY_NAME: &str = "wayland-0";
pub(crate) const XAUTHORITY_NAME: &str = "Xauthority";
const RUNTIME_SUBDIR: &str = "run";
const DEFAULT_WIDTH: u32 = 1280;
const DEFAULT_HEIGHT: u32 = 800;
const XWAYLAND_DISPLAY: &str = ":0";

pub(crate) struct DisplayRuntime {
    handle: DisplayServerHandle,
    runtime_dir: PathBuf,
    xwayland: Mutex<Option<Child>>,
}

impl DisplayRuntime {
    pub(crate) fn handle(&self) -> &DisplayServerHandle {
        &self.handle
    }
}

static RUNTIME: OnceLock<Mutex<Option<Arc<DisplayRuntime>>>> = OnceLock::new();
type WakeCallback = Arc<dyn Fn() + Send + Sync>;

static WAKE: OnceLock<Mutex<Option<WakeCallback>>> = OnceLock::new();

fn runtime_slot() -> &'static Mutex<Option<Arc<DisplayRuntime>>> {
    RUNTIME.get_or_init(|| Mutex::new(None))
}

fn wake_slot() -> &'static Mutex<Option<WakeCallback>> {
    WAKE.get_or_init(|| Mutex::new(None))
}

/// Register a callback invoked whenever a guest surface commits a frame.
pub(crate) fn set_wake_callback(callback: WakeCallback) {
    if let Ok(mut slot) = wake_slot().lock() {
        *slot = Some(callback);
    }
}

/// Directory holding the Wayland socket and Xauthority cookie. On Android this
/// is the host `<files>/apps/run` directory bound to guest `/run/darky`; on
/// desktop it lives under `$XDG_RUNTIME_DIR/darky`.
pub(crate) fn default_runtime_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    if let Some(apps) = darky_core::pty::android_guest_host_apps() {
        return apps.join(RUNTIME_SUBDIR);
    }
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("darky");
        }
    }
    std::env::temp_dir().join("darky-runtime")
}

/// When `runtime_dir` is `<apps>/run` (the Android bind-mounted layout), add a
/// relative alias `<apps>/<name> -> run/<name>` so guest `/run/darky/<name>`
/// resolves even if a client canonicalises paths through the bind root.
pub(crate) fn create_guest_alias(runtime_dir: &Path, name: &str) {
    if runtime_dir.file_name().and_then(|part| part.to_str()) != Some(RUNTIME_SUBDIR) {
        return;
    }
    let Some(apps) = runtime_dir.parent() else {
        return;
    };
    let alias = apps.join(name);
    let _ = fs::remove_file(&alias);
    if let Err(err) = symlink(format!("{RUNTIME_SUBDIR}/{name}"), &alias) {
        eprintln!(
            "darky: could not create display alias {}: {err}",
            alias.display()
        );
    }
}

fn remove_guest_alias(runtime_dir: &Path, name: &str) {
    if runtime_dir.file_name().and_then(|part| part.to_str()) != Some(RUNTIME_SUBDIR) {
        return;
    }
    if let Some(apps) = runtime_dir.parent() {
        let _ = fs::remove_file(apps.join(name));
    }
}

pub(crate) fn current() -> Option<Arc<DisplayRuntime>> {
    runtime_slot()
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(Arc::clone))
}

pub(crate) fn is_running() -> bool {
    current().is_some()
}

pub(crate) fn snapshot() -> Option<Arc<DisplayFrame>> {
    current().map(|runtime| runtime.handle.snapshot())
}

/// Start (or resize) the embedded Wayland compositor. Idempotent.
pub(crate) fn start(width: u32, height: u32) -> Result<Arc<DisplayRuntime>, String> {
    let width = width.max(1);
    let height = height.max(1);
    let slot = runtime_slot();
    let mut guard = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(runtime) = guard.as_ref() {
        runtime.handle.set_output_size(width, height, 1);
        return Ok(Arc::clone(runtime));
    }
    let runtime_dir = default_runtime_dir();
    let socket_path = runtime_dir.join(WAYLAND_DISPLAY_NAME);
    let mut config = DisplayConfig::new(&socket_path, width, height);
    config.wake = wake_slot()
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().map(Arc::clone));
    let handle = darky_display::start_server(config)?;
    create_guest_alias(&runtime_dir, WAYLAND_DISPLAY_NAME);
    darky_core::pty::set_android_display_enabled(true);
    let runtime = Arc::new(DisplayRuntime {
        handle,
        runtime_dir,
        xwayland: Mutex::new(None),
    });
    *guard = Some(Arc::clone(&runtime));
    Ok(runtime)
}

/// Start the display server with the default logical size.
pub(crate) fn start_default() -> Result<Arc<DisplayRuntime>, String> {
    start(DEFAULT_WIDTH, DEFAULT_HEIGHT)
}

/// Stop XWayland (if running) and the embedded compositor, removing sockets,
/// aliases and the Xauthority cookie.
pub(crate) fn stop() {
    let runtime = runtime_slot()
        .lock()
        .ok()
        .and_then(|mut guard| guard.take());
    if let Some(runtime) = runtime {
        stop_xwayland_child(&runtime);
        runtime.handle.stop();
        let _ = fs::remove_file(runtime.runtime_dir.join(XAUTHORITY_NAME));
        remove_guest_alias(&runtime.runtime_dir, WAYLAND_DISPLAY_NAME);
        remove_guest_alias(&runtime.runtime_dir, XAUTHORITY_NAME);
    }
    darky_core::pty::set_android_xwayland_enabled(false);
    darky_core::pty::set_android_display_enabled(false);
}

/// Human-readable status for `darky display status`.
pub(crate) fn status() -> String {
    let Some(runtime) = current() else {
        return "display: stopped".to_string();
    };
    let frame = runtime.handle.snapshot();
    let clients = runtime.handle.client_count();
    let xwayland = xwayland_status(&runtime);
    format!(
        "display: running\nsocket: {}\nsize: {}x{}\nclients: {}\nxwayland: {}",
        runtime.handle.socket_path().display(),
        frame.width,
        frame.height,
        clients,
        xwayland
    )
}

fn xwayland_status(runtime: &DisplayRuntime) -> String {
    let mut slot = runtime
        .xwayland
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(child) = slot.as_mut() else {
        return "stopped".to_string();
    };
    match child.try_wait() {
        Ok(None) => format!("running (pid {})", child.id()),
        Ok(Some(status)) => {
            *slot = None;
            darky_core::pty::set_android_xwayland_enabled(false);
            format!("stopped (exited: {status})")
        }
        Err(_) => {
            *slot = None;
            darky_core::pty::set_android_xwayland_enabled(false);
            "stopped".to_string()
        }
    }
}

/// Generate a random MIT-MAGIC-COOKIE-1 Xauthority file with mode `0600`.
pub(crate) fn write_xauthority(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    let cookie = random_cookie();
    let mut out = Vec::new();
    // FamilyWild (0xFFFF), empty address, display "0".
    out.extend_from_slice(&0xFFFFu16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.push(b'0');
    let name = b"MIT-MAGIC-COOKIE-1";
    out.extend_from_slice(&(name.len() as u16).to_be_bytes());
    out.extend_from_slice(name);
    out.extend_from_slice(&(cookie.len() as u16).to_be_bytes());
    out.extend_from_slice(&cookie);
    let _ = fs::remove_file(path);
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|err| format!("could not create Xauthority file {}: {err}", path.display()))?;
    file.write_all(&out)
        .map_err(|err| format!("could not write Xauthority file {}: {err}", path.display()))?;
    let _ = file.sync_all();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|err| format!("could not chmod Xauthority file {}: {err}", path.display()))?;
    Ok(())
}

fn random_cookie() -> [u8; 16] {
    let mut cookie = [0u8; 16];
    if let Ok(mut file) = fs::File::open("/dev/urandom") {
        use std::io::Read;
        if file.read_exact(&mut cookie).is_ok() {
            return cookie;
        }
    }
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9_7f4a_7c15)
        ^ (std::process::id() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut state = seed | 1;
    for chunk in cookie.chunks_mut(8) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let bytes = state.to_le_bytes();
        let len = chunk.len();
        chunk.copy_from_slice(&bytes[..len]);
    }
    cookie
}

fn xwayland_args(auth_path: &Path) -> Vec<String> {
    vec![
        XWAYLAND_DISPLAY.to_string(),
        "-noreset".to_string(),
        "-auth".to_string(),
        auth_path.to_string_lossy().into_owned(),
    ]
}

/// Remove a stale X display lock/socket left in the guest `/tmp` bind after a
/// killed Xwayland or a previous app process. Only called when Darky owns `:0`.
fn remove_stale_xwayland_files(tmp: &Path) {
    let _ = fs::remove_file(tmp.join(".X0-lock"));
    let _ = fs::remove_file(tmp.join(".X11-unix").join("X0"));
}

#[cfg(target_os = "android")]
fn clear_android_xwayland_files() {
    if let Some(tmp) = darky_core::pty::android_guest_host_tmp() {
        remove_stale_xwayland_files(&tmp);
    }
}

fn spawn_xwayland(runtime_dir: &Path) -> Result<Child, String> {
    let xauthority = runtime_dir.join(XAUTHORITY_NAME);
    write_xauthority(&xauthority)?;
    create_guest_alias(runtime_dir, XAUTHORITY_NAME);
    #[cfg(target_os = "android")]
    {
        if let Some(rootfs) = darky_core::pty::android_guest_host_rootfs() {
            if !rootfs.join("usr/bin/Xwayland").is_file() {
                return Err(
                    "xwayland is not installed in the guest (run: darky install-pack gui)"
                        .to_string(),
                );
            }
        }
        // Rootless Xwayland expects a compositor-side X11 window manager;
        // Darky runs it rootful instead, where it presents one fullscreen
        // xdg_toplevel surface for the whole X screen. `-auth` is required so
        // clients exporting XAUTHORITY can authenticate, and stale lock/socket
        // files from a killed app process must be cleared before spawning.
        clear_android_xwayland_files();
        let guest_auth = format!("{}/{}", darky_core::pty::GUEST_RUN, XAUTHORITY_NAME);
        let mut argv = vec!["/usr/bin/Xwayland".to_string()];
        argv.extend(xwayland_args(Path::new(&guest_auth)));
        darky_core::pty::spawn_android_guest_background(&argv)
    }
    #[cfg(not(target_os = "android"))]
    {
        let mut command = std::process::Command::new("Xwayland");
        command
            .args(xwayland_args(&xauthority))
            .env("DISPLAY", XWAYLAND_DISPLAY)
            .env("XAUTHORITY", &xauthority)
            .env("XDG_RUNTIME_DIR", runtime_dir)
            .env("WAYLAND_DISPLAY", WAYLAND_DISPLAY_NAME)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command.spawn().map_err(|err| {
            format!(
                "could not start Xwayland (install `xwayland` or run `darky install-pack gui`): {err}"
            )
        })
    }
}

/// Lazily start XWayland `:0` bridged into the Wayland compositor.
pub(crate) fn start_xwayland() -> Result<String, String> {
    let runtime = match current() {
        Some(runtime) => runtime,
        None => start_default()?,
    };
    let mut slot = runtime
        .xwayland
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(child) = slot.as_mut() {
        match child.try_wait() {
            Ok(None) => return Ok("xwayland: already running".to_string()),
            _ => {
                *slot = None;
                darky_core::pty::set_android_xwayland_enabled(false);
            }
        }
    }
    darky_core::pty::set_android_xwayland_enabled(true);
    match spawn_xwayland(&runtime.runtime_dir) {
        Ok(child) => {
            *slot = Some(child);
            Ok(format!(
                "xwayland: started on {XWAYLAND_DISPLAY} (XAUTHORITY={})",
                runtime.runtime_dir.join(XAUTHORITY_NAME).display()
            ))
        }
        Err(err) => {
            darky_core::pty::set_android_xwayland_enabled(false);
            Err(err)
        }
    }
}

fn stop_xwayland_child(runtime: &DisplayRuntime) {
    let mut slot = runtime
        .xwayland
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(mut child) = slot.take() {
        darky_core::pty::terminate_android_guest_background(&mut child);
    }
    #[cfg(target_os = "android")]
    clear_android_xwayland_files();
}

/// Stop XWayland and clear the Xauthority cookie while keeping Wayland alive.
pub(crate) fn stop_xwayland() {
    if let Some(runtime) = current() {
        stop_xwayland_child(&runtime);
        let _ = fs::remove_file(runtime.runtime_dir.join(XAUTHORITY_NAME));
        remove_guest_alias(&runtime.runtime_dir, XAUTHORITY_NAME);
    }
    darky_core::pty::set_android_xwayland_enabled(false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "darky-display-test-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn xauthority_file_is_private_and_contains_mit_magic_cookie() {
        let dir = temp_dir("xauth");
        let path = dir.join("Xauthority");
        write_xauthority(&path).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[0..2], &[0xFF, 0xFF]);
        assert_eq!(&bytes[2..4], &[0, 0]);
        assert_eq!(&bytes[4..6], &[0, 1]);
        assert_eq!(bytes[6], b'0');
        let name_len = u16::from_be_bytes([bytes[7], bytes[8]]) as usize;
        assert_eq!(&bytes[9..9 + name_len], b"MIT-MAGIC-COOKIE-1");
        let cookie_len =
            u16::from_be_bytes([bytes[9 + name_len], bytes[10 + name_len]]) as usize;
        assert_eq!(cookie_len, 16);
        assert_eq!(bytes.len(), 11 + name_len + 16);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn guest_alias_links_apps_root_to_run_subdir() {
        let dir = temp_dir("alias");
        let run = dir.join("apps").join("run");
        fs::create_dir_all(&run).unwrap();
        create_guest_alias(&run, "wayland-0");
        let alias = dir.join("apps").join("wayland-0");
        let target = fs::read_link(&alias).unwrap();
        assert_eq!(target, PathBuf::from("run/wayland-0"));
        remove_guest_alias(&run, "wayland-0");
        assert!(!alias.exists() && fs::symlink_metadata(&alias).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_reports_stopped_when_no_runtime_exists() {
        // Only valid when no other test started the global runtime.
        if current().is_none() {
            let status = status();
            assert!(status.starts_with("display: stopped"), "{status}");
        }
    }

    #[test]
    fn xwayland_args_use_rootful_auth_without_rootless() {
        let args = xwayland_args(Path::new("/run/darky/Xauthority"));
        assert_eq!(
            args,
            vec![
                ":0".to_string(),
                "-noreset".to_string(),
                "-auth".to_string(),
                "/run/darky/Xauthority".to_string(),
            ]
        );
        assert!(!args.iter().any(|arg| arg == "-rootless"));
    }

    #[test]
    fn stale_xwayland_lock_and_socket_are_removed() {
        let dir = temp_dir("stale-x11");
        fs::create_dir_all(dir.join(".X11-unix")).unwrap();
        let lock = dir.join(".X0-lock");
        let socket = dir.join(".X11-unix").join("X0");
        let other = dir.join("keep");
        fs::write(&lock, b"123\n").unwrap();
        fs::write(&socket, b"").unwrap();
        fs::write(&other, b"keep").unwrap();
        remove_stale_xwayland_files(&dir);
        assert!(!lock.exists());
        assert!(!socket.exists());
        assert!(other.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
