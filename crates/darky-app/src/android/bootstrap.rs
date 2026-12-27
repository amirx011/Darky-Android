use super::*;
use crate::rootfs_util::{
    format_storage_size, is_volatile_rootfs_path, rewrite_backup_symlink_target,
    rewrite_restored_symlink_target, rootfs_disk_usage,
};
use std::ffi::OsStr;
use std::io::Seek;
use std::os::unix::ffi::OsStrExt;

const BACKUP_HOME_PREFIX: &str = ".darky-backup-home";

pub fn guest_setup_view() -> GuestSetupView {
    let restore_marker_pending = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|slot| {
            slot.as_ref()
                .map(|paths| paths.base.join(".darky-restore-requested").is_file())
        })
        .unwrap_or(false);
    match GUEST_SETUP.lock() {
        Ok(state) => {
            let failed = state.phase == GuestSetupPhase::Failed;
            GuestSetupView {
                active: state.phase == GuestSetupPhase::Working,
                ready: state.phase == GuestSetupPhase::Ready,
                progress: state.progress.clamp(0.0, 1.0),
                error: if failed { state.error.clone() } else { None },
                restore_pending: failed && restore_marker_pending,
            }
        }
        Err(_) => GuestSetupView {
            active: false,
            ready: false,
            progress: 0.0,
            error: None,
            restore_pending: false,
        },
    }
}

pub(crate) fn update_guest_setup(phase: GuestSetupPhase, progress: f32, error: Option<String>) {
    if let Ok(mut state) = GUEST_SETUP.lock() {
        let progress = progress.clamp(0.0, 1.0);
        // Skip redundant redraw requests for tiny increments.
        if state.phase == phase
            && state.error == error
            && (progress - state.progress).abs() < 0.01
        {
            return;
        }
        state.phase = phase;
        state.progress = progress;
        state.error = error;
        drop(state);
        wake_event_loop();
    }
}

pub(crate) fn set_guest_setup_progress(progress: f32) {
    update_guest_setup(GuestSetupPhase::Working, progress, None);
}

pub(crate) fn android_abi() -> &'static str {
    #[cfg(target_arch = "aarch64")]
    {
        "aarch64"
    }
    #[cfg(target_arch = "x86_64")]
    {
        "x86_64"
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        "unsupported"
    }
}

pub(crate) fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

pub(crate) fn write_launch_wrapper(paths: &AndroidGuestPaths) -> Result<(), String> {
    // Probe proot with seccomp acceleration once per runtime installation.
    // Most kernels work with the patched outer-seccomp handling; only if the
    // probe fails do we fall back to PROOT_NO_SECCOMP=1 for this runtime.
    let probe_ok = shell_quote(&paths.host_runtime.join(".darky-proot-seccomp-ok"));
    let probe_off = shell_quote(&paths.host_runtime.join(".darky-proot-seccomp-disabled"));
    let probe_lock = shell_quote(&paths.host_runtime.join(".darky-proot-seccomp.lock"));
    let rootfs = shell_quote(&paths.rootfs);
    let script = format!(
        "#!/system/bin/sh\nREADY={ready}\nFAIL={fail}\nwhile [ ! -f \"$READY\" ]; do\n  if [ -f \"$FAIL\" ]; then\n    printf 'Darky Android guest setup failed:\\n' >&2\n    cat \"$FAIL\" >&2\n    exit 1\n  fi\n  sleep 1\ndone\nPROBE_OK={probe_ok}\nPROBE_OFF={probe_off}\nPROBE_LOCK={probe_lock}\nif [ ! -f \"$PROBE_OK\" ] && [ ! -f \"$PROBE_OFF\" ]; then\n  if mkdir \"$PROBE_LOCK\" 2>/dev/null; then\n    trap 'rmdir \"$PROBE_LOCK\" 2>/dev/null || true' EXIT INT TERM\n    rm -f \"$PROBE_OK\" \"$PROBE_OFF\"\n    if \"$1\" --kill-on-exit --root-id --rootfs={rootfs} --cwd=/ /usr/bin/env -i PATH=/usr/bin:/bin /bin/sh -c 'd=/tmp/.darky-seccomp-probe.$$; mkdir \"$d\" && [ -r \"$d\" ] && rmdir \"$d\"; rc=$?; rmdir \"$d\" 2>/dev/null; exit $rc' >/dev/null 2>&1; then\n      : > \"$PROBE_OK\"\n    else\n      : > \"$PROBE_OFF\"\n    fi\n    rmdir \"$PROBE_LOCK\" 2>/dev/null || true\n    trap - EXIT INT TERM\n  else\n    i=0\n    while [ ! -f \"$PROBE_OK\" ] && [ ! -f \"$PROBE_OFF\" ] && [ \"$i\" -lt 10 ]; do\n      sleep 1\n      i=$((i+1))\n    done\n  fi\nfi\nif [ -f \"$PROBE_OFF\" ]; then export PROOT_NO_SECCOMP=1; fi\nexec \"$@\"\n",
        ready = shell_quote(&paths.ready_marker),
        fail = shell_quote(&paths.fail_marker),
        probe_ok = probe_ok,
        probe_off = probe_off,
        probe_lock = probe_lock,
        rootfs = rootfs,
    );
    fs::write(&paths.launch_wrapper, script)
        .map_err(|err| format!("could not write Android guest launcher: {err}"))?;
    fs::set_permissions(&paths.launch_wrapper, fs::Permissions::from_mode(0o700))
        .map_err(|err| format!("could not chmod Android guest launcher: {err}"))?;
    Ok(())
}

