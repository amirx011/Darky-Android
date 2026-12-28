use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const GUEST_ROOT: &str = "/";
pub const GUEST_HOME: &str = "/root";
pub const GUEST_STORAGE: &str = "/sdcard";
pub const GUEST_PREFIX: &str = "/usr";
pub const GUEST_RUN: &str = "/run/darky";
pub const GUEST_CACHE: &str = "/var/cache/darky";

static ANDROID_STORAGE_ACCESS: AtomicBool = AtomicBool::new(false);
static NEXT_MANAGER_INSTANCE: AtomicU64 = AtomicU64::new(0);

/// Record whether Android shared storage (`/sdcard`) is currently accessible.
/// Stored in an atomic rather than `std::env::set_var` so Android lifecycle
/// callbacks can update it safely while PTY, helper and render threads run.
pub fn set_android_storage_access(allowed: bool) {
    ANDROID_STORAGE_ACCESS.store(allowed, Ordering::Release);
}

/// Whether Android shared storage access has been reported as granted.
pub fn android_storage_access() -> bool {
    ANDROID_STORAGE_ACCESS.load(Ordering::Acquire)
}

/// Whether the Android build is running inside its bundled Debian guest.
pub fn android_guest_active() -> bool {
    cfg!(target_os = "android")
        && std::env::var("DARKY_ANDROID_GUEST")
            .map(|value| value == "debian")
            .unwrap_or(false)
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn android_guest_host_prefix() -> Option<PathBuf> {
    env_path("DARKY_ANDROID_GUEST_PREFIX")
}

pub fn android_guest_host_home() -> Option<PathBuf> {
    env_path("DARKY_ANDROID_GUEST_HOME").or_else(|| env_path("HOME"))
}

pub fn android_guest_host_apps() -> Option<PathBuf> {
    env_path("DARKY_ANDROID_GUEST_APPS")
}

pub fn android_guest_host_cache() -> Option<PathBuf> {
    env_path("DARKY_ANDROID_GUEST_CACHE")
}

pub fn android_guest_host_tmp() -> Option<PathBuf> {
    env_path("DARKY_ANDROID_GUEST_TMP")
}

pub fn android_guest_host_rootfs() -> Option<PathBuf> {
    env_path("DARKY_ANDROID_GUEST_ROOTFS")
}

/// Start new tabs in Android's shared storage only when the app has shared
/// storage access and `/sdcard` exists; otherwise stay in the guest home so
/// fresh Android 11+ installs never open a permission-denied directory.
pub fn android_guest_default_cwd() -> &'static str {
    default_guest_cwd(
        android_storage_access(),
        Path::new(GUEST_STORAGE).symlink_metadata().is_ok(),
    )
}

pub(crate) fn default_guest_cwd(storage_access: bool, sdcard_present: bool) -> &'static str {
    if storage_access && sdcard_present {
        GUEST_STORAGE
    } else {
        GUEST_HOME
    }
}

/// Android exposes the same app data directory under both `/data/data` and
/// `/data/user/0`. Normalize the alias so host-path comparisons keep working
/// even when environment paths and Java/NDK paths disagree.
fn canonical_android_data_path(path: &Path) -> PathBuf {
    match path.strip_prefix("/data/user/0") {
        Ok(rest) => {
            let mut canonical = PathBuf::from("/data/data");
            canonical.push(rest);
            canonical
        }
        Err(_) => path.to_path_buf(),
    }
}

fn map_host_to_guest(path: &Path, root: &Path, guest: &str) -> Option<String> {
    let rest = path.strip_prefix(root).ok()?;
    if rest.as_os_str().is_empty() {
        Some(guest.to_string())
    } else if guest == "/" {
        Some(format!("/{}", rest.to_string_lossy()))
    } else {
        Some(format!("{guest}/{}", rest.to_string_lossy()))
    }
}

/// Translate a host path inside Darky's private data directory to the path
/// the guest userland sees through proot binds.
pub fn host_to_guest(path: &Path) -> String {
    let path = canonical_android_data_path(path);
    if let Some(rootfs) = android_guest_host_rootfs() {
        let rootfs = canonical_android_data_path(&rootfs);
        if let Some(mapped) = map_host_to_guest(&path, &rootfs, GUEST_ROOT) {
            return mapped;
        }
    }
    if let Some(cache) = android_guest_host_cache() {
        let cache = canonical_android_data_path(&cache);
        if let Some(mapped) = map_host_to_guest(&path, &cache, GUEST_CACHE) {
            return mapped;
        }
    }
    if let Some(home) = android_guest_host_home() {
        let home = canonical_android_data_path(&home);
        if let Some(mapped) = map_host_to_guest(&path, &home, GUEST_HOME) {
            return mapped;
        }
    }
    if let Some(apps) = android_guest_host_apps() {
        let apps = canonical_android_data_path(&apps);
        if let Some(mapped) = map_host_to_guest(&path, &apps, GUEST_RUN) {
            return mapped;
        }
    }
    if let Some(tmp) = android_guest_host_tmp() {
        let tmp = canonical_android_data_path(&tmp);
        if let Some(mapped) = map_host_to_guest(&path, &tmp, "/tmp") {
            return mapped;
        }
    }
    if let Some(data) = env_path("DARKY_ANDROID_DATA") {
        let data = canonical_android_data_path(&data);
        for sub in ["files", "cache"] {
            let host = data.join(sub);
            for alias in ["/data/data/dev.darky.darky", "/data/user/0/dev.darky.darky"] {
                let guest = format!("{alias}/{sub}");
                if let Some(mapped) = map_host_to_guest(&path, &host, &guest) {
                    return mapped;
                }
            }
        }
    }
    path.to_string_lossy().into_owned()
}

