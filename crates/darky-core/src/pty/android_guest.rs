use super::*;

pub const GUEST_ROOT: &str = "/";
pub const GUEST_HOME: &str = "/root";
pub const GUEST_STORAGE: &str = "/sdcard";
pub const GUEST_PREFIX: &str = "/usr";
pub const GUEST_RUN: &str = "/run/darky";
pub const GUEST_CACHE: &str = "/var/cache/darky";

pub(super) static ANDROID_STORAGE_ACCESS: AtomicBool = AtomicBool::new(false);
pub(super) static ANDROID_DISPLAY_ENABLED: AtomicBool = AtomicBool::new(false);
pub(super) static ANDROID_XWAYLAND_ENABLED: AtomicBool = AtomicBool::new(false);
pub(super) static NEXT_MANAGER_INSTANCE: AtomicU64 = AtomicU64::new(0);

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

/// Record whether the embedded local Wayland display server is running.
/// Guest shell launches then export `XDG_RUNTIME_DIR=/run/darky` and
/// `WAYLAND_DISPLAY=wayland-0` so GUI clients connect to the compositor.
pub fn set_android_display_enabled(enabled: bool) {
    ANDROID_DISPLAY_ENABLED.store(enabled, Ordering::Release);
}

/// Whether the embedded local Wayland display server is running.
pub fn android_display_enabled() -> bool {
    ANDROID_DISPLAY_ENABLED.load(Ordering::Acquire)
}

/// Record whether the lazy XWayland bridge (`DISPLAY=:0`) is available.
pub fn set_android_xwayland_enabled(enabled: bool) {
    ANDROID_XWAYLAND_ENABLED.store(enabled, Ordering::Release);
}

/// Whether XWayland is running and `DISPLAY=:0` should be exported.
pub fn android_xwayland_enabled() -> bool {
    ANDROID_XWAYLAND_ENABLED.load(Ordering::Acquire)
}

/// Whether the Android build is running inside its bundled Debian guest.
pub fn android_guest_active() -> bool {
    cfg!(target_os = "android")
        && std::env::var("DARKY_ANDROID_GUEST")
            .map(|value| value == "debian")
            .unwrap_or(false)
}

pub(super) fn env_path(key: &str) -> Option<PathBuf> {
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

/// Android exposes the same app data directory under both `/data/data` and
/// `/data/user/0`. Normalize the alias so host-path comparisons keep working
/// even when environment paths and Java/NDK paths disagree.
pub(super) fn canonical_android_data_path(path: &Path) -> PathBuf {
    match path.strip_prefix("/data/user/0") {
        Ok(rest) => {
            let mut canonical = PathBuf::from("/data/data");
            canonical.push(rest);
            canonical
        }
        Err(_) => path.to_path_buf(),
    }
}

pub(super) fn map_host_to_guest(path: &Path, root: &Path, guest: &str) -> Option<String> {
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
pub(super) fn normalize_guest_path(path: &str) -> String {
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

pub(super) fn guest_path_map(path: &str, host: Option<PathBuf>, guest: &str) -> Option<PathBuf> {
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

pub(super) fn guest_shell_exists(path: &str) -> bool {
    guest_to_host(path).is_file()
}

pub(super) fn guest_shell_path(value: &str) -> Option<String> {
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

pub(super) fn android_guest_shell_from_link() -> Option<String> {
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

pub(super) fn guest_path_for_cwd(cwd: Option<&str>) -> Option<String> {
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

pub(super) fn guest_timezone() -> Option<String> {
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
        (
            "BROWSER".to_string(),
            "/usr/local/bin/darky-open-url".to_string(),
        ),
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
    if android_display_enabled() {
        env.push(("XDG_RUNTIME_DIR".to_string(), GUEST_RUN.to_string()));
        env.push(("WAYLAND_DISPLAY".to_string(), "wayland-0".to_string()));
    }
    if android_xwayland_enabled() {
        env.push(("DISPLAY".to_string(), ":0".to_string()));
        env.push((
            "XAUTHORITY".to_string(),
            format!("{GUEST_RUN}/Xauthority"),
        ));
    }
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

pub(super) type AndroidGuestLaunch = (Vec<OsString>, Vec<(String, String)>, PathBuf);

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

/// Spawn a non-interactive guest command in its own process group so an
/// interrupted package operation can terminate the whole proot tree.
pub fn spawn_android_guest_command_grouped(
    guest_argv: &[String],
) -> Result<std::process::Child, String> {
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
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn()
        .map_err(|err| format!("could not run Android guest command: {err}"))
}

/// Spawn a long-lived guest program (e.g. Xwayland) with its stdio discarded
/// so a chatty daemon cannot block on a full pipe nobody drains.
pub fn spawn_android_guest_background(
    guest_argv: &[String],
) -> Result<std::process::Child, String> {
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
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    for (key, value) in env {
        cmd.env(key, value);
    }
    // Xwayland hits SIGSYS under proot's seccomp accelerator on Android 17,
    // so background guest processes run without seccomp acceleration.
    cmd.env("PROOT_NO_SECCOMP", "1");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Keep proot and its tracee (Xwayland) in a dedicated process group so
        // stopping the child can signal the whole tree and avoid orphaned X
        // servers holding the display lock.
        cmd.process_group(0);
    }
    cmd.spawn()
        .map_err(|err| format!("could not run Android guest command: {err}"))
}

/// Terminate a child spawned by [`spawn_android_guest_background`] together
/// with its proot tracee. Sends `SIGTERM` first so Xwayland can remove its
/// `/tmp/.X0-lock` and X11 socket, then escalates to `SIGKILL`.
pub fn terminate_android_guest_background(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let pid = child.id();
        signal_pid_and_group(pid, libc_sigterm());
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => return,
                Ok(None) => thread::sleep(Duration::from_millis(20)),
            }
        }
        signal_pid_and_group(pid, libc_sigkill());
        let kill_deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < kill_deadline {
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => return,
                Ok(None) => thread::sleep(Duration::from_millis(10)),
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Run a non-interactive command inside the Android guest and capture output.
pub fn run_android_guest(guest_argv: &[String]) -> Result<std::process::Output, String> {
    spawn_android_guest_command(guest_argv)?
        .wait_with_output()
        .map_err(|err| format!("could not run Android guest command: {err}"))
}