pub(crate) fn prepare_environment(app: &AndroidApp) -> AndroidGuestPaths {
    let base = app
        .internal_data_path()
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp/darky"));
    let data = base
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp"));
    let host_home = base.join("home");
    let host_config = base.join("config");
    let host_tmp = base.join("tmp");
    let host_shm = host_tmp.join("shm");
    let host_runtime = base.join("runtime");
    let host_apps = base.join("apps");
    let host_cache = data.join("cache");
    let rootfs = base.join("rootfs");
    let rootfs_staging = base.join("rootfs-staging");
    let runtime_staging = base.join("runtime-staging");
    let launch_wrapper = base.join(".darky-android-launch");
    let ready_marker = base.join(".android-guest-ready");
    let fail_marker = base.join(".android-guest-fail");
    let version_marker = rootfs.join("etc/darky/rootfs-version");
    let helper_socket = host_apps.join(HELPER_SOCKET_DIR).join(HELPER_SOCKET_FILE);

    for dir in [
        &base,
        &host_home,
        &host_config,
        &host_tmp,
        &host_shm,
        &host_apps,
        &host_cache,
        &host_tmp.join(PICKED_DIR_NAME),
        &host_cache.join(SHARE_DIR_NAME),
    ] {
        let _ = fs::create_dir_all(dir);
    }
    let _ = fs::set_permissions(&host_home, fs::Permissions::from_mode(0o700));
    let _ = fs::set_permissions(&host_tmp, fs::Permissions::from_mode(0o700));
    let _ = fs::set_permissions(&host_shm, fs::Permissions::from_mode(0o700));
    let _ = fs::set_permissions(&host_tmp.join(PICKED_DIR_NAME), fs::Permissions::from_mode(0o700));
    let _ = fs::set_permissions(&base, fs::Permissions::from_mode(0o700));

    // A user-confirmed "Reset Linux rootfs" removes the guest at the next
    // launch, where extraction starts from the packaged rootfs again.
    let reset_marker = base.join(".darky-reset-requested");
    if reset_marker.is_file() {
        log::info!("resetting Android guest rootfs as requested");
        let _ = fs::remove_dir_all(&rootfs);
        let _ = fs::remove_dir_all(&rootfs_staging);
        let _ = fs::remove_dir_all(&runtime_staging);
        let _ = fs::remove_dir_all(base.join("runtime"));
        let _ = fs::remove_dir_all(base.join("rootfs-old"));
        let _ = fs::remove_dir_all(base.join("runtime-old"));
        let _ = fs::remove_file(&ready_marker);
        let _ = fs::remove_file(&fail_marker);
        let _ = fs::remove_file(&reset_marker);
        let _ = fs::remove_file(base.join(".darky-restore-requested"));
        let _ = fs::create_dir_all(&rootfs_staging);
    }

    let paths = AndroidGuestPaths {
        base: base.clone(),
        host_runtime: host_runtime.clone(),
        host_home: host_home.clone(),
        host_cache: host_cache.clone(),
        rootfs: rootfs.clone(),
        rootfs_staging,
        runtime_staging,
        launch_wrapper: launch_wrapper.clone(),
        ready_marker,
        fail_marker,
        version_marker,
        helper_socket,
    };
    // Clear any stale seccomp-probe lock left behind by a crashed run so new
    // tabs never stall for 10 seconds waiting on a dead process.
    let _ = fs::remove_dir(paths.host_runtime.join(".darky-proot-seccomp.lock"));
    if let Err(err) = write_launch_wrapper(&paths) {
        log::error!("{err}");
    }
    let _ = fs::remove_file(&paths.ready_marker);
    let _ = fs::remove_file(&paths.fail_marker);

    let sdk_int = android_sdk_int();
    if let Some(zone) = android_timezone()
        .and_then(|value| darky_core::pty::normalize_timezone_id(&value))
    {
        std::env::set_var("DARKY_ANDROID_TIMEZONE", zone);
    }
    let locale = android_locale().unwrap_or_else(|| "en_US".to_string());
    let lang = if locale.contains('.') {
        locale
    } else {
        format!("{}.UTF-8", locale.replace('-', "_"))
    };

    let set = |key: &str, value: std::ffi::OsString| {
        // Called once on the Android main thread before any threads start.
        std::env::set_var(key, value);
    };
    set("HOME", host_home.clone().into_os_string());
    set("XDG_CONFIG_HOME", host_config.clone().into_os_string());
    set("TMPDIR", host_tmp.clone().into_os_string());
    set("SHELL", "/system/bin/sh".into());
    set(
        "PATH",
        "/system/bin:/system/xbin:/product/bin:/apex/com.android.runtime/bin".into(),
    );
    set("TERM", "xterm-256color".into());
    set("LANG", lang.into());
    set("DARKY_ANDROID", "1".into());
    set("DARKY_ANDROID_GUEST", "debian".into());
    set(
        "DARKY_ANDROID_GUEST_PREFIX",
        host_runtime.clone().into_os_string(),
    );
    if let Some(dir) = android_native_library_dir() {
        set("DARKY_ANDROID_NATIVE_LIB_DIR", dir.into_os_string());
    } else {
        log::warn!("could not determine Android native library directory");
    }
    set(
        "DARKY_ANDROID_GUEST_HOME",
        host_home.clone().into_os_string(),
    );
    set("DARKY_ANDROID_GUEST_FILES", base.clone().into_os_string());
    set(
        "DARKY_ANDROID_GUEST_APPS",
        host_apps.clone().into_os_string(),
    );
    set(
        "DARKY_ANDROID_GUEST_CACHE",
        host_cache.clone().into_os_string(),
    );
    set("DARKY_ANDROID_DATA", data.clone().into_os_string());
    set(
        "DARKY_ANDROID_GUEST_ROOTFS",
        rootfs.clone().into_os_string(),
    );
    set("DARKY_ANDROID_GUEST_TMP", host_tmp.clone().into_os_string());
    set(
        "DARKY_ANDROID_GUEST_LAUNCH",
        launch_wrapper.clone().into_os_string(),
    );
    set("DARKY_ANDROID_SOCKET", "/run/darky/am.sock".into());
    set("DARKY_ANDROID_SDK_INT", sdk_int.to_string().into());
    darky_core::pty::set_android_storage_access(has_all_files_access());

    if let Ok(mut slot) = ANDROID_GUEST_PATHS.write() {
        *slot = Some(paths.clone());
    }
    if let Err(err) = setup_android_storage_links(&paths) {
        log::warn!("could not prepare ~/storage links: {err}");
    }
    paths
}

pub(crate) fn read_asset_string(manager: &ndk::asset::AssetManager, name: &str) -> Result<String, String> {
    let cname = CString::new(name).map_err(|_| format!("invalid asset name: {name}"))?;
    let mut asset = manager
        .open(&cname)
        .ok_or_else(|| format!("missing APK asset: {name}"))?;
    let mut text = String::new();
    asset
        .read_to_string(&mut text)
        .map_err(|err| format!("could not read asset {name}: {err}"))?;
    Ok(text)
}

/// Normalize an extracted zip mode: keep owner/group/other read and execute
/// bits, drop setuid/setgid/sticky and group/other write bits, and always keep
/// the owner able to read/write. Debian executables become 0755 and regular
/// files 0644 instead of collapsing everything to 0700/0600.
pub(crate) fn sanitize_file_mode(mode: u32) -> u32 {
    let executable = mode & 0o111 != 0;
    if executable {
        (mode & 0o755) | 0o700
    } else {
        (mode & 0o644) | 0o600
    }
}

pub(crate) fn sanitize_dir_mode(mode: u32) -> u32 {
    (mode & 0o755) | 0o700
}

pub(crate) fn encode_mode(mode: u32) -> fs::Permissions {
    fs::Permissions::from_mode(sanitize_file_mode(mode))
}

fn safe_relative_bytes(name: &[u8]) -> Option<PathBuf> {
    if name.starts_with(b"/") || name.contains(&0) {
        return None;
    }
    let mut out = PathBuf::new();
    for component in name.split(|byte| *byte == b'/') {
        match component {
            b"" | b"." => {}
            b".." => return None,
            part => out.push(OsStr::from_bytes(part)),
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

pub(crate) fn ensure_zip_parent(dest: &Path, relative: &Path) -> Result<(), String> {
    let mut current = dest.to_path_buf();
    let Some(parent) = relative.parent() else {
        return Ok(());
    };
    for component in parent.components() {
        let Component::Normal(part) = component else {
            return Err(format!(
                "unsafe path component while extracting {}: {}",
                relative.display(),
                component.as_os_str().to_string_lossy()
            ));
        };
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(format!(
                        "refusing to extract through symlink: {}",
                        current.display()
                    ));
                }
                if !meta.is_dir() {
                    return Err(format!(
                        "expected a directory while extracting: {}",
                        current.display()
                    ));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current).map_err(|err| {
                    format!("could not create directory {}: {err}", current.display())
                })?;
                let _ = fs::set_permissions(&current, fs::Permissions::from_mode(0o755));
            }
            Err(err) => {
                return Err(format!(
                    "could not inspect extraction path {}: {err}",
                    current.display()
                ))
            }
        }
    }
    Ok(())
}