/// Lexically normalize a guest path, resolving `.` and `..` relative to `/`
/// so path mappings can never escape their configured guest prefix.
fn normalize_guest_path(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for component in path.split('/') {
        match component {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

fn guest_path_map(path: &str, host: Option<PathBuf>, guest: &str) -> Option<PathBuf> {
    let host = host?;
    if path == guest {
        return Some(host);
    }
    if path == "/" {
        return None;
    }
    path.strip_prefix(guest)
        .and_then(|rest| rest.strip_prefix('/'))
        .map(|rest| host.join(rest))
}

/// Translate a guest path to its real host location for filesystem checks.
pub fn guest_to_host(path: &str) -> PathBuf {
    let normalized = normalize_guest_path(path);
    let trimmed = normalized.trim_end_matches('/');
    let trimmed = if trimmed.is_empty() { "/" } else { trimmed };
    if let Some(host) = guest_path_map(trimmed, android_guest_host_cache(), GUEST_CACHE) {
        return host;
    }
    if let Some(host) = guest_path_map(trimmed, android_guest_host_home(), GUEST_HOME) {
        return host;
    }
    if let Some(host) = guest_path_map(trimmed, android_guest_host_apps(), GUEST_RUN) {
        return host;
    }
    if let Some(host) = guest_path_map(trimmed, android_guest_host_tmp(), "/tmp") {
        return host;
    }
    if let Some(tmp) = android_guest_host_tmp() {
        if let Some(host) = guest_path_map(trimmed, Some(tmp.join("shm")), "/dev/shm") {
            return host;
        }
    }
    for root in [
        "/sdcard",
        "/storage",
        "/mnt",
        "/system",
        "/apex",
        "/vendor",
        "/product",
        "/system_ext",
        "/odm",
    ] {
        if trimmed == root
            || trimmed
                .strip_prefix(root)
                .is_some_and(|rest| rest.starts_with('/'))
        {
            // These guest directories are host binds, so their host path is
            // identical to the guest path.
            return PathBuf::from(trimmed);
        }
    }
    if let Some(data) = env_path("DARKY_ANDROID_DATA") {
        for sub in ["files", "cache"] {
            let host = data.join(sub);
            for alias in ["/data/data/dev.darky.darky", "/data/user/0/dev.darky.darky"] {
                let guest = format!("{alias}/{sub}");
                if let Some(host) = guest_path_map(trimmed, Some(host.clone()), &guest) {
                    return host;
                }
            }
        }
    }
    if trimmed == "/" {
        if let Some(rootfs) = android_guest_host_rootfs() {
            return rootfs;
        }
    }
    if trimmed.starts_with('/') {
        if let Some(rootfs) = android_guest_host_rootfs() {
            return rootfs.join(trimmed.trim_start_matches('/'));
        }
    }
    PathBuf::from(trimmed)
}

fn guest_shell_exists(path: &str) -> bool {
    guest_to_host(path).is_file()
}

fn guest_shell_path(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let direct = trimmed.trim_end_matches('/');
    if direct.starts_with('/') && guest_shell_exists(direct) {
        return Some(if direct.is_empty() {
            "/".to_string()
        } else {
            direct.to_string()
        });
    }
    let name = Path::new(trimmed).file_name()?.to_str()?;
    if name.is_empty() {
        return None;
    }
    [format!("/usr/bin/{name}"), format!("/bin/{name}")]
        .into_iter()
        .find(|guest| guest_shell_exists(guest))
}

/// Resolve a shell path or name inside the Android guest rootfs. Returns
/// `None` on desktop or when the guest executable is missing.
pub fn android_guest_shell(value: &str) -> Option<String> {
    if !android_guest_active() {
        return None;
    }
    guest_shell_path(value)
}

fn android_guest_shell_from_link() -> Option<String> {
    let home = android_guest_host_home()?;
    let target = std::fs::read_link(home.join(".config/darky/shell")).ok()?;
    guest_shell_path(&target.to_string_lossy())
}

/// Whether `cwd` points at an existing directory, translated through the
/// guest binds when active.
pub fn cwd_exists(cwd: &str) -> bool {
    if android_guest_active() {
        // Guest paths like /root or /sdcard must be translated first; checking
        // the raw host path can succeed for an unrelated directory.
        guest_to_host(cwd).is_dir()
    } else {
        Path::new(cwd).is_dir()
    }
}

/// Point `~/.config/darky/shell` at the selected guest shell, or remove it.
/// No-op on desktop.
pub fn set_android_guest_shell(shell: Option<&str>) {
    if !android_guest_active() {
        return;
    }
    let Some(home) = android_guest_host_home() else {
        return;
    };
    let dir = home.join(".config/darky");
    let link = dir.join("shell");
    let wanted = shell.and_then(guest_shell_path);
    if let Some(target) = wanted {
        let _ = std::fs::create_dir_all(&dir);
        if std::fs::read_link(&link).ok().as_deref() == Some(Path::new(&target)) {
            return;
        }
        let _ = std::fs::remove_file(&link);
        #[cfg(unix)]
        {
            let _ = std::os::unix::fs::symlink(&target, &link);
        }
    } else if link.is_symlink() || link.exists() {
        let _ = std::fs::remove_file(&link);
    }
}

fn guest_path_for_cwd(cwd: Option<&str>) -> Option<String> {
    let raw = cwd?.trim();
    if raw.is_empty() {
        return None;
    }
    let candidate = Path::new(raw);
    if raw.starts_with('/') {
        if guest_to_host(raw).is_dir() {
            let trimmed = raw.trim_end_matches('/');
            return Some(if trimmed.is_empty() {
                "/".to_string()
            } else {
                trimmed.to_string()
            });
        }
        if candidate.is_dir() {
            return Some(host_to_guest(candidate));
        }
        return None;
    }
    candidate.is_dir().then(|| host_to_guest(candidate))
}

/// Normalise a Java/Android timezone ID into a value glibc's `tzset` accepts.
/// Android usually reports an IANA name such as `Asia/Tehran`, but some
/// devices only expose fixed offsets such as `GMT+03:30`. POSIX offsets have
/// the opposite sign and need a bracketed name, so convert them explicitly.
pub fn normalize_timezone_id(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > 64 || value.contains("..") {
        return None;
    }
    let offset = value
        .strip_prefix("GMT")
        .or_else(|| value.strip_prefix("UTC"))
        .map(str::trim);
    if let Some(rest) = offset {
        if rest.is_empty() {
            return Some("UTC".to_string());
        }
        let sign = match rest.as_bytes()[0] {
            b'+' => 1i32,
            b'-' => -1,
            _ => return None,
        };
        let digits: String = rest[1..].chars().filter(|c| *c != ':').collect();
        if digits.is_empty() || digits.len() > 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let (hours, minutes) = match digits.len() {
            1 | 2 => (digits.parse::<i32>().ok()?, 0),
            3 => (
                digits[..1].parse::<i32>().ok()?,
                digits[1..].parse::<i32>().ok()?,
            ),
            4 => (
                digits[..2].parse::<i32>().ok()?,
                digits[2..].parse::<i32>().ok()?,
            ),
            _ => return None,
        };
        if hours > 14 || minutes >= 60 {
            return None;
        }
        let total = sign * (hours * 60 + minutes);
        let posix = -total;
        let p_sign = if posix >= 0 { '+' } else { '-' };
        let abs = posix.abs();
        let label_sign = if sign > 0 { '+' } else { '-' };
        return Some(format!(
            "<{label_sign}{:02}{:02}>{p_sign}{:02}:{:02}",
            hours,
            minutes,
            abs / 60,
            abs % 60
        ));
    }
    let valid = value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'+' | b'-'));
    if valid {
        Some(value.to_string())
    } else {
        None
    }
}

fn guest_timezone() -> Option<String> {
    std::env::var("DARKY_ANDROID_TIMEZONE")
        .ok()
        .and_then(|value| normalize_timezone_id(&value))
        .or_else(|| {
            std::env::var("TZ")
                .ok()
                .and_then(|value| normalize_timezone_id(&value))
        })
}

pub fn android_guest_env(term: &str, colorfgbg: &str, shell: &str) -> Vec<(String, String)> {
    let shell = if shell.trim().is_empty() {
        "/bin/bash"
    } else {
        shell.trim()
    };
    let mut env = vec![
        ("HOME".to_string(), GUEST_HOME.to_string()),
        ("PREFIX".to_string(), GUEST_PREFIX.to_string()),
        (
            "PATH".to_string(),
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin".to_string(),
        ),
        ("TMPDIR".to_string(), "/tmp".to_string()),
        ("USER".to_string(), "root".to_string()),
        ("LOGNAME".to_string(), "root".to_string()),
        ("SHELL".to_string(), shell.to_string()),
        ("LANG".to_string(), "C.UTF-8".to_string()),
        ("TERM".to_string(), term.to_string()),
        ("COLORTERM".to_string(), "truecolor".to_string()),
        ("TERM_PROGRAM".to_string(), "darky".to_string()),
        (
            "TERM_PROGRAM_VERSION".to_string(),
            env!("CARGO_PKG_VERSION").to_string(),
        ),
        ("COLORFGBG".to_string(), colorfgbg.to_string()),
        ("ANDROID_ROOT".to_string(), "/system".to_string()),
        ("ANDROID_DATA".to_string(), "/data".to_string()),
        ("EXTERNAL_STORAGE".to_string(), "/sdcard".to_string()),
        ("DARKY_ANDROID".to_string(), "1".to_string()),
        ("DARKY_ANDROID_GUEST".to_string(), "debian".to_string()),
        (
            "DARKY_ANDROID_SOCKET".to_string(),
            "/run/darky/am.sock".to_string(),
        ),
    ];
    if let Some(zone) = guest_timezone() {
        env.push(("TZ".to_string(), zone));
    }
    env
}

pub fn android_guest_bind_args() -> Vec<OsString> {
    let mut args = Vec::new();
    let push_bind = |args: &mut Vec<OsString>, source: &Path, target: &str| {
        args.push(OsString::from(format!(
            "--bind={}:{}",
            source.to_string_lossy(),
            target
        )));
    };
    // These paths may not exist yet while the background extractor is still
    // unpacking the rootfs, but proot itself only runs after the launch
    // wrapper sees the ready marker, by which time they all exist.
    if let Some(home) = android_guest_host_home() {
        push_bind(&mut args, &home, GUEST_HOME);
    }
    if let Some(apps) = android_guest_host_apps() {
        push_bind(&mut args, &apps, GUEST_RUN);
    }
    if let Some(tmp) = android_guest_host_tmp() {
        push_bind(&mut args, &tmp, "/tmp");
    }
    if let Some(cache) = android_guest_host_cache() {
        push_bind(&mut args, &cache, GUEST_CACHE);
    }
    if let Some(data) = env_path("DARKY_ANDROID_DATA") {
        // Only expose the app's shared storage subdirectories, never
        // shared_prefs/databases where tokens and private state live.
        for sub in ["files", "cache"] {
            let source = data.join(sub);
            for alias in ["/data/data/dev.darky.darky", "/data/user/0/dev.darky.darky"] {
                push_bind(&mut args, &source, &format!("{alias}/{sub}"));
            }
        }
    }
    for dir in [
        "/dev",
        "/proc",
        "/sys",
        "/system",
        "/apex",
        "/vendor",
        "/product",
        "/system_ext",
        "/odm",
        "/storage",
        "/sdcard",
        "/mnt",
    ] {
        let path = Path::new(dir);
        // Use symlink_metadata so bind-mounted/symlinked directories such as
        // /sdcard still bind even when their target is currently unavailable.
        if path.symlink_metadata().is_ok() {
            push_bind(&mut args, path, dir);
        }
    }
    if let Some(tmp) = android_guest_host_tmp() {
        let shm = tmp.join("shm");
        let _ = std::fs::create_dir_all(&shm);
        push_bind(&mut args, &shm, "/dev/shm");
    }
    args
}

type AndroidGuestLaunch = (Vec<OsString>, Vec<(String, String)>, PathBuf);

/// Build the host argv/env/cwd for invoking a guest program through the
/// bundled proot. The wrapper waits for background rootfs extraction.
pub fn android_guest_launch_parts(
    cwd_guest: Option<&str>,
    term: &str,
    colorfgbg: &str,
    shell: &str,
    guest_argv: &[String],
) -> Result<AndroidGuestLaunch, String> {
    android_guest_launch_parts_env(cwd_guest, term, colorfgbg, shell, guest_argv, &[])
}

#[allow(clippy::too_many_arguments)]
pub fn android_guest_launch_parts_env(
    cwd_guest: Option<&str>,
    term: &str,
    colorfgbg: &str,
    shell: &str,
    guest_argv: &[String],
    extra_env: &[(String, String)],
) -> Result<AndroidGuestLaunch, String> {
    let runtime = android_guest_host_prefix()
        .ok_or_else(|| "Android guest runtime is not configured".to_string())?;
    let home = android_guest_host_home()
        .ok_or_else(|| "Android guest home is not configured".to_string())?;
    let rootfs = android_guest_host_rootfs()
        .ok_or_else(|| "Android guest rootfs is not configured".to_string())?;
    let tmp = android_guest_host_tmp().unwrap_or_else(|| home.join("../tmp"));
    let wrapper = env_path("DARKY_ANDROID_GUEST_LAUNCH")
        .ok_or_else(|| "Android guest launch wrapper is not configured".to_string())?;
    // Android 10+ blocks executing app-data files for targetSdk >= 29, so the
    // proot binary, its loader and libtalloc ship as native libraries.
    let native_lib_dir = env_path("DARKY_ANDROID_NATIVE_LIB_DIR");
    let proot = native_lib_dir
        .as_ref()
        .map(|dir| dir.join("libdarky_proot.so"))
        .unwrap_or_else(|| runtime.join("bin/proot"));
    let loader = native_lib_dir
        .as_ref()
        .map(|dir| dir.join("libdarky_proot_loader.so"))
        .unwrap_or_else(|| runtime.join("libexec/proot/loader"));
    let mut library_path = Vec::new();
    if let Some(dir) = &native_lib_dir {
        library_path.push(dir.to_string_lossy().into_owned());
    }
    library_path.push(runtime.join("lib").to_string_lossy().into_owned());
    let library_path = library_path.join(":");
    let cwd = cwd_guest
        .map(str::to_string)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| android_guest_default_cwd().to_string());

    let mut argv: Vec<OsString> = vec![
        OsString::from("/system/bin/sh"),
        wrapper.into_os_string(),
        proot.into_os_string(),
        OsString::from("--kill-on-exit"),
        OsString::from("--link2symlink"),
        OsString::from("--root-id"),
        OsString::from(format!("--rootfs={}", rootfs.to_string_lossy())),
        OsString::from(format!("--cwd={cwd}")),
    ];
    argv.extend(android_guest_bind_args());
    argv.push(OsString::from("/usr/bin/env"));
    argv.push(OsString::from("-i"));
    for (key, value) in android_guest_env(term, colorfgbg, shell) {
        argv.push(OsString::from(format!("{key}={value}")));
    }
    for (key, value) in extra_env {
        if !key.contains('=') && !key.contains('\0') && !value.contains('\0') {
            argv.push(OsString::from(format!("{key}={value}")));
        }
    }
    for arg in guest_argv {
        argv.push(OsString::from(arg));
    }

    let mut env = vec![
        ("SHELL".to_string(), "/system/bin/sh".to_string()),
        (
            "PATH".to_string(),
            "/system/bin:/system/xbin:/product/bin:/apex/com.android.runtime/bin".to_string(),
        ),
        ("HOME".to_string(), home.to_string_lossy().into_owned()),
        ("TMPDIR".to_string(), tmp.to_string_lossy().into_owned()),
        ("LD_LIBRARY_PATH".to_string(), library_path),
        (
            "PROOT_LOADER".to_string(),
            loader.to_string_lossy().into_owned(),
        ),
        (
            "PROOT_TMP_DIR".to_string(),
            tmp.to_string_lossy().into_owned(),
        ),
    ];
    env.shrink_to_fit();
    let host_cwd = if home.is_dir() {
        home
    } else {
        PathBuf::from("/")
    };
    Ok((argv, env, host_cwd))
}

