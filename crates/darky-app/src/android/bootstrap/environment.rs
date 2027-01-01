use super::*;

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
        "etc/ssh/ssh_config.d",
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
    // These directories are only bind-mount skeletons. Ensure existing
    // entries (for example from an older archive with mode 000) cannot block
    // rootfs backup/usage traversal.
    for (rel, mode) in [
        ("data", 0o755),
        ("data/data", 0o755),
        ("data/user", 0o755),
        ("data/user/0", 0o755),
        ("data/data/dev.darky.darky", 0o700),
        ("data/user/0/dev.darky.darky", 0o700),
    ] {
        let dir = staging.join(rel);
        let _ = fs::create_dir_all(&dir);
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(mode));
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
    if let Some(runtime) = runtime {
        crate::audio_conf::install_alsa_plugin(staging, runtime)
            .map_err(|err| format!("could not install guest ALSA plugin: {err}"))?;
    }
    crate::audio_conf::ensure_alsa_config(staging)
        .map_err(|err| format!("could not configure guest ALSA audio: {err}"))?;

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
        &staging.join("etc/ssh/ssh_config.d/10-darky.conf"),
        darky_core::snippets::DARKY_SSH_CONFIG,
        0o644,
    )?;
    write_guest_file(
        &staging.join("etc/darky/rootfs-version"),
        &format!("{version}\n"),
        0o600,
    )?;
    if let Err(err) =
        crate::rootfs_util::ensure_root_storage_aliases(staging, Path::new("/sdcard"))
    {
        log::warn!("could not prepare root storage aliases: {err}");
    }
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
    let fastfetch = paths
        .host_home
        .join(".config/fastfetch/config.jsonc");
    if let Err(err) = crate::integrations::seed_fastfetch_config_at(&fastfetch) {
        log::warn!("could not seed fastfetch config: {err}");
    }
}

/// Decide how an app update treats an existing guest rootfs. Once a valid
/// Debian rootfs exists, only the host runtime/helper/config are refreshed;
/// `rootfs.zip` is extracted only for a fresh install or explicit reset.
pub(crate) fn guest_update_action(
    rootfs_ready: bool,
    runtime_ready: bool,
    version_matches: bool,
) -> GuestUpdate {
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

fn write_ready_marker(path: &Path) -> Result<(), String> {
    fs::write(path, "ready\n")
        .map_err(|err| format!("could not write ready marker: {err}"))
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
            write_ready_marker(&paths.ready_marker)?;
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
        if let Err(err) = crate::audio_conf::ensure_alsa_config(&paths.rootfs) {
            log::warn!("could not configure guest ALSA audio: {err}");
        }
        if let Err(err) =
            crate::rootfs_util::ensure_root_storage_aliases(&paths.rootfs, Path::new("/sdcard"))
        {
            log::warn!("could not prepare root storage aliases: {err}");
        }
        seed_guest_home(paths);
        let _ = write_guest_network_config(paths);
        let _ = write_guest_ssh_config(&paths.rootfs);
        write_ready_marker(&paths.ready_marker)?;
        return Ok(());
    }
    if action == GuestUpdate::UpdateRuntime {
        // Preserve the complete user Debian rootfs (apt packages, dotfiles,
        // system changes) across app updates; only refresh the host runtime,
        // helper binary and Darky-managed config/hooks in place.
        log::info!("updating Debian guest runtime for {abi} without replacing rootfs");
        let result = (|| -> Result<(), String> {
            let _ = fs::remove_dir_all(&paths.runtime_staging);
            fs::create_dir_all(&paths.runtime_staging)
                .map_err(|err| format!("could not create runtime staging directory: {err}"))?;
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
        write_ready_marker(&paths.ready_marker)?;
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
    write_ready_marker(&paths.ready_marker)?;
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

fn guest_repair_cancelled() -> bool {
    guest_setup_cancelled() || exit_requested() || helper_shutdown_requested()
}

pub(crate) fn spawn_guest_package_repair() {
    let spawn = thread::Builder::new()
        .name("darky-guest-repair".into())
        .spawn(|| {
            with_guest_package_lock(|| {
                if guest_repair_cancelled() {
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
                if guest_repair_cancelled() {
                    return;
                }
                let need_apt =
                    match run_guest_package_command(&["/usr/bin/dpkg", "--configure", "-a"]) {
                        Ok(output) if output.status.success() => false,
                        Ok(output) => {
                            log::warn!("guest dpkg configure failed with status {}", output.status);
                            true
                        }
                        Err(err) => {
                            log::warn!("guest package repair failed: {err}");
                            true
                        }
                    };
                if need_apt && !guest_repair_cancelled() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_marker_write_failure_is_reported() {
        let dir = std::env::temp_dir().join(format!(
            "darky-ready-marker-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let missing_parent = dir.join("missing/.android-guest-ready");
        let err = write_ready_marker(&missing_parent).unwrap_err();
        assert!(err.contains("could not write ready marker"), "{err}");
        let directory_target = dir.join("ready-dir");
        fs::create_dir_all(&directory_target).unwrap();
        let err = write_ready_marker(&directory_target).unwrap_err();
        assert!(err.contains("could not write ready marker"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }
}