pub(crate) fn safe_zip_symlink_target(relative: &Path, target: &Path) -> bool {
    if target.as_os_str().is_empty() {
        return false;
    }
    if target.is_absolute() {
        // Guest-absolute symlinks (for example `/etc/alternatives/awk`) are
        // valid Debian layout; never let them use `..` above the guest root.
        return !target
            .components()
            .any(|component| matches!(component, Component::ParentDir))
            && !target.to_string_lossy().starts_with("//");
    }
    let mut depth = relative
        .parent()
        .map(|parent| {
            parent
                .components()
                .filter(|component| matches!(component, Component::Normal(_)))
                .count() as isize
        })
        .unwrap_or(0);
    for component in target.components() {
        match component {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

const DARKY_TERMINFO: [(&str, &[u8]); 3] = [
    ("darky", include_bytes!("../../../../assets/terminfo/darky")),
    (
        "darky-256color",
        include_bytes!("../../../../assets/terminfo/darky-256color"),
    ),
    (
        "darky-truecolor",
        include_bytes!("../../../../assets/terminfo/darky-truecolor"),
    ),
];

fn write_guest_binary(path: &Path, content: &[u8], mode: u32) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("darky-file");
    let sequence = ATOMIC_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(
        ".{file_name}.darky-tmp-{}-{sequence}",
        std::process::id()
    ));
    let result = (|| -> Result<(), String> {
        fs::write(&tmp, content)
            .map_err(|err| format!("could not write {}: {err}", path.display()))?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))
            .map_err(|err| format!("could not chmod {}: {err}", path.display()))?;
        fs::rename(&tmp, path)
            .map_err(|err| format!("could not replace {}: {err}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Install the bundled `darky`, `darky-256color` and `darky-truecolor`
/// terminfo entries into the guest so `TERM=darky-256color` works offline.
pub(crate) fn install_darky_terminfo(rootfs: &Path) -> Result<(), String> {
    let dir = rootfs.join("usr/share/terminfo/d");
    fs::create_dir_all(&dir)
        .map_err(|err| format!("could not create {}: {err}", dir.display()))?;
    for (name, bytes) in DARKY_TERMINFO {
        write_guest_binary(&dir.join(name), bytes, 0o644)?;
    }
    Ok(())
}

fn archive_entry_name(prefix: &[u8], relative: &Path) -> Vec<u8> {
    let mut out = Vec::new();
    if !prefix.is_empty() {
        out.extend_from_slice(prefix);
    }
    for component in relative.components() {
        if let Component::Normal(part) = component {
            if !out.is_empty() {
                out.push(b'/');
            }
            out.extend_from_slice(part.as_bytes());
        }
    }
    out
}

fn is_not_found(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::NotFound
}

fn add_backup_directory(
    zip: &mut zip::ZipWriter<File>,
    host_root: &Path,
    relative: &Path,
    archive_prefix: &[u8],
    skip_volatile: bool,
    backup_roots: (&Path, &Path),
    total: &mut u64,
) -> Result<(), String> {
    let directory = host_root.join(relative);
    let raw_entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(err) if is_not_found(&err) => return Ok(()),
        Err(err) => return Err(format!("could not read {}: {err}", directory.display())),
    };
    let mut entries = Vec::new();
    for entry in raw_entries {
        match entry {
            Ok(entry) => entries.push(entry),
            Err(err) if is_not_found(&err) => continue,
            Err(err) => {
                return Err(format!(
                    "could not list {}: {err}",
                    directory.display()
                ))
            }
        }
    }
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let file_name = entry.file_name();
        let child_rel = relative.join(&file_name);
        if skip_volatile {
            if is_volatile_rootfs_path(&child_rel) {
                continue;
            }
            if relative.as_os_str().is_empty()
                && file_name.as_bytes() == BACKUP_HOME_PREFIX.as_bytes()
            {
                continue;
            }
        }
        let path = entry.path();
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(err) if is_not_found(&err) => continue,
            Err(err) => return Err(format!("could not inspect {}: {err}", path.display())),
        };
        let mut name = archive_entry_name(archive_prefix, &child_rel);
        let display_name = String::from_utf8_lossy(&name).into_owned();
        let mode = metadata.permissions().mode() & 0o777;
        if metadata.file_type().is_symlink() {
            let target = match fs::read_link(&path) {
                Ok(target) => target,
                Err(err) if is_not_found(&err) => continue,
                Err(err) => {
                    return Err(format!("could not read symlink {}: {err}", path.display()))
                }
            };
            let target = rewrite_backup_symlink_target(
                target.as_os_str().as_bytes(),
                backup_roots.0,
                backup_roots.1,
            );
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .external_attributes((0o120000 | mode) << 16)
                .name(&name);
            zip.start_file_with_options(options).map_err(|err| {
                format!("could not archive symlink {display_name}: {err}")
            })?;
            zip.write_all(&target)
                .map_err(|err| format!("could not write symlink {display_name}: {err}"))?;
        } else if metadata.is_dir() {
            name.push(b'/');
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .external_attributes((0o040000 | mode) << 16)
                .name(&name);
            zip.start_file_with_options(options).map_err(|err| {
                format!("could not archive directory {display_name}: {err}")
            })?;
            add_backup_directory(
                zip,
                host_root,
                &child_rel,
                archive_prefix,
                skip_volatile,
                backup_roots,
                total,
            )?;
        } else if metadata.is_file() {
            let mut source = match File::open(&path) {
                Ok(source) => source,
                Err(err) if is_not_found(&err) => continue,
                Err(err) => {
                    return Err(format!("could not open {}: {err}", path.display()))
                }
            };
            *total = total.saturating_add(metadata.len());
            let options = zip::write::SimpleFileOptions::default()
                .external_attributes((0o100000 | mode) << 16)
                .name(&name);
            zip.start_file_with_options(options)
                .map_err(|err| format!("could not archive {display_name}: {err}"))?;
            std::io::copy(&mut source, zip)
                .map_err(|err| format!("could not read {}: {err}", path.display()))?;
        }
    }
    Ok(())
}

fn add_backup_home(
    zip: &mut zip::ZipWriter<File>,
    host_home: &Path,
    backup_roots: (&Path, &Path),
) -> Result<(), String> {
    let metadata = match fs::symlink_metadata(host_home) {
        Ok(metadata) => metadata,
        Err(err) if is_not_found(&err) => return Ok(()),
        Err(err) => return Err(format!("could not inspect {}: {err}", host_home.display())),
    };
    if !metadata.is_dir() {
        return Ok(());
    }
    let mut marker = BACKUP_HOME_PREFIX.as_bytes().to_vec();
    marker.push(b'/');
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .external_attributes((0o040000 | (metadata.permissions().mode() & 0o777)) << 16)
        .name(&marker);
    zip.start_file_with_options(options)
        .map_err(|err| format!("could not archive guest home: {err}"))?;
    let mut ignored = 0u64;
    add_backup_directory(
        zip,
        host_home,
        Path::new(""),
        BACKUP_HOME_PREFIX.as_bytes(),
        false,
        backup_roots,
        &mut ignored,
    )
}

/// Archive the Debian rootfs while excluding bind-mounted/volatile paths, plus
/// the bind-mounted guest home (`/root`). Symlinks and Unix permission bits are
/// stored in the zip entries; live-removed files are skipped instead of failing
/// the backup.
pub(crate) fn backup_guest_rootfs(paths: &AndroidGuestPaths) -> Result<u64, String> {
    if !paths.rootfs.join("etc/debian_version").is_file() {
        return Err("Debian rootfs is not installed yet".to_string());
    }
    let backup = paths.base.join(ROOTFS_BACKUP_FILE);
    let tmp = paths
        .base
        .join(format!(".darky-rootfs-backup-{}.tmp", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let file = File::create(&tmp)
        .map_err(|err| format!("could not create backup archive: {err}"))?;
    let mut zip = zip::ZipWriter::new(file);
    let mut rootfs_bytes = 0u64;
    let result = (|| -> Result<(), String> {
        let roots = (paths.rootfs.as_path(), paths.host_home.as_path());
        add_backup_directory(
            &mut zip,
            &paths.rootfs,
            Path::new(""),
            b"",
            true,
            roots,
            &mut rootfs_bytes,
        )?;
        add_backup_home(&mut zip, &paths.host_home, roots)?;
        zip.finish()
            .map_err(|err| format!("could not finish backup archive: {err}"))?;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        fs::rename(&tmp, &backup)
            .map_err(|err| format!("could not install backup archive: {err}"))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    Ok(rootfs_bytes)
}

pub(crate) fn rootfs_backup_exists(paths: &AndroidGuestPaths) -> bool {
    paths.base.join(ROOTFS_BACKUP_FILE).is_file()
}

fn swap_restored_rootfs(
    paths: &AndroidGuestPaths,
    home_staging: Option<&Path>,
) -> Result<(), String> {
    let old_rootfs = paths.base.join("rootfs-old");
    let old_home = paths.base.join("home-old");
    let _ = fs::remove_dir_all(&old_rootfs);
    let _ = fs::remove_dir_all(&old_home);
    if paths.rootfs.exists() {
        fs::rename(&paths.rootfs, &old_rootfs)
            .map_err(|err| format!("could not move old rootfs aside: {err}"))?;
    }
    if let Err(err) = fs::rename(&paths.rootfs_staging, &paths.rootfs) {
        if old_rootfs.exists() && !paths.rootfs.exists() {
            let _ = fs::rename(&old_rootfs, &paths.rootfs);
        }
        return Err(format!("could not install restored rootfs: {err}"));
    }
    let rollback_rootfs = || {
        let _ = fs::remove_dir_all(&paths.rootfs);
        if old_rootfs.exists() {
            let _ = fs::rename(&old_rootfs, &paths.rootfs);
        }
    };
    if let Some(home_staging) = home_staging {
        if paths.host_home.exists() {
            if let Err(err) = fs::rename(&paths.host_home, &old_home) {
                rollback_rootfs();
                return Err(format!("could not move old guest home aside: {err}"));
            }
        }
        if let Err(err) = fs::rename(home_staging, &paths.host_home) {
            if old_home.exists() && !paths.host_home.exists() {
                let _ = fs::rename(&old_home, &paths.host_home);
            }
            rollback_rootfs();
            return Err(format!("could not install restored guest home: {err}"));
        }
        let _ = fs::set_permissions(&paths.host_home, fs::Permissions::from_mode(0o700));
    }
    let _ = fs::remove_dir_all(&old_rootfs);
    let _ = fs::remove_dir_all(&old_home);
    Ok(())
}

fn restore_guest_rootfs(
    paths: &AndroidGuestPaths,
    archive: &Path,
    version: &str,
) -> Result<(), String> {
    let home_staging = paths.base.join("home-staging");
    let _ = fs::remove_dir_all(&paths.rootfs_staging);
    let _ = fs::remove_dir_all(&home_staging);
    fs::create_dir_all(&paths.rootfs_staging)
        .map_err(|err| format!("could not create restore staging directory: {err}"))?;
    fs::create_dir_all(&home_staging)
        .map_err(|err| format!("could not create home restore staging directory: {err}"))?;
    let result = (|| -> Result<(), String> {
        set_guest_setup_progress(0.08);
        let has_home = extract_rootfs_backup_zip(
            archive,
            &paths.rootfs_staging,
            &home_staging,
            &paths.rootfs,
            &paths.host_home,
            |frac| {
                set_guest_setup_progress(0.08 + frac * 0.65);
            },
        )?;
        apply_runtime_overrides(
            &paths.rootfs_staging,
            Some(&paths.host_runtime),
            version,
        )?;
        set_guest_setup_progress(0.80);
        swap_restored_rootfs(paths, if has_home { Some(&home_staging) } else { None })?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&paths.rootfs_staging);
    }
    let _ = fs::remove_dir_all(&home_staging);
    result
}

fn extract_archive_zip_reader<R, F>(
    reader: R,
    archive_label: &str,
    dest: &Path,
    preserve_modes: bool,
    home_dest: Option<&Path>,
    restore_roots: Option<(&Path, &Path)>,
    mut on_progress: F,
) -> Result<bool, String>
where
    R: Read + Seek,
    F: FnMut(f32),
{
    let mut archive = zip::ZipArchive::new(reader)
        .map_err(|err| format!("invalid zip {archive_label}: {err}"))?;
    let total = archive.len().max(1);
    let mut home_seen = false;
    // Directory permissions are restored after extraction so a read-only
    // directory does not block extracting its children.
    let mut directory_modes: Vec<(PathBuf, u32)> = Vec::new();
    for index in 0..archive.len() {
        if guest_setup_cancelled() {
            return Err("guest setup cancelled".to_string());
        }
        if index % 16 == 0 || index + 1 == total {
            on_progress((index + 1) as f32 / total as f32);
        }
        let mut entry = archive
            .by_index(index)
            .map_err(|err| format!("corrupt zip entry in {archive_label}: {err}"))?;
        // Use the raw entry name so non-UTF-8 filenames survive backup and
        // restore byte-for-byte instead of being passed through cp437/lossy
        // text conversion.
        let mut raw_name: &[u8] = entry.name_raw();
        while let Some(rest) = raw_name.strip_prefix(b"./") {
            raw_name = rest;
        }
        let display_name = String::from_utf8_lossy(raw_name).into_owned();
        let (entry_dest, relative, in_home) = if let Some(home_dest) = home_dest {
            if raw_name.strip_suffix(b"/").unwrap_or(raw_name) == BACKUP_HOME_PREFIX.as_bytes() {
                home_seen = true;
                continue;
            }
            if let Some(rest) = raw_name
                .strip_prefix(BACKUP_HOME_PREFIX.as_bytes())
                .and_then(|rest| rest.strip_prefix(b"/"))
            {
                home_seen = true;
                let Some(relative) = safe_relative_bytes(rest) else {
                    return Err(format!("unsafe path in {archive_label}: {display_name}"));
                };
                (home_dest, relative, true)
            } else {
                let Some(relative) = safe_relative_bytes(raw_name) else {
                    return Err(format!("unsafe path in {archive_label}: {display_name}"));
                };
                (dest, relative, false)
            }
        } else {
            let Some(relative) = safe_relative_bytes(raw_name) else {
                return Err(format!("unsafe path in {archive_label}: {display_name}"));
            };
            (dest, relative, false)
        };
        let clean_name = display_name.clone();
        let logical_relative = if in_home {
            Path::new("root").join(&relative)
        } else {
            relative.clone()
        };
        let mode = entry.unix_mode().unwrap_or(0o100644);
        let kind = mode & 0o170000;
        let is_dir = entry.is_dir() || kind == 0o040000;
        if !matches!(kind, 0 | 0o040000 | 0o100000 | 0o120000) && !entry.is_dir() {
            return Err(format!(
                "unsafe entry type {mode:#o} in {archive_label}: {display_name}"
            ));
        }
        let target = entry_dest.join(&relative);
        if is_dir {
            ensure_zip_parent(entry_dest, &relative)?;
            match fs::symlink_metadata(&target) {
                Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
                    return Err(format!(
                        "refusing to replace non-directory with directory: {}",
                        target.display()
                    ));
                }
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    fs::create_dir(&target).map_err(|err| {
                        format!("could not create directory {}: {err}", target.display())
                    })?;
                }
                Err(err) => {
                    return Err(format!(
                        "could not inspect directory {}: {err}",
                        target.display()
                    ))
                }
            }
            if preserve_modes {
                // Keep owner access while extracting; restore the exact
                // archived mode once all entries are written.
                let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o700));
                directory_modes.push((target, mode & 0o777));
            } else {
                let _ = fs::set_permissions(
                    &target,
                    fs::Permissions::from_mode(sanitize_dir_mode(mode)),
                );
            }
            continue;
        }
        ensure_zip_parent(entry_dest, &relative)?;
        if let Ok(meta) = fs::symlink_metadata(&target) {
            if meta.is_dir() {
                return Err(format!(
                    "refusing to replace directory with file: {}",
                    target.display()
                ));
            }
            fs::remove_file(&target)
                .map_err(|err| format!("could not replace {}: {err}", target.display()))?;
        }
        if kind == 0o120000 {
            let mut link_target = Vec::new();
            entry
                .read_to_end(&mut link_target)
                .map_err(|err| format!("could not read symlink {}: {err}", target.display()))?;
            let guest_target = std::ffi::OsString::from_vec(link_target);
            if !safe_zip_symlink_target(&logical_relative, Path::new(&guest_target)) {
                return Err(format!(
                    "unsafe symlink target for {}: {}",
                    target.display(),
                    guest_target.to_string_lossy()
                ));
            }
            let link_target = if let Some((rootfs, home)) = restore_roots {
                std::ffi::OsString::from_vec(rewrite_restored_symlink_target(
                    guest_target.as_bytes(),
                    rootfs,
                    home,
                ))
            } else {
                guest_target
            };
            symlink(&link_target, &target)
                .map_err(|err| format!("could not create symlink {}: {err}", target.display()))?;
            continue;
        }
        let mut out = File::create(&target)
            .map_err(|err| format!("could not create {}: {err}", target.display()))?;
        std::io::copy(&mut entry, &mut out)
            .map_err(|err| format!("could not extract {}: {err}", target.display()))?;
        let permissions = if preserve_modes {
            // Always keep owner r/w on restored files so the non-root
            // Android app UID can overwrite or delete them on future resets.
            fs::Permissions::from_mode((mode & 0o777) | 0o600)
        } else {
            let executable = mode & 0o111 != 0
                || clean_name.starts_with("bin/")
                || clean_name.starts_with("libexec/")
                || clean_name.starts_with("lib/apt/apt-helper")
                || clean_name.starts_with("lib/apt/methods");
            if executable {
                fs::Permissions::from_mode((mode & 0o755) | 0o700)
            } else {
                encode_mode(mode)
            }
        };
        fs::set_permissions(&target, permissions)
            .map_err(|err| format!("could not chmod {}: {err}", target.display()))?;
    }
    if preserve_modes {
        directory_modes.sort_by_key(|(path, _)| std::cmp::Reverse(path.components().count()));
        for (path, mode) in directory_modes {
            // Keep owner rwx on restored directories so non-root Android
            // updates and `Reset Linux rootfs` never stall on 0555 dirs.
            fs::set_permissions(
                &path,
                fs::Permissions::from_mode((mode & 0o777) | 0o700),
            )
            .map_err(|err| format!("could not chmod {}: {err}", path.display()))?;
        }
    }
    Ok(home_seen)
}

/// Extract a bundled zip asset directly from the APK without copying the
/// whole archive to app storage first.
pub(crate) fn extract_asset_zip<F>(
    manager: &ndk::asset::AssetManager,
    name: &str,
    dest: &Path,
    on_progress: F,
) -> Result<(), String>
where
    F: FnMut(f32),
{
    let cname = CString::new(name).map_err(|_| format!("invalid asset name: {name}"))?;
    let asset = manager
        .open(&cname)
        .ok_or_else(|| format!("missing APK asset: {name}"))?;
    extract_archive_zip_reader(asset, name, dest, false, None, None, on_progress)?;
    Ok(())
}

/// Extract a user rootfs backup preserving the archived Unix mode bits and
/// symlinks. The archive is still checked for unsafe paths and symlink
/// escape just like the bundled rootfs archive. Home (`/root`) entries are
/// routed to `home_dest`; returns whether the backup contained a home tree.
fn extract_rootfs_backup_zip<F>(
    archive_path: &Path,
    dest: &Path,
    home_dest: &Path,
    rootfs: &Path,
    home: &Path,
    on_progress: F,
) -> Result<bool, String>
where
    F: FnMut(f32),
{
    let file = File::open(archive_path)
        .map_err(|err| format!("could not open {}: {err}", archive_path.display()))?;
    let label = archive_path.display().to_string();
    extract_archive_zip_reader(
        file,
        &label,
        dest,
        true,
        Some(home_dest),
        Some((rootfs, home)),
        on_progress,
    )
}

pub(crate) fn write_guest_file(path: &Path, content: &str, mode: u32) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("darky-file");
    let sequence = ATOMIC_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(
        ".{file_name}.darky-tmp-{}-{sequence}",
        std::process::id()
    ));
    let result = (|| -> Result<(), String> {
        fs::write(&tmp, content)
            .map_err(|err| format!("could not write {}: {err}", path.display()))?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))
            .map_err(|err| format!("could not chmod {}: {err}", path.display()))?;
        fs::rename(&tmp, path)
            .map_err(|err| format!("could not replace {}: {err}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub(crate) fn patch_zshrc(path: &Path) -> Result<(), String> {
    if !path.is_file() || path.symlink_metadata().map(|m| m.file_type().is_symlink()).unwrap_or(false) {
        return Ok(());
    }
    let mut text = fs::read_to_string(path)
        .map_err(|err| format!("could not read {}: {err}", path.display()))?;
    let mut changed = false;
    let old_loop = "for __darky_hook in /etc/zsh/zshrc.d/*.zsh; do";
    let fixed_loop = "for __darky_hook in /etc/zsh/zshrc.d/*.zsh(N); do";
    if text.contains(old_loop) {
        text = text.replace(old_loop, fixed_loop);
        changed = true;
    }
    if !text.contains("Darky shell integration") {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str("\n# Darky shell integration: 00-darky-osc7.zsh\n");
        text.push_str(ZSH_HOOK_LOOP);
        changed = true;
    }
    if changed {
        let mode = fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o7777)
            .unwrap_or(0o644);
        write_guest_file(path, &text, mode)?;
    }
    Ok(())
}