/// Spawn a non-interactive command inside the Android guest with piped output.
pub fn spawn_android_guest_command(guest_argv: &[String]) -> Result<std::process::Child, String> {
    if !android_guest_active() {
        return Err("Android guest mode is not active".to_string());
    }
    let shell = PtyManager::resolve_shell(None);
    let (argv, env, cwd) = android_guest_launch_parts(
        Some(GUEST_HOME),
        "darky-256color",
        "15;0",
        &shell,
        guest_argv,
    )?;
    let mut cmd = std::process::Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .current_dir(cwd)
        .env_clear()
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for (key, value) in env {
        cmd.env(key, value);
    }
    cmd.spawn()
        .map_err(|err| format!("could not run Android guest command: {err}"))
}

/// Run a non-interactive command inside the Android guest and capture output.
pub fn run_android_guest(guest_argv: &[String]) -> Result<std::process::Output, String> {
    spawn_android_guest_command(guest_argv)?
        .wait_with_output()
        .map_err(|err| format!("could not run Android guest command: {err}"))
}

/// Events sent from a PTY session to the UI.
#[derive(Clone, Debug)]
pub enum PtyEvent {
    Data { data: Vec<u8> },
    Exit { code: Option<i32> },
    Error { message: String },
}

struct PtySession {
    master: Box<dyn MasterPty + Send>,
    writer: Sender<Vec<u8>>,
    child: Arc<Mutex<Box<dyn Child + Send + Sync>>>,
    pid: Option<u32>,
    reaped: bool,
    last_cwd: PathBuf,
    /// Unique environment marker inherited by every process spawned in this
    /// session, including detached `setsid` jobs that leave the process tree.
    tag: String,
}

/// Owns every live PTY session in the app.
pub struct PtyManager {
    instance: u64,
    next_id: AtomicU32,
    sessions: Mutex<HashMap<u32, PtySession>>,
}

impl Default for PtyManager {
    fn default() -> Self {
        Self::new()
    }
}

