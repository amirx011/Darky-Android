use super::*;

const DARKY_TERMINFO: [(&str, &[u8]); 3] = [
    ("darky", include_bytes!("../../../../../assets/terminfo/darky")),
    (
        "darky-256color",
        include_bytes!("../../../../../assets/terminfo/darky-256color"),
    ),
    (
        "darky-truecolor",
        include_bytes!("../../../../../assets/terminfo/darky-truecolor"),
    ),
];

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

pub(crate) fn write_guest_binary(path: &Path, content: &[u8], mode: u32) -> Result<(), String> {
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
    fs::create_dir_all(&dir).map_err(|err| format!("could not create {}: {err}", dir.display()))?;
    for (name, bytes) in DARKY_TERMINFO {
        write_guest_binary(&dir.join(name), bytes, 0o644)?;
    }
    Ok(())
}

pub(crate) fn archive_entry_name(prefix: &[u8], relative: &Path) -> Vec<u8> {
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

pub(crate) fn is_not_found(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::NotFound
}

pub(crate) fn add_backup_directory(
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
            Err(err) => return Err(format!("could not list {}: {err}", directory.display())),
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
            zip.start_file_with_options(options)
                .map_err(|err| format!("could not archive symlink {display_name}: {err}"))?;
            zip.write_all(&target)
                .map_err(|err| format!("could not write symlink {display_name}: {err}"))?;
        } else if metadata.is_dir() {
            name.push(b'/');
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .external_attributes((0o040000 | mode) << 16)
                .name(&name);
            zip.start_file_with_options(options)
                .map_err(|err| format!("could not archive directory {display_name}: {err}"))?;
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
                Err(err) => return Err(format!("could not open {}: {err}", path.display())),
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

pub(crate) fn add_backup_home(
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
    let file =
        File::create(&tmp).map_err(|err| format!("could not create backup archive: {err}"))?;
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

pub(crate) fn swap_restored_rootfs(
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

pub(crate) fn restore_guest_rootfs(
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
        apply_runtime_overrides(&paths.rootfs_staging, Some(&paths.host_runtime), version)?;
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

pub(crate) fn extract_archive_zip_reader<R, F>(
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
            fs::set_permissions(&path, fs::Permissions::from_mode((mode & 0o777) | 0o700))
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
pub(crate) fn extract_rootfs_backup_zip<F>(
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
    if !path.is_file()
        || path
            .symlink_metadata()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
    {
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

pub(crate) fn ensure_helper_symlinks(staging: &Path) -> Result<(), String> {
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