fn ensure_helper_symlinks(staging: &Path) -> Result<(), String> {
    let helper = staging.join("usr/local/bin/darky");
    if !helper.is_file() {
        return Err("Android guest rootfs is missing /usr/local/bin/darky".to_string());
    }
    let _ = fs::set_permissions(&helper, fs::Permissions::from_mode(0o755));
    for name in HELPER_SYMLINKS {
        let link = staging.join("usr/local/bin").join(name);
        let _ = fs::remove_file(&link);
        symlink("darky", &link)
            .map_err(|err| format!("could not create /usr/local/bin/{name}: {err}"))?;
    }
    Ok(())
}

pub(crate) fn apply_runtime_overrides(
    staging: &Path,
    runtime: Option<&Path>,
    version: &str,
) -> Result<(), String> {
    for rel in [
        "dev",
        "proc",
        "sys",
        "system",
        "apex",
        "vendor",
        "product",
        "system_ext",
        "odm",
        "storage",
        "sdcard",
        "mnt",
        "tmp",
        "var/tmp",
        "dev/shm",
        "root",
        "run/darky",
        "var/cache/darky",
        "data/data/dev.darky.darky",
        "data/user/0/dev.darky.darky",
        "usr/local/bin",
        "usr/local/sbin",
        "usr/share/terminfo/d",
        "etc/darky",
        "etc/profile.d",
        "etc/zsh/zshrc.d",
        "etc/fish/conf.d",
        "etc/apt/apt.conf.d",
        "etc/apt/sources.list.d",
    ] {
        fs::create_dir_all(staging.join(rel))
            .map_err(|err| format!("could not create rootfs directory {rel}: {err}"))?;
    }
    for rel in ["tmp", "var/tmp"] {
        let dir = staging.join(rel);
        let _ = fs::create_dir_all(&dir);
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o1777));
    }

    // Preserve user customizations (mirrors) and only seed defaults when the
    // files are absent. Darky-owned configs are still refreshed on update.
    let sources_path = staging.join("etc/apt/sources.list.d/debian.sources");
    if fs::symlink_metadata(&sources_path).is_err() {
        write_guest_file(&sources_path, APT_SOURCES, 0o644)?;
    }
    write_guest_file(
        &staging.join("etc/apt/apt.conf.d/99-darky"),
        APT_CONF,
        0o644,
    )?;
    write_guest_file(&staging.join("usr/sbin/policy-rc.d"), POLICY_RC_D, 0o755)?;
    write_guest_file(
        &staging.join("usr/local/sbin/darky-dpkg-hook"),
        DPKG_HOOK_SH,
        0o755,
    )?;
    write_guest_file(
        &staging.join("etc/resolv.conf"),
        "# Written by Darky at runtime.\nnameserver 1.1.1.1\nnameserver 8.8.8.8\n",
        0o644,
    )?;
    write_guest_file(&staging.join("etc/hostname"), "darky\n", 0o644)?;
    let hosts_path = staging.join("etc/hosts");
    if fs::symlink_metadata(&hosts_path).is_err() {
        write_guest_file(&hosts_path, "127.0.0.1 localhost\n::1 localhost\n", 0o644)?;
    }

    // The guest reports its working directory through OSC 7 because proot
    // keeps the traced shell's kernel cwd at the launch directory. Write the
    // shell hooks on every update instead of deleting packaged copies.
    write_guest_file(
        &staging.join("etc/profile.d/00-darky-osc7.sh"),
        OSC7_SH,
        0o644,
    )?;
    write_guest_file(
        &staging.join("etc/zsh/zshrc.d/00-darky-osc7.zsh"),
        OSC7_ZSH,
        0o644,
    )?;
    write_guest_file(
        &staging.join("etc/fish/conf.d/darky-osc7.fish"),
        OSC7_FISH,
        0o644,
    )?;
    patch_zshrc(&staging.join("etc/zsh/zshrc"))?;

    let helper = staging.join("usr/local/bin/darky");
    if let Some(runtime) = runtime {
        let new_helper = runtime.join("bin/darky-helper");
        if new_helper.is_file() {
            let mut source = File::open(&new_helper)
                .map_err(|err| format!("could not open new Android helper: {err}"))?;
            let tmp = helper.with_extension("new");
            let mut out = File::create(&tmp)
                .map_err(|err| format!("could not create new Android helper: {err}"))?;
            std::io::copy(&mut source, &mut out)
                .map_err(|err| format!("could not copy new Android helper: {err}"))?;
            out.flush()
                .map_err(|err| format!("could not flush new Android helper: {err}"))?;
            let _ = out.sync_all();
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))
                .map_err(|err| format!("could not chmod new Android helper: {err}"))?;
            fs::rename(&tmp, &helper)
                .map_err(|err| format!("could not install new Android helper: {err}"))?;
        }
    }
    if !helper.is_file() {
        return Err("Android guest rootfs is missing /usr/local/bin/darky".to_string());
    }
    let _ = fs::set_permissions(&helper, fs::Permissions::from_mode(0o755));
    ensure_helper_symlinks(staging)?;
    install_darky_terminfo(staging)?;

    write_guest_file(
        &staging.join("etc/darky/rootfs-version"),
        &format!("{version}\n"),
        0o600,
    )?;
    Ok(())
}