impl PtyManager {
    pub fn new() -> Self {
        Self {
            instance: NEXT_MANAGER_INSTANCE.fetch_add(1, Ordering::Relaxed) + 1,
            next_id: AtomicU32::new(0),
            sessions: Mutex::new(HashMap::new()),
        }
    }

    /// Resolve the shell command the same way for spawning and for diagnostics.
    pub fn resolve_shell(shell: Option<&str>) -> String {
        if android_guest_active() {
            if let Some(value) = shell.map(str::trim).filter(|value| !value.is_empty()) {
                if let Some(path) = guest_shell_path(value) {
                    return path;
                }
            }
            if let Some(path) = android_guest_shell_from_link() {
                return path;
            }
            for fallback in ["/bin/bash", "/bin/sh"] {
                if guest_shell_exists(fallback) {
                    return fallback.to_string();
                }
            }
            return "/bin/bash".to_string();
        }
        shell
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                std::env::var("SHELL")
                    .ok()
                    .filter(|value| !value.is_empty())
            })
            .unwrap_or_else(|| {
                if cfg!(target_os = "android") {
                    "/system/bin/sh".to_string()
                } else {
                    "/bin/bash".to_string()
                }
            })
    }

    pub fn resolve_cwd(cwd: Option<&str>) -> PathBuf {
        if android_guest_active() {
            if let Some(path) = guest_path_for_cwd(cwd) {
                return PathBuf::from(path);
            }
            return PathBuf::from(android_guest_default_cwd());
        }
        cwd.map(str::trim)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_dir())
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
                    .filter(|path| path.is_dir())
            })
            .unwrap_or_else(|| {
                if cfg!(target_os = "android") {
                    PathBuf::from("/system/bin")
                } else {
                    PathBuf::from("/")
                }
            })
    }

    pub fn initial_cwd(cwd: Option<&str>) -> String {
        Self::resolve_cwd(cwd).to_string_lossy().into_owned()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn<F>(
        &self,
        shell: Option<String>,
        cwd: Option<String>,
        command: Option<Vec<String>>,
        env: Vec<(String, String)>,
        cols: u16,
        rows: u16,
        pixel_width: u16,
        pixel_height: u16,
        light_theme: bool,
        on_event: F,
    ) -> Result<u32, String>
    where
        F: Fn(PtyEvent) + Send + 'static,
    {
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: rows.max(2),
                cols: cols.max(2),
                pixel_width,
                pixel_height,
            })
            .map_err(|err| format!("could not open PTY: {err}"))?;

        // Make the line discipline treat input as UTF-8 so erase (`^?`)
        // removes a whole code point instead of one byte (for example Persian
        // or emoji input through the IME).
        #[cfg(any(target_os = "linux", target_os = "android"))]
        if let Some(fd) = pair.master.as_raw_fd() {
            // SAFETY: `fd` is borrowed from the live `PtyPair` master for this
            // block. `termios` is zero-initialized (valid for libc::termios),
            // `tcgetattr` either fills it or fails (checked before mutation),
            // and `tcsetattr` reads the initialized struct with a valid fd.
            unsafe {
                let mut termios: libc::termios = std::mem::zeroed();
                if libc::tcgetattr(fd, &mut termios) == 0 {
                    termios.c_iflag |= libc::IUTF8 as libc::tcflag_t;
                    let _ = libc::tcsetattr(fd, libc::TCSANOW, &termios);
                }
            }
        }

        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let tag = format!("{}-{}-{id}", std::process::id(), self.instance);
        let shell_option = shell.clone();
        let shell = Self::resolve_shell(shell.as_deref());
        let colorfgbg = if light_theme { "0;15" } else { "15;0" };
        let resolved_cwd = Self::resolve_cwd(cwd.as_deref());
        let profile_command: Option<Vec<String>> = command
            .map(|cmd| {
                cmd.into_iter()
                    .filter(|a| !a.contains('\0'))
                    .collect::<Vec<_>>()
            })
            .filter(|cmd| !cmd.is_empty());
        let extra_env = env
            .into_iter()
            .filter(|(k, v)| !k.is_empty() && !k.contains('=') && !v.contains('\0'))
            .collect::<Vec<_>>();
        let cmd = if android_guest_active() {
            if shell_option
                .as_deref()
                .map(str::trim)
                .is_some_and(|value| !value.is_empty())
            {
                set_android_guest_shell(Some(&shell));
            }
            let guest_argv = profile_command
                .clone()
                .unwrap_or_else(|| vec![shell.clone(), "-l".to_string()]);
            let (argv, env, host_cwd) = android_guest_launch_parts_env(
                Some(&resolved_cwd.to_string_lossy()),
                "darky-256color",
                colorfgbg,
                &shell,
                &guest_argv,
                &extra_env,
            )?;
            let mut builder = CommandBuilder::from_argv(argv);
            builder.env_clear();
            for (key, value) in env {
                builder.env(key, value);
            }
            builder.env("DARKY_PTY_TAG", &tag);
            builder.cwd(host_cwd);
            builder
        } else {
            let mut cmd = match &profile_command {
                Some(argv) => {
                    let mut builder = CommandBuilder::new(&argv[0]);
                    for arg in &argv[1..] {
                        builder.arg(arg);
                    }
                    builder
                }
                None => CommandBuilder::new(&shell),
            };
            cmd.env("TERM", "darky-256color");
            cmd.env("COLORTERM", "truecolor");
            cmd.env("TERM_PROGRAM", "darky");
            cmd.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
            cmd.env("COLORFGBG", colorfgbg);
            for (key, value) in &extra_env {
                cmd.env(key, value);
            }
            cmd.env("DARKY_PTY_TAG", &tag);
            cmd.cwd(&resolved_cwd);
            cmd
        };

        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|err| format!("could not start shell: {err}"))?;
        drop(pair.slave);

        let mut reader = match pair.master.try_clone_reader() {
            Ok(reader) => reader,
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("could not read from PTY: {err}"));
            }
        };
        let mut writer = match pair.master.take_writer() {
            Ok(writer) => writer,
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("could not write to PTY: {err}"));
            }
        };
        let pid = child.process_id();
        let child = Arc::new(Mutex::new(child));

        // Unbounded queue: the writer thread applies backpressure all the way
        // to the PTY without the UI thread dropping input when the channel
        // would otherwise be full (e.g. large bracketed pastes).
        let (writer_tx, writer_rx) = std::sync::mpsc::channel::<Vec<u8>>();
        if let Err(err) = thread::Builder::new()
            .name(format!("darky-pty-writer-{id}"))
            .spawn(move || {
                while let Ok(data) = writer_rx.recv() {
                    if writer
                        .write_all(&data)
                        .and_then(|_| writer.flush())
                        .is_err()
                    {
                        break;
                    }
                }
            })
        {
            if let Ok(mut child) = child.lock() {
                let _ = child.kill();
                let _ = child.wait();
            }
            return Err(format!("could not start PTY writer: {err}"));
        }
        let reader_child = Arc::clone(&child);
        if let Err(err) = thread::Builder::new()
            .name(format!("darky-pty-{id}"))
            .spawn(move || {
                let mut buf = [0u8; 8192];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            on_event(PtyEvent::Data {
                                data: buf[..n].to_vec(),
                            });
                        }
                        Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                        Err(err) => {
                            #[cfg(unix)]
                            let is_pty_eof = err.raw_os_error() == Some(libc::EIO);
                            #[cfg(not(unix))]
                            let is_pty_eof = false;
                            if err.kind() != ErrorKind::UnexpectedEof && !is_pty_eof {
                                on_event(PtyEvent::Error {
                                    message: err.to_string(),
                                });
                            }
                            break;
                        }
                    }
                }
                // The PTY closes when the tracee shell exits, which can be
                // before proot itself has finished. Wait for the child we
                // spawned so the reported exit status is proot's real code.
                // Never hold the child mutex across a blocking wait: the UI
                // thread needs it to reap or signal the session in close_all()/
                // reap_session()/exit_code(). Poll try_wait() in a short lock
                // scope instead.
                let code = loop {
                    match reader_child.lock() {
                        Ok(mut child) => match child.try_wait() {
                            Ok(Some(status)) => break Some(status.exit_code() as i32),
                            Ok(None) => {}
                            Err(_) => break None,
                        },
                        Err(_) => break None,
                    }
                    thread::sleep(Duration::from_millis(15));
                };
                on_event(PtyEvent::Exit { code });
            })
        {
            if let Ok(mut child) = child.lock() {
                let _ = child.kill();
                let _ = child.wait();
            }
            return Err(format!("could not start PTY reader: {err}"));
        }

        let mut sessions = self.sessions.lock().map_err(|_| "PTY lock poisoned")?;
        sessions.insert(
            id,
            PtySession {
                master: pair.master,
                writer: writer_tx,
                child,
                pid,
                reaped: false,
                last_cwd: resolved_cwd,
                tag,
            },
        );
        Ok(id)
    }

    /// Current working directory of the shell process (Linux `/proc`, with a
    /// cached fallback for exited or non-Linux processes).
    pub fn cwd(&self, id: u32) -> Result<String, String> {
        let mut sessions = self.sessions.lock().map_err(|_| "PTY lock poisoned")?;
        let session = sessions.get_mut(&id).ok_or("unknown terminal session")?;
        if let Some(pid) = session.pid {
            if let Some(path) = read_session_cwd(pid) {
                session.last_cwd = path;
            }
        }
        Ok(session.last_cwd.to_string_lossy().into_owned())
    }

    /// Whether the PTY line discipline currently has IXON enabled (Ctrl+S
    /// pauses output, Ctrl+Q resumes it).
    #[cfg(unix)]
    pub fn flow_control_enabled(&self, id: u32) -> bool {
        let Ok(sessions) = self.sessions.lock() else {
            return false;
        };
        let Some(session) = sessions.get(&id) else {
            return false;
        };
        let Some(fd) = session.master.as_raw_fd() else {
            return false;
        };
        // SAFETY: `fd` is a live fd borrowed from `session.master` under the
        // sessions lock. Zeroed `termios` is a valid out-parameter for
        // `tcgetattr`; it is only read if the call succeeds.
        let mut termios: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(fd, &mut termios) } != 0 {
            return false;
        }
        (termios.c_iflag & libc::IXON) != 0
    }

    #[cfg(not(unix))]
    pub fn flow_control_enabled(&self, _id: u32) -> bool {
        false
    }

    /// Whether the PTY line discipline has `IUTF8` enabled.
    #[cfg(unix)]
    pub fn utf8_input_enabled(&self, id: u32) -> bool {
        let Ok(sessions) = self.sessions.lock() else {
            return false;
        };
        let Some(session) = sessions.get(&id) else {
            return false;
        };
        let Some(fd) = session.master.as_raw_fd() else {
            return false;
        };
        // SAFETY: `fd` is a live fd borrowed from `session.master` under the
        // sessions lock. Zeroed `termios` is a valid out-parameter for
        // `tcgetattr`; it is only read if the call succeeds.
        let mut termios: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(fd, &mut termios) } != 0 {
            return false;
        }
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            (termios.c_iflag & libc::IUTF8 as libc::tcflag_t) != 0
        }
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        {
            false
        }
    }

    pub fn write(&self, id: u32, data: &str) -> Result<(), String> {
        self.write_bytes(id, data.as_bytes())
    }

    /// Queue raw bytes (keyboard input, terminal replies, bracketed paste) for
    /// a dedicated writer thread, so a shell that stops reading never blocks
    /// the UI thread.
    pub fn write_bytes(&self, id: u32, data: &[u8]) -> Result<(), String> {
        let writer = {
            let sessions = self.sessions.lock().map_err(|_| "PTY lock poisoned")?;
            let session = sessions.get(&id).ok_or("unknown terminal session")?;
            session.writer.clone()
        };
        writer
            .send(data.to_vec())
            .map_err(|err| format!("could not write to terminal: {err}"))
    }

    /// Blocking variant for background relays (ZModem protocol stream) that
    /// must not drop bytes when the writer queue is full.
    pub fn write_bytes_blocking(&self, id: u32, data: &[u8]) -> Result<(), String> {
        let writer = {
            let sessions = self.sessions.lock().map_err(|_| "PTY lock poisoned")?;
            let session = sessions.get(&id).ok_or("unknown terminal session")?;
            session.writer.clone()
        };
        writer
            .send(data.to_vec())
            .map_err(|err| format!("could not write to terminal: {err}"))
    }

    pub fn resize(
        &self,
        id: u32,
        cols: u16,
        rows: u16,
        pixel_width: u16,
        pixel_height: u16,
    ) -> Result<(), String> {
        let sessions = self.sessions.lock().map_err(|_| "PTY lock poisoned")?;
        let session = sessions.get(&id).ok_or("unknown terminal session")?;
        session
            .master
            .resize(PtySize {
                rows: rows.max(2),
                cols: cols.max(2),
                pixel_width,
                pixel_height,
            })
            .map_err(|err| format!("could not resize terminal: {err}"))
    }

    /// Close a session without stalling the UI: drop the PTY master and send
    /// SIGHUP immediately, then reap and escalate to SIGKILL on a background
    /// thread if the shell or any descendant job does not exit.
    pub fn close(&self, id: u32) -> Result<(), String> {
        let session = {
            let mut sessions = self.sessions.lock().map_err(|_| "PTY lock poisoned")?;
            sessions.remove(&id)
        };
        if let Some(session) = session {
            let targets = collect_close_targets(&session);
            // Close our ends first so the child sees EOF/HUP immediately.
            drop(session.writer);
            drop(session.master);
            send_close_signal(&targets, libc_sighup());
            let child = session.child;
            let pid = session.pid;
            let reaped = session.reaped;
            let _ = thread::Builder::new()
                .name("darky-pty-reap".into())
                .spawn(move || {
                    reap_session(child, pid, reaped, targets, Duration::from_millis(500))
                });
        }
        Ok(())
    }

    /// Exit status of the child, if it has already finished.
    pub fn exit_code(&self, id: u32) -> Option<i32> {
        let mut sessions = self.sessions.lock().ok()?;
        let session = sessions.get_mut(&id)?;
        let status = session
            .child
            .lock()
            .ok()
            .and_then(|mut child| child.try_wait().ok().flatten());
        if status.is_some() {
            session.reaped = true;
            session.pid = None;
        }
        status.map(|s| s.exit_code() as i32)
    }

    pub fn close_all(&self) {
        let drained: Vec<PtySession> = match self.sessions.lock() {
            Ok(mut sessions) => sessions.drain().map(|(_, session)| session).collect(),
            Err(_) => Vec::new(),
        };
        let mut live_children = Vec::with_capacity(drained.len());
        for session in drained {
            let targets = collect_close_targets(&session);
            drop(session.writer);
            drop(session.master);
            if session.reaped {
                send_close_signal(&targets, libc_sigkill());
                continue;
            }
            send_close_signal(&targets, libc_sighup());
            live_children.push((session.child, session.pid, session.reaped, targets));
        }
        let deadline = Instant::now() + Duration::from_millis(500);
        while !live_children.is_empty() && Instant::now() < deadline {
            live_children.retain(|(child, pid, _, targets)| {
                let child_alive = match child.lock() {
                    Ok(mut child) => matches!(child.try_wait(), Ok(None)),
                    Err(_) => false,
                };
                child_alive || close_targets_any_alive(targets, *pid)
            });
            if !live_children.is_empty() {
                thread::sleep(Duration::from_millis(15));
            }
        }
        for (child_handle, pid, reaped, targets) in live_children {
            // `portable_pty`'s kill() sends SIGHUP and then sleeps for up to
            // 200 ms before escalating, so use SIGKILL directly here to keep
            // the shared deadline for every session. Signal by pid before
            // acquiring the child mutex to reap it.
            send_close_signal(&targets, libc_sigkill());
            if !reaped {
                if let Some(pid) = pid {
                    if pid > 1 && pid <= i32::MAX as u32 {
                        signal_pid_and_group(pid, libc_sigkill());
                    }
                }
            }
            let kill_deadline = Instant::now() + Duration::from_millis(250);
            loop {
                let done = match child_handle.lock() {
                    Ok(mut child) => match child.try_wait() {
                        Ok(Some(_)) => true,
                        Ok(None) => false,
                        Err(_) => true,
                    },
                    Err(_) => true,
                };
                if done || Instant::now() >= kill_deadline {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            #[cfg(not(unix))]
            if let Ok(mut child) = child_handle.lock() {
                let _ = child.kill();
            }
            #[cfg(unix)]
            if pid.is_none() {
                if let Ok(mut child) = child_handle.lock() {
                    let _ = child.kill();
                }
            }
        }
    }
}

/// Signal one process and its process group.
#[cfg(unix)]
fn signal_pid_and_group(pid: u32, signal: i32) {
    if pid > 1 && pid <= i32::MAX as u32 {
        let pid = pid as i32;
        let own_pid = std::process::id() as i32;
        // SAFETY: `getpgrp()` takes no pointers and always has a defined
        // process-group result; the guards below exclude pid 1/self/own group
        // and the pid fits in i32. `kill` is passed only validated process ids
        // or negated process-group ids, and errors are ignored intentionally.
        let own_pgrp = unsafe { libc::getpgrp() };
        // SAFETY: see above; no memory is accessed through these calls.
        unsafe {
            if pid != own_pid && pid != own_pgrp {
                libc::kill(-pid, signal);
            }
            if pid != own_pid {
                libc::kill(pid, signal);
            }
        }
    }
}

#[cfg(not(unix))]
fn signal_pid_and_group(_pid: u32, _signal: i32) {}

#[cfg(unix)]
fn libc_sighup() -> i32 {
    libc::SIGHUP
}

#[cfg(unix)]
fn libc_sigkill() -> i32 {
    libc::SIGKILL
}

#[cfg(not(unix))]
fn libc_sighup() -> i32 {
    1
}

#[cfg(not(unix))]
fn libc_sigkill() -> i32 {
    9
}

/// Process ids and process groups that belong to a PTY session at close time.
#[derive(Debug, Default)]
struct CloseTargets {
    pids: Vec<u32>,
    pgids: Vec<i32>,
}

impl CloseTargets {
    fn add_pid(&mut self, pid: u32) {
        if pid > 1 && !self.pids.contains(&pid) {
            self.pids.push(pid);
        }
    }

    fn add_pgid(&mut self, pgid: i32) {
        if pgid > 1 && !self.pgids.contains(&pgid) {
            self.pgids.push(pgid);
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn process_group_id(pid: u32) -> Option<i32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Field 5 (pgrp) follows `pid (comm) state ppid`; `comm` may contain
    // spaces or parentheses, so parse after the final ')'.
    let tail = stat.rsplit_once(')')?.1;
    let mut fields = tail.split_whitespace();
    let _state = fields.next()?;
    let _ppid = fields.next()?;
    fields.next()?.parse::<i32>().ok()
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn process_group_id(_pid: u32) -> Option<i32> {
    None
}

/// Snapshot every process and process group controlled by a PTY session
/// before the shell can exit and orphan foreground/background jobs.
fn collect_close_targets(session: &PtySession) -> CloseTargets {
    let mut targets = CloseTargets::default();
    let own_pgrp = {
        #[cfg(unix)]
        {
            // SAFETY: `getpgrp()` takes no pointers and cannot violate memory
            // safety; the returned process-group id is only compared/stored.
            unsafe { libc::getpgrp() }
        }
        #[cfg(not(unix))]
        {
            0
        }
    };
    #[cfg(unix)]
    if let Some(fd) = session.master.as_raw_fd() {
        // SAFETY: `fd` is borrowed from the live `session.master` for this
        // call; `tcgetpgrp` merely queries the foreground process group.
        let foreground = unsafe { libc::tcgetpgrp(fd) };
        if foreground > 1 && foreground != own_pgrp {
            targets.add_pgid(foreground);
        }
    }
    let Some(pid) = session.pid else {
        return targets;
    };
    let own_pid = std::process::id();
    if pid <= 1 || pid == own_pid {
        return targets;
    }
    targets.add_pid(pid);
    for tagged in tagged_process_pids(&session.tag) {
        if tagged != own_pid {
            targets.add_pid(tagged);
            if let Some(pgid) = process_group_id(tagged) {
                if pgid != own_pgrp {
                    targets.add_pgid(pgid);
                }
            }
        }
    }
    if let Some(pgid) = process_group_id(pid) {
        if pgid != own_pgrp {
            targets.add_pgid(pgid);
        }
    } else if (pid as i32) != own_pgrp {
        targets.add_pgid(pid as i32);
    }
    let mut stack = vec![pid];
    let mut seen = 0usize;
    while let Some(current) = stack.pop() {
        if seen > 512 {
            break;
        }
        seen += 1;
        for child in direct_child_pids(current) {
            if child <= 1 || child == own_pid {
                continue;
            }
            targets.add_pid(child);
            if let Some(pgid) = process_group_id(child) {
                if pgid != own_pgrp {
                    targets.add_pgid(pgid);
                }
            }
            if (child as i32) != own_pgrp {
                targets.add_pgid(child as i32);
            }
            stack.push(child);
        }
    }
    targets
}

fn send_close_signal(targets: &CloseTargets, signal: i32) {
    #[cfg(unix)]
    {
        // SAFETY: `getpgrp()` takes no pointers and has no memory-safety
        // preconditions; the result excludes signaling our own process group.
        let own_pgrp = unsafe { libc::getpgrp() };
        for &pgid in &targets.pgids {
            if pgid > 1 && pgid != own_pgrp {
                // SAFETY: pgid > 1 and not our own group; `kill` reads no
                // memory and its error result is deliberately ignored.
                unsafe {
                    libc::kill(-pgid, signal);
                }
            }
        }
        for &pid in &targets.pids {
            if pid > 1 && pid <= i32::MAX as u32 {
                // SAFETY: pid was range-checked to fit in i32 and excludes
                // pid 1; `kill` reads no memory and errors are ignored.
                unsafe {
                    libc::kill(pid as i32, signal);
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (targets, signal);
    }
}

fn close_targets_any_alive(targets: &CloseTargets, direct_pid: Option<u32>) -> bool {
    #[cfg(unix)]
    {
        for &pid in &targets.pids {
            if Some(pid) == direct_pid {
                continue;
            }
            if pid > 1 && pid <= i32::MAX as u32 {
                // SAFETY: pid is range-checked to fit in i32 and excludes
                // pid 1; signal 0 only probes liveness and reads no memory.
                if unsafe { libc::kill(pid as i32, 0) } == 0 {
                    return true;
                }
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EPERM) {
                    return true;
                }
            }
        }
        false
    }
    #[cfg(not(unix))]
    {
        let _ = (targets, direct_pid);
        false
    }
}

/// Ask the shell and every descendant job to hang up, wait briefly for a
/// clean exit, then escalate to SIGKILL if anything remains.
fn reap_session(
    child: Arc<Mutex<Box<dyn Child + Send + Sync>>>,
    direct_pid: Option<u32>,
    already_reaped: bool,
    targets: CloseTargets,
    grace: Duration,
) {
    let deadline = Instant::now() + grace;
    let mut direct_done = already_reaped;
    loop {
        if !direct_done {
            direct_done = match child.lock() {
                Ok(mut child) => match child.try_wait() {
                    Ok(Some(_)) => true,
                    Ok(None) => false,
                    Err(_) => true,
                },
                Err(_) => true,
            };
        }
        if direct_done && !close_targets_any_alive(&targets, direct_pid) {
            return;
        }
        if Instant::now() >= deadline {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    send_close_signal(&targets, libc_sigkill());
    if let Some(pid) = direct_pid {
        signal_pid_and_group(pid, libc_sigkill());
    }
    let kill_deadline = Instant::now() + Duration::from_millis(500);
    loop {
        let done = match child.lock() {
            Ok(mut child) => match child.try_wait() {
                Ok(Some(_)) => true,
                Ok(None) => false,
                Err(_) => true,
            },
            Err(_) => true,
        };
        if done || Instant::now() >= kill_deadline {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    #[cfg(not(unix))]
    if let Ok(mut child) = child.lock() {
        let _ = child.kill();
    }
    #[cfg(unix)]
    if direct_pid.is_none() {
        if let Ok(mut child) = child.lock() {
            let _ = child.kill();
        }
    }
}
#[cfg(any(target_os = "linux", target_os = "android"))]
fn read_process_cwd(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn read_process_cwd(_pid: u32) -> Option<PathBuf> {
    None
}

/// Find processes that inherited this PTY session's marker environment
/// variable. This catches detached `setsid` jobs that were reparented away
/// from the shell and therefore no longer appear in its `/proc` descendant
/// tree or process group.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn tagged_process_pids(tag: &str) -> Vec<u32> {
    let needle = format!("DARKY_PTY_TAG={tag}");
    let needle = needle.as_bytes();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut pids = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(environ) = std::fs::read(entry.path().join("environ")) else {
            continue;
        };
        if environ.split(|byte| *byte == 0).any(|item| item == needle) {
            pids.push(pid);
        }
    }
    pids
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn tagged_process_pids(_tag: &str) -> Vec<u32> {
    Vec::new()
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn direct_child_pids(pid: u32) -> Vec<u32> {
    let Ok(raw) = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")) else {
        return Vec::new();
    };
    raw.split_whitespace()
        .filter_map(|value| value.parse::<u32>().ok())
        .collect()
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn read_process_tree_cwd(pid: u32) -> Option<PathBuf> {
    // The proot process itself stays in Darky's host directory; its tracee
    // child is the actual login/shell process.
    let children = direct_child_pids(pid);
    for child in children {
        if let Some(path) = read_process_cwd(child) {
            return Some(path);
        }
    }
    let mut stack = vec![pid];
    let mut seen = 0usize;
    while let Some(current) = stack.pop() {
        if seen > 256 {
            break;
        }
        seen += 1;
        for child in direct_child_pids(current) {
            if let Some(path) = read_process_cwd(child) {
                return Some(path);
            }
            stack.push(child);
        }
    }
    read_process_cwd(pid)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn read_session_cwd(pid: u32) -> Option<PathBuf> {
    if android_guest_active() {
        let host = read_process_tree_cwd(pid)?;
        Some(PathBuf::from(host_to_guest(&host)))
    } else {
        read_process_cwd(pid)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn read_session_cwd(_pid: u32) -> Option<PathBuf> {
    None
}

impl Drop for PtyManager {
    fn drop(&mut self) {
        self.close_all();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn spawns_shell_streams_output_and_accepts_input() {
        let manager = PtyManager::new();
        let (tx, rx) = mpsc::channel();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                None,
                Vec::new(),
                80,
                24,
                640,
                384,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn shell");
        manager.write(id, "printf 'DARKY_PTY_OK\\n'\n").unwrap();
        manager.resize(id, 100, 30, 800, 480).unwrap();

        let mut output = String::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline && !output.contains("DARKY_PTY_OK") {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(PtyEvent::Data { data }) => {
                    output.push_str(&String::from_utf8_lossy(&data));
                }
                Ok(PtyEvent::Exit { .. }) => break,
                Ok(PtyEvent::Error { .. }) => {}
                Err(_) => {}
            }
        }
        assert!(output.contains("DARKY_PTY_OK"), "got: {output:?}");
        manager.write(id, "exit 0\n").unwrap();
        manager.close(id).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn tracks_shell_working_directory() {
        let dir = std::env::temp_dir().join(format!("darky-cwd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let manager = PtyManager::new();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                Some(dir.to_string_lossy().into_owned()),
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                |_| {},
            )
            .expect("spawn shell");
        let initial = manager.cwd(id).expect("initial cwd");
        assert_eq!(
            std::fs::canonicalize(initial).unwrap(),
            std::fs::canonicalize(&dir).unwrap()
        );
        manager.write(id, "cd /tmp\n").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut current = String::new();
        while std::time::Instant::now() < deadline {
            current = manager.cwd(id).unwrap();
            if current == "/tmp" || current == "/private/tmp" {
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
        assert_eq!(current, "/tmp");
        manager.close(id).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pty_normal_exit_does_not_emit_eio_error() {
        let manager = PtyManager::new();
        let (tx, rx) = mpsc::channel();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn shell");
        manager.write(id, "exit 0\n").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut errors = 0usize;
        let mut exited = false;
        while Instant::now() < deadline && !exited {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(PtyEvent::Error { .. }) => errors += 1,
                Ok(PtyEvent::Exit { .. }) => exited = true,
                _ => {}
            }
        }
        assert!(exited, "shell did not exit");
        assert_eq!(errors, 0);
        manager.close(id).unwrap();
    }

    #[test]
    fn pty_reap_after_exit_code_does_not_signal() {
        let manager = PtyManager::new();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                |_| {},
            )
            .expect("spawn shell");
        manager.write(id, "exit 0\n").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut code = None;
        while Instant::now() < deadline {
            code = manager.exit_code(id);
            if code.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(code, Some(0));
        {
            let sessions = manager.sessions.lock().unwrap();
            let session = sessions.get(&id).expect("session retained");
            assert!(session.reaped);
            assert!(session.pid.is_none());
        }
        manager.close(id).unwrap();
    }

    #[test]
    fn pty_missing_cwd_falls_back_cleanly() {
        let dir = std::env::temp_dir().join(format!("darky-missing-cwd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let gone = dir.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        std::fs::remove_dir(&gone).unwrap();
        let manager = PtyManager::new();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                Some(gone.to_string_lossy().into_owned()),
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                |_| {},
            )
            .expect("spawn with missing cwd");
        let cwd = manager.cwd(id).unwrap();
        assert!(
            std::path::Path::new(&cwd).is_dir(),
            "cwd not a directory: {cwd}"
        );
        manager.close(id).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pty_close_all_reaps_multiple_sessions_in_parallel() {
        let manager = PtyManager::new();
        let mut ready = Vec::new();
        for _ in 0..4 {
            let (tx, rx) = mpsc::channel();
            let id = manager
                .spawn(
                    Some("/bin/sh".to_string()),
                    None,
                    None,
                    Vec::new(),
                    80,
                    24,
                    0,
                    0,
                    false,
                    move |event| {
                        if let PtyEvent::Data { data } = event {
                            if String::from_utf8_lossy(&data).contains("DARKY_READY") {
                                let _ = tx.send(());
                            }
                        }
                    },
                )
                .expect("spawn shell");
            manager
                .write(
                    id,
                    "trap '' HUP; printf 'DARKY_READY\\n'; while :; do :; done\n",
                )
                .unwrap();
            ready.push(rx);
        }
        for rx in ready {
            rx.recv_timeout(Duration::from_secs(3))
                .expect("shell did not install HUP trap");
        }
        let started = Instant::now();
        manager.close_all();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(900),
            "close_all took {elapsed:?}; sessions were reaped sequentially"
        );
    }
    #[test]
    fn close_all_does_not_deadlock_when_child_ignores_eof() {
        let manager = PtyManager::new();
        let (tx, rx) = mpsc::channel();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn shell");
        manager
            .write(
                id,
                "trap '' HUP; printf 'DARKY_IGNORE_EOF\\n'; while :; do :; done\n",
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut ready = false;
        while Instant::now() < deadline && !ready {
            if let Ok(PtyEvent::Data { data }) = rx.recv_timeout(Duration::from_millis(200)) {
                ready = String::from_utf8_lossy(&data).contains("DARKY_IGNORE_EOF");
            }
        }
        assert!(ready, "shell did not become ready");
        let started = Instant::now();
        manager.close_all();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(1100),
            "close_all took {elapsed:?}; reader held the child mutex across wait"
        );
        let exit_deadline = Instant::now() + Duration::from_secs(2);
        let mut exited = false;
        while Instant::now() < exit_deadline && !exited {
            if let Ok(PtyEvent::Exit { .. }) = rx.recv_timeout(Duration::from_millis(100)) {
                exited = true;
            }
        }
        assert!(exited, "reader thread did not report exit after SIGKILL");
    }

    #[test]
    fn timezone_id_normalisation_handles_iana_and_fixed_offsets() {
        assert_eq!(
            normalize_timezone_id("Asia/Tehran").as_deref(),
            Some("Asia/Tehran")
        );
        assert_eq!(
            normalize_timezone_id("GMT+03:30").as_deref(),
            Some("<+0330>-03:30")
        );
        assert_eq!(
            normalize_timezone_id("GMT-05:00").as_deref(),
            Some("<-0500>+05:00")
        );
        assert_eq!(normalize_timezone_id("UTC").as_deref(), Some("UTC"));
        assert_eq!(
            normalize_timezone_id("UTC+0330").as_deref(),
            Some("<+0330>-03:30")
        );
        assert_eq!(normalize_timezone_id("../etc/passwd"), None);
        assert_eq!(normalize_timezone_id(""), None);
        assert_eq!(normalize_timezone_id("GMT+bad"), None);
    }
    #[test]
    fn default_cwd_requires_storage_access() {
        assert_eq!(default_guest_cwd(true, true), GUEST_STORAGE);
        assert_eq!(default_guest_cwd(false, true), GUEST_HOME);
        assert_eq!(default_guest_cwd(true, false), GUEST_HOME);
        assert_eq!(default_guest_cwd(false, false), GUEST_HOME);
    }

    #[test]
    fn storage_access_flag_updates_atomically() {
        set_android_storage_access(true);
        assert!(android_storage_access());
        set_android_storage_access(false);
        assert!(!android_storage_access());
    }

    #[test]
    fn normalize_guest_path_resolves_dot_components() {
        assert_eq!(normalize_guest_path("/root/../usr/bin/ls"), "/usr/bin/ls");
        assert_eq!(normalize_guest_path("/root/../../"), "/");
        assert_eq!(normalize_guest_path("/root/./a//b/"), "/root/a/b");
        assert_eq!(normalize_guest_path("relative/../x"), "x");
        assert_eq!(normalize_guest_path("/../.."), "/");
    }

    #[test]
    fn canonical_android_data_path_maps_user_zero_alias() {
        assert_eq!(
            canonical_android_data_path(Path::new("/data/user/0/dev.darky.darky/files/rootfs")),
            PathBuf::from("/data/data/dev.darky.darky/files/rootfs")
        );
        assert_eq!(
            canonical_android_data_path(Path::new("/data/data/dev.darky.darky/files/tmp")),
            PathBuf::from("/data/data/dev.darky.darky/files/tmp")
        );
        assert_eq!(
            canonical_android_data_path(Path::new("/tmp/other")),
            PathBuf::from("/tmp/other")
        );
    }

    #[test]
    fn write_bytes_handles_large_queued_input_without_drops() {
        let manager = PtyManager::new();
        let (tx, rx) = mpsc::channel();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                Some(vec![
                    "/bin/sh".to_string(),
                    "-c".to_string(),
                    "stty raw -echo; printf 'READY\\n'; sleep 1; head -c 4000 | wc -c".to_string(),
                ]),
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn reader command");

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut output = String::new();
        while Instant::now() < deadline && !output.contains("READY") {
            if let Ok(PtyEvent::Data { data }) = rx.recv_timeout(Duration::from_millis(200)) {
                output.push_str(&String::from_utf8_lossy(&data));
            }
        }
        assert!(output.contains("READY"), "got: {output:?}");
        for _ in 0..2000 {
            manager.write_bytes(id, b"ab").expect("queue input");
        }
        while Instant::now() < deadline && !output.contains("4000") {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(PtyEvent::Data { data }) => {
                    output.push_str(&String::from_utf8_lossy(&data));
                }
                Ok(PtyEvent::Exit { .. }) if output.contains("4000") => break,
                _ => {}
            }
        }
        assert!(output.contains("4000"), "bytes dropped, got: {output:?}");
        manager.close(id).unwrap();
    }

    #[test]
    fn exit_event_reports_child_exit_code() {
        let manager = PtyManager::new();
        let (tx, rx) = mpsc::channel();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                Some(vec![
                    "/bin/sh".to_string(),
                    "-c".to_string(),
                    "exit 7".to_string(),
                ]),
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn exiting command");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut code = None;
        while Instant::now() < deadline {
            if let Ok(PtyEvent::Exit { code: exit_code }) =
                rx.recv_timeout(Duration::from_millis(200))
            {
                code = exit_code;
                break;
            }
        }
        assert_eq!(code, Some(7));
        manager.close(id).unwrap();
    }

    #[test]
    fn guest_to_host_passes_through_android_bound_roots() {
        for path in [
            "/sdcard/DCIM/photo.jpg",
            "/storage/emulated/0/Download/report.pdf",
            "/mnt/media_rw/usb/file.txt",
            "/system/etc/hosts",
            "/apex/com.android.runtime/bin/linker",
            "/vendor/etc/fstab",
            "/product/app/foo.apk",
            "/system_ext/lib64/libfoo.so",
            "/odm/etc/build.prop",
        ] {
            assert_eq!(guest_to_host(path), PathBuf::from(path), "path: {path}");
        }
    }

    #[test]
    fn pty_enables_utf8_input_discipline() {
        let manager = PtyManager::new();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                |_| {},
            )
            .expect("spawn shell");
        assert!(
            manager.utf8_input_enabled(id),
            "PTY c_iflag must include IUTF8"
        );
        manager.close(id).unwrap();
    }

    #[cfg(target_os = "linux")]
    fn pid_is_running(pid: u32) -> bool {
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        let Some((_, tail)) = stat.rsplit_once(')') else {
            return false;
        };
        let state = tail.split_whitespace().next().unwrap_or("Z");
        state != "Z"
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pty_close_kills_hup_ignoring_foreground_job_without_blocking() {
        let manager = PtyManager::new();
        let pid_file = std::env::temp_dir().join(format!(
            "darky-pty-job-{}-{}.pid",
            std::process::id(),
            manager.next_id.load(Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&pid_file);
        let (tx, rx) = mpsc::channel();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn shell");
        let command = format!(
            "trap '' HUP; setsid sh -c 'trap \"\" HUP; printf \"%s\\n\" $$ > {}; while :; do :; done' >/dev/null 2>&1 & printf 'DARKY_HUP_READY\\n'; while :; do :; done\n",
            pid_file.display()
        );
        manager.write(id, &command).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut ready = false;
        let mut child_pid = None;
        while Instant::now() < deadline && (!ready || child_pid.is_none()) {
            if let Ok(PtyEvent::Data { data }) = rx.recv_timeout(Duration::from_millis(100)) {
                if String::from_utf8_lossy(&data).contains("DARKY_HUP_READY") {
                    ready = true;
                }
            }
            if child_pid.is_none() {
                child_pid = std::fs::read_to_string(&pid_file)
                    .ok()
                    .and_then(|raw| raw.trim().parse::<u32>().ok());
            }
        }
        assert!(ready, "shell did not become ready");
        let child_pid = child_pid.expect("setsid child pid file not written");
        assert!(
            pid_is_running(child_pid),
            "detached HUP-ignoring child should be running"
        );

        let started = Instant::now();
        manager.close(id).unwrap();
        let close_elapsed = started.elapsed();
        assert!(
            close_elapsed < Duration::from_millis(250),
            "close() blocked for {close_elapsed:?}"
        );

        let exit_deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < exit_deadline && pid_is_running(child_pid) {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            !pid_is_running(child_pid),
            "detached HUP-ignoring job {child_pid} survived close()"
        );
        let _ = std::fs::remove_file(&pid_file);
    }
}
