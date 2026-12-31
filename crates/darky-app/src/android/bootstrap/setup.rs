use super::*;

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
        if state.phase == phase && state.error == error && (progress - state.progress).abs() < 0.01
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
    let _ = fs::set_permissions(
        host_tmp.join(PICKED_DIR_NAME),
        fs::Permissions::from_mode(0o700),
    );
    let _ = fs::set_permissions(&base, fs::Permissions::from_mode(0o700));
    if let Err(err) = crate::audio_conf::ensure_audio_fifo(&host_apps) {
        log::warn!("could not prepare Android audio FIFO: {err}");
    }

    // A user-confirmed "Reset Linux rootfs" removes the guest at the next
    // launch, where extraction starts from the packaged rootfs again. Do not
    // run destructive prepare work when this cold start is only an ACTION_EXIT.
    let destructive_prepare = should_run_destructive_prepare(exit_requested());
    let reset_marker = base.join(".darky-reset-requested");
    if destructive_prepare && reset_marker.is_file() {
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
    if destructive_prepare {
        let _ = fs::remove_file(&paths.ready_marker);
        let _ = fs::remove_file(&paths.fail_marker);
    }

    let sdk_int = android_sdk_int();
    if let Some(zone) =
        android_timezone().and_then(|value| darky_core::pty::normalize_timezone_id(&value))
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
    if let Err(err) = crate::rootfs_util::ensure_root_storage_aliases(&paths.rootfs, Path::new("/sdcard"))
    {
        log::warn!("could not prepare root storage aliases: {err}");
    }
    paths
}

pub(crate) fn read_asset_string(
    manager: &ndk::asset::AssetManager,
    name: &str,
) -> Result<String, String> {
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
                        log::info!("Android guest setup ready for {}", android_abi());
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


/// Whether cold-start preparation may delete guest state. An ACTION_EXIT
/// launch must not destroy markers or a pending reset.
pub(crate) fn should_run_destructive_prepare(exit_requested: bool) -> bool {
    !exit_requested
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_request_skips_destructive_prepare() {
        assert!(!should_run_destructive_prepare(true));
        assert!(should_run_destructive_prepare(false));
    }
}