pub(crate) fn mark_fail(paths: &AndroidGuestPaths, message: &str) {
    let _ = fs::write(&paths.fail_marker, format!("{message}\n"));
    log::error!("Android guest setup failed: {message}");
    GUEST_SETUP_RUNNING.store(false, Ordering::SeqCst);
    let progress = GUEST_SETUP
        .lock()
        .map(|state| state.progress)
        .unwrap_or(0.0);
    update_guest_setup(GuestSetupPhase::Failed, progress, Some(message.to_string()));
}

pub(crate) fn swap_guest_tree(paths: &AndroidGuestPaths) -> Result<(), String> {
    let old_rootfs = paths.base.join("rootfs-old");
    let old_runtime = paths.base.join("runtime-old");
    let _ = fs::remove_dir_all(&old_rootfs);
    let _ = fs::remove_dir_all(&old_runtime);
    if paths.rootfs.exists() {
        fs::rename(&paths.rootfs, &old_rootfs)
            .map_err(|err| format!("could not move old rootfs aside: {err}"))?;
    }
    if paths.host_runtime.exists() {
        if let Err(err) = fs::rename(&paths.host_runtime, &old_runtime) {
            let _ = fs::rename(&old_rootfs, &paths.rootfs);
            return Err(format!("could not move old runtime aside: {err}"));
        }
    }
    if let Err(err) = fs::rename(&paths.rootfs_staging, &paths.rootfs) {
        if old_runtime.exists() && !paths.host_runtime.exists() {
            let _ = fs::rename(&old_runtime, &paths.host_runtime);
        }
        if old_rootfs.exists() && !paths.rootfs.exists() {
            let _ = fs::rename(&old_rootfs, &paths.rootfs);
        }
        return Err(format!("could not install extracted rootfs: {err}"));
    }
    if let Err(err) = fs::rename(&paths.runtime_staging, &paths.host_runtime) {
        let _ = fs::remove_dir_all(&paths.rootfs);
        if old_rootfs.exists() {
            let _ = fs::rename(&old_rootfs, &paths.rootfs);
        }
        if old_runtime.exists() && !paths.host_runtime.exists() {
            let _ = fs::rename(&old_runtime, &paths.host_runtime);
        }
        return Err(format!("could not install extracted runtime: {err}"));
    }
    let _ = fs::remove_dir_all(&old_rootfs);
    let _ = fs::remove_dir_all(&old_runtime);
    Ok(())
}

pub(crate) fn seed_guest_home(paths: &AndroidGuestPaths) {
    for name in [".profile", ".bashrc"] {
        let source = paths.rootfs.join("root").join(name);
        let dest = paths.host_home.join(name);
        if dest.exists() || !source.is_file() {
            continue;
        }
        if let Ok(contents) = fs::read(&source) {
            if fs::write(&dest, contents).is_ok() {
                let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o644));
            }
        }
    }
}

/// Decide how an app update treats an existing guest rootfs. Once a valid
/// Debian rootfs exists, only the host runtime/helper/config are refreshed;
/// `rootfs.zip` is extracted only for a fresh install or explicit reset.
pub(crate) fn guest_update_action(rootfs_ready: bool, runtime_ready: bool, version_matches: bool) -> GuestUpdate {
    if rootfs_ready && runtime_ready && version_matches {
        GuestUpdate::UpToDate
    } else if rootfs_ready {
        GuestUpdate::UpdateRuntime
    } else {
        GuestUpdate::FreshExtract
    }
}

pub(crate) fn swap_runtime_tree(paths: &AndroidGuestPaths) -> Result<(), String> {
    let old_runtime = paths.base.join("runtime-old");
    let _ = fs::remove_dir_all(&old_runtime);
    if paths.host_runtime.exists() {
        fs::rename(&paths.host_runtime, &old_runtime)
            .map_err(|err| format!("could not move old runtime aside: {err}"))?;
    }
    if let Err(err) = fs::rename(&paths.runtime_staging, &paths.host_runtime) {
        if old_runtime.exists() && !paths.host_runtime.exists() {
            let _ = fs::rename(&old_runtime, &paths.host_runtime);
        }
        return Err(format!("could not install extracted runtime: {err}"));
    }
    let _ = fs::remove_dir_all(&old_runtime);
    Ok(())
}

pub(crate) fn configure_guest_fastfetch() {
    match crate::integrations::ensure_fastfetch_config() {
        Ok(true) => log::info!("configured fastfetch for a phone-size terminal"),
        Ok(false) => {}
        Err(err) => log::warn!("could not configure fastfetch: {err}"),
    }
}

pub(crate) fn extract_android_assets(
    manager: &ndk::asset::AssetManager,
    paths: &AndroidGuestPaths,
) -> Result<(), String> {
    let abi = android_abi();
    if abi == "unsupported" {
        return Err("this Android ABI is not supported by the bundled Debian guest".to_string());
    }
    let version = read_asset_string(manager, &format!("android/{abi}/version"))?;
    let version = version.trim().to_string();
    let current = fs::read_to_string(&paths.version_marker)
        .ok()
        .map(|value| value.trim().to_string());
    let rootfs_ready = paths.rootfs.join("etc/debian_version").is_file();
    let runtime_ready = paths.host_runtime.join("bin/darky-helper").is_file();
    let version_matches = current.as_deref() == Some(version.as_str());
    if guest_setup_cancelled() {
        return Err("guest setup cancelled".to_string());
    }
    let restore_marker = paths.base.join(".darky-restore-requested");
    if restore_marker.is_file() {
        let backup = paths.base.join(ROOTFS_BACKUP_FILE);
        if backup.is_file() {
            log::info!("restoring Android guest rootfs from {}", backup.display());
            // If the app was updated (or host_runtime is missing) alongside a
            // queued restore, refresh runtime.zip first so apply_runtime_overrides
            // installs the current guest helper.
            if !runtime_ready || !version_matches {
                let runtime_result = (|| -> Result<(), String> {
                    let _ = fs::remove_dir_all(&paths.runtime_staging);
                    fs::create_dir_all(&paths.runtime_staging).map_err(|err| {
                        format!("could not create runtime staging directory: {err}")
                    })?;
                    extract_asset_zip(
                        manager,
                        &format!("android/{abi}/runtime.zip"),
                        &paths.runtime_staging,
                        |_| {},
                    )?;
                    swap_runtime_tree(paths)?;
                    Ok(())
                })();
                let _ = fs::remove_dir_all(&paths.runtime_staging);
                if let Err(err) = runtime_result {
                    log::warn!("could not refresh Android runtime before restore: {err}");
                }
            }
            restore_guest_rootfs(paths, &backup, &version).map_err(|err| {
                // Keep the restore marker so a retry can finish restoring the
                // backup, and surface the failure instead of silently booting
                // the old rootfs.
                log::warn!("could not restore Android guest rootfs backup: {err}");
                format!("could not restore rootfs backup: {err}")
            })?;
            let _ = fs::remove_file(&restore_marker);
            seed_guest_home(paths);
            let _ = write_guest_network_config(paths);
            configure_guest_fastfetch();
            if guest_setup_cancelled() {
                return Err("guest setup cancelled".to_string());
            }
            set_guest_setup_progress(0.98);
            fs::write(&paths.ready_marker, "ready\n")
                .map_err(|err| format!("could not write ready marker: {err}"))?;
            return Ok(());
        } else {
            let _ = fs::remove_file(&restore_marker);
            return Err("restore requested but no rootfs backup exists".to_string());
        }
    }
    let action = guest_update_action(rootfs_ready, runtime_ready, version_matches);
    set_guest_setup_progress(0.05);
    if action == GuestUpdate::UpToDate {
        ensure_helper_symlinks(&paths.rootfs)?;
        install_darky_terminfo(&paths.rootfs)?;
        seed_guest_home(paths);
        let _ = write_guest_network_config(paths);
        let _ = fs::write(&paths.ready_marker, "ready\n");
        return Ok(());
    }
    if action == GuestUpdate::UpdateRuntime {
        // Preserve the complete user Debian rootfs (apt packages, dotfiles,
        // system changes) across app updates; only refresh the host runtime,
        // helper binary and Darky-managed config/hooks in place.
        log::info!("updating Debian guest runtime for {abi} without replacing rootfs");
        let result = (|| -> Result<(), String> {
            let _ = fs::remove_dir_all(&paths.runtime_staging);
            fs::create_dir_all(&paths.runtime_staging).map_err(|err| {
                format!("could not create runtime staging directory: {err}")
            })?;
            set_guest_setup_progress(0.15);
            set_guest_setup_progress(0.25);
            extract_asset_zip(
                manager,
                &format!("android/{abi}/runtime.zip"),
                &paths.runtime_staging,
                |frac| {
                    set_guest_setup_progress(0.25 + frac * 0.35);
                },
            )?;
            set_guest_setup_progress(0.62);
            swap_runtime_tree(paths)?;
            set_guest_setup_progress(0.72);
            apply_runtime_overrides(&paths.rootfs, Some(&paths.host_runtime), &version)?;
            set_guest_setup_progress(0.88);
            Ok(())
        })();
        let _ = fs::remove_dir_all(&paths.runtime_staging);
        result?;
        seed_guest_home(paths);
        let _ = write_guest_network_config(paths);
        set_guest_setup_progress(0.92);
        configure_guest_fastfetch();
        if guest_setup_cancelled() {
            return Err("guest setup cancelled".to_string());
        }
        set_guest_setup_progress(0.96);
        fs::write(&paths.ready_marker, "ready\n")
            .map_err(|err| format!("could not write ready marker: {err}"))?;
        spawn_guest_package_repair();
        return Ok(());
    }

    log::info!("extracting Debian guest userland for {abi}");
    let _ = fs::remove_dir_all(&paths.rootfs_staging);
    let _ = fs::remove_dir_all(&paths.runtime_staging);
    fs::create_dir_all(&paths.rootfs_staging)
        .map_err(|err| format!("could not create rootfs staging directory: {err}"))?;
    fs::create_dir_all(&paths.runtime_staging)
        .map_err(|err| format!("could not create runtime staging directory: {err}"))?;
    let result = (|| -> Result<(), String> {
        set_guest_setup_progress(0.06);
        extract_asset_zip(
            manager,
            &format!("android/{abi}/rootfs.zip"),
            &paths.rootfs_staging,
            |frac| {
                set_guest_setup_progress(0.10 + frac * 0.62);
            },
        )?;
        set_guest_setup_progress(0.74);
        extract_asset_zip(
            manager,
            &format!("android/{abi}/runtime.zip"),
            &paths.runtime_staging,
            |frac| {
                set_guest_setup_progress(0.76 + frac * 0.08);
            },
        )?;
        if guest_setup_cancelled() {
            return Err("guest setup cancelled".to_string());
        }
        set_guest_setup_progress(0.85);
        apply_runtime_overrides(
            &paths.rootfs_staging,
            Some(&paths.runtime_staging),
            &version,
        )?;
        set_guest_setup_progress(0.90);
        if guest_setup_cancelled() {
            return Err("guest setup cancelled".to_string());
        }
        swap_guest_tree(paths)?;
        seed_guest_home(paths);
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&paths.rootfs_staging);
        let _ = fs::remove_dir_all(&paths.runtime_staging);
    }
    result?;
    let _ = write_guest_network_config(paths);
    configure_guest_fastfetch();
    if guest_setup_cancelled() {
        return Err("guest setup cancelled".to_string());
    }
    set_guest_setup_progress(0.98);
    fs::write(&paths.ready_marker, "ready\n")
        .map_err(|err| format!("could not write ready marker: {err}"))?;
    Ok(())
}

/// After a runtime update, finish any dpkg transaction that was left
/// half-configured by an older proot hard-link bug. Runs in the background
/// once the guest is ready so it never delays app startup.
pub(crate) fn run_guest_package_command(args: &[&str]) -> Result<std::process::Output, String> {
    let mut argv = vec![
        "/usr/bin/env".to_string(),
        "DEBIAN_FRONTEND=noninteractive".to_string(),
    ];
    argv.extend(args.iter().map(|arg| (*arg).to_string()));
    darky_core::pty::run_android_guest(&argv)
}

pub(crate) fn spawn_guest_package_repair() {
    let spawn = thread::Builder::new()
        .name("darky-guest-repair".into())
        .spawn(|| {
            with_guest_package_lock(|| {
                if guest_setup_cancelled() {
                    return;
                }
                let dpkg = darky_core::pty::guest_to_host("/usr/bin/dpkg");
                if !dpkg.is_file() {
                    return;
                }
                match run_guest_package_command(&["/usr/bin/dpkg", "--audit"]) {
                    Ok(output) if output.status.success() && output.stdout.is_empty() => return,
                    Ok(output) if !output.status.success() => {
                        log::warn!("guest package audit failed with status {}", output.status);
                        return;
                    }
                    Ok(_) => {}
                    Err(err) => {
                        log::warn!("guest package audit failed: {err}");
                        return;
                    }
                }
                if guest_setup_cancelled() {
                    return;
                }
                let need_apt =
                    match run_guest_package_command(&["/usr/bin/dpkg", "--configure", "-a"]) {
                        Ok(output) if output.status.success() => false,
                        Ok(output) => {
                            log::warn!(
                                "guest dpkg configure failed with status {}",
                                output.status
                            );
                            true
                        }
                        Err(err) => {
                            log::warn!("guest package repair failed: {err}");
                            true
                        }
                    };
                if need_apt && !guest_setup_cancelled() {
                    match run_guest_package_command(&[
                        "/usr/bin/apt-get",
                        "--fix-broken",
                        "--yes",
                        "install",
                    ]) {
                        Ok(output) if output.status.success() => {}
                        Ok(output) => log::warn!(
                            "guest apt package repair failed with status {}",
                            output.status
                        ),
                        Err(err) => log::warn!("guest apt package repair failed: {err}"),
                    }
                }
            });
        });
    if let Err(err) = spawn {
        log::warn!("could not start guest package repair thread: {err}");
    }
}

pub(crate) fn guest_setup_cancelled() -> bool {
    GUEST_SETUP_CANCEL.load(Ordering::SeqCst)
}

pub(crate) fn cancel_guest_setup() {
    GUEST_SETUP_CANCEL.store(true, Ordering::SeqCst);
    if let Ok(mut slot) = GUEST_SETUP_THREAD.lock() {
        // Detach instead of joining: the thread may be inside a blocking
        // proot/apt command. It observes the cancellation flag and exits.
        *slot = None;
    }
}

pub(crate) fn start_android_guest_setup(app: &AndroidApp, paths: AndroidGuestPaths) -> bool {
    if GUEST_SETUP_RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return false;
    }
    GUEST_SETUP_CANCEL.store(false, Ordering::SeqCst);
    update_guest_setup(GuestSetupPhase::Working, 0.01, None);
    let manager = app.asset_manager();
    let fail_paths = paths.clone();
    let spawn = thread::Builder::new()
        .name("darky-android-guest".into())
        .spawn(move || {
            let result = extract_android_assets(&manager, &paths);
            if guest_setup_cancelled() {
                GUEST_SETUP_RUNNING.store(false, Ordering::SeqCst);
                update_guest_setup(GuestSetupPhase::Idle, 0.0, None);
            } else {
                match result {
                    Ok(()) => {
                        GUEST_SETUP_RUNNING.store(false, Ordering::SeqCst);
                        update_guest_setup(GuestSetupPhase::Ready, 1.0, None);
                        log::info!(
                            "Android guest setup ready for {}",
                            android_abi()
                        );
                    }
                    Err(err) => mark_fail(&paths, &err),
                }
            }
        });
    match spawn {
        Ok(handle) => {
            if let Ok(mut slot) = GUEST_SETUP_THREAD.lock() {
                *slot = Some(handle);
            }
            true
        }
        Err(err) => {
            mark_fail(
                &fail_paths,
                &format!("could not start Android guest setup thread: {err}"),
            );
            false
        }
    }
}

/// Retry a failed first-launch guest extraction from the Settings/error UI.
pub fn retry_guest_setup() -> bool {
    if GUEST_SETUP_RUNNING.load(Ordering::SeqCst) {
        return false;
    }
    let app = APP.read().ok().and_then(|slot| slot.clone());
    let Some(app) = app else {
        return false;
    };
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|slot| slot.clone())
    else {
        return false;
    };
    let _ = fs::remove_file(&paths.fail_marker);
    GUEST_SETUP_CANCEL.store(false, Ordering::SeqCst);
    start_android_guest_setup(&app, paths)
}

/// Cancel a pending rootfs restore after a failed restore attempt: remove the
/// restore marker and retry normal guest startup with the existing rootfs.
pub fn cancel_guest_restore() -> bool {
    if GUEST_SETUP_RUNNING.load(Ordering::SeqCst) {
        return false;
    }
    let app = APP.read().ok().and_then(|slot| slot.clone());
    let Some(app) = app else {
        return false;
    };
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|slot| slot.clone())
    else {
        return false;
    };
    let _ = fs::remove_file(paths.base.join(".darky-restore-requested"));
    let _ = fs::remove_file(&paths.fail_marker);
    GUEST_SETUP_CANCEL.store(false, Ordering::SeqCst);
    start_android_guest_setup(&app, paths)
}

pub(crate) fn valid_dns_server(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 64 || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let base = trimmed.split('%').next().unwrap_or(trimmed);
    base.parse::<std::net::IpAddr>().is_ok()
}

pub(crate) fn android_dns_servers() -> Option<Vec<String>> {
    let servers = with_activity(|env, activity| -> jni::errors::Result<Vec<String>> {
        let service = env.new_string("connectivity")?;
        let manager = env
            .call_method(
                activity,
                jni_str!("getSystemService"),
                jni_sig!((java.lang.String) -> java.lang.Object),
                &[JValue::Object(service.as_ref())],
            )?
            .l()?;
        if manager.is_null() {
            return Ok(Vec::new());
        }
        let network = env
            .call_method(
                &manager,
                jni_str!("getActiveNetwork"),
                jni_sig!("()Landroid/net/Network;"),
                &[],
            )?
            .l()?;
        if network.is_null() {
            return Ok(Vec::new());
        }
        let properties = env
            .call_method(
                &manager,
                jni_str!("getLinkProperties"),
                jni_sig!("(Landroid/net/Network;)Landroid/net/LinkProperties;"),
                &[JValue::Object(network.as_ref())],
            )?
            .l()?;
        if properties.is_null() {
            return Ok(Vec::new());
        }
        let list = env
            .call_method(
                &properties,
                jni_str!("getDnsServers"),
                jni_sig!("()Ljava/util/List;"),
                &[],
            )?
            .l()?;
        if list.is_null() {
            return Ok(Vec::new());
        }
        let count = env
            .call_method(&list, jni_str!("size"), jni_sig!("()I"), &[])?
            .i()?;
        let mut out = Vec::new();
        for index in 0..count.clamp(0, 8) {
            let address = env
                .call_method(
                    &list,
                    jni_str!("get"),
                    jni_sig!("(I)Ljava/lang/Object;"),
                    &[JValue::Int(index)],
                )?
                .l()?;
            if address.is_null() {
                continue;
            }
            let text = env
                .call_method(
                    &address,
                    jni_str!("getHostAddress"),
                    jni_sig!("()Ljava/lang/String;"),
                    &[],
                )?
                .l()?;
            if text.is_null() {
                continue;
            }
            out.push(java_string(env, &text)?);
        }
        Ok(out)
    })?;
    Some(servers)
}

pub(crate) fn write_atomic_file(path: &Path, content: &str, mode: u32) -> Result<(), String> {
    if let Ok(existing) = fs::read(path) {
        if existing == content.as_bytes() {
            return Ok(());
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
    }
    let sequence = ATOMIC_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("tmp");
    let tmp = path.with_file_name(format!(
        ".{name}.{}.{nanos}.{sequence}.tmp",
        std::process::id()
    ));
    let result = (|| -> Result<(), String> {
        fs::write(&tmp, content)
            .map_err(|err| format!("could not write {}: {err}", tmp.display()))?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))
            .map_err(|err| format!("could not chmod {}: {err}", tmp.display()))?;
        fs::rename(&tmp, path).map_err(|err| format!("could not replace {}: {err}", path.display()))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub(crate) fn write_guest_network_config(paths: &AndroidGuestPaths) -> Result<(), String> {
    let rootfs = &paths.rootfs;
    if !rootfs.join("etc/debian_version").is_file() {
        return Ok(());
    }
    let mut dns = android_dns_servers().unwrap_or_default();
    dns.retain(|server| valid_dns_server(server));
    let mut normalized: Vec<String> = Vec::new();
    for server in dns {
        let base = server
            .trim()
            .split('%')
            .next()
            .unwrap_or(server.trim())
            .to_string();
        if !normalized.contains(&base) {
            normalized.push(base);
        }
    }
    if normalized.is_empty() {
        normalized = DEFAULT_DNS
            .iter()
            .map(|server| (*server).to_string())
            .collect();
    }
    let mut resolv = String::from("# Written by Darky.\n");
    for server in normalized {
        resolv.push_str(&format!("nameserver {server}\n"));
    }
    write_atomic_file(&rootfs.join("etc/resolv.conf"), &resolv, 0o644)?;
    let hosts_path = rootfs.join("etc/hosts");
    if fs::symlink_metadata(&hosts_path).is_err() {
        write_atomic_file(&hosts_path, "127.0.0.1 localhost\n::1 localhost\n", 0o644)?;
    }
    Ok(())
}

/// Schedule a full Debian guest reinstall on the next launch. The existing
/// rootfs is removed in `prepare_environment` before extraction starts.
pub fn request_guest_reset() -> bool {
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().cloned())
    else {
        return false;
    };
    match write_atomic_file(&paths.base.join(".darky-reset-requested"), "reset\n", 0o600) {
        Ok(()) => true,
        Err(err) => {
            log::warn!("could not schedule Android guest reset: {err}");
            false
        }
    }
}

/// Start an explicit rootfs restore on the next setup/launch. The restore
/// itself runs on the background guest-setup thread before extraction.
pub fn request_guest_restore() -> bool {
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().cloned())
    else {
        return false;
    };
    if !rootfs_backup_exists(&paths) {
        return false;
    }
    write_atomic_file(&paths.base.join(".darky-restore-requested"), "restore\n", 0o600).is_ok()
}

fn finish_rootfs_task(outcome: RootfsTaskOutcome) {
    let is_backup = matches!(outcome, RootfsTaskOutcome::Backup(_));
    if let Ok(mut queue) = ROOTFS_TASK_RESULT.lock() {
        queue.push_back(outcome);
    }
    if is_backup {
        ROOTFS_BACKUP_ACTIVE.store(false, Ordering::SeqCst);
    } else {
        ROOTFS_USAGE_ACTIVE.store(false, Ordering::SeqCst);
    }
    wake_event_loop();
}

/// Archive the guest rootfs on a worker thread for the Settings UI.
pub fn start_rootfs_backup() -> bool {
    if ROOTFS_BACKUP_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return false;
    }
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().cloned())
    else {
        ROOTFS_BACKUP_ACTIVE.store(false, Ordering::SeqCst);
        return false;
    };
    let spawn = thread::Builder::new()
        .name("darky-rootfs-backup".into())
        .spawn(move || {
            let outcome = backup_guest_rootfs(&paths);
            finish_rootfs_task(RootfsTaskOutcome::Backup(outcome));
        });
    if spawn.is_err() {
        ROOTFS_BACKUP_ACTIVE.store(false, Ordering::SeqCst);
        return false;
    }
    true
}

/// Measure rootfs disk usage without following symlinks on a worker thread.
pub fn start_rootfs_usage() -> bool {
    if ROOTFS_USAGE_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return false;
    }
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().cloned())
    else {
        ROOTFS_USAGE_ACTIVE.store(false, Ordering::SeqCst);
        return false;
    };
    let spawn = thread::Builder::new()
        .name("darky-rootfs-usage".into())
        .spawn(move || {
            let outcome = rootfs_disk_usage(&paths.rootfs);
            finish_rootfs_task(RootfsTaskOutcome::Usage(outcome));
        });
    if spawn.is_err() {
        ROOTFS_USAGE_ACTIVE.store(false, Ordering::SeqCst);
        return false;
    }
    true
}

pub fn poll_rootfs_task() -> Option<RootfsTaskOutcome> {
    ROOTFS_TASK_RESULT
        .lock()
        .ok()
        .and_then(|mut queue| queue.pop_front())
}

pub fn rootfs_backup_running() -> bool {
    ROOTFS_BACKUP_ACTIVE.load(Ordering::SeqCst)
}

pub fn rootfs_backup_available() -> bool {
    ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().map(rootfs_backup_exists))
        .unwrap_or(false)
}

pub fn format_rootfs_size(bytes: u64) -> String {
    format_storage_size(bytes)
}
