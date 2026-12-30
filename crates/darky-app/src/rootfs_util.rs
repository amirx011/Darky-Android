//! Platform-independent helpers for Android guest rootfs management.
//!
//! These are kept outside the Android-only module so the volatile-path
//! filtering, disk-usage walk and size formatting can be unit tested on the
//! host offline.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

const L2S_PREFIX: &[u8] = b".l2s.";

/// Resolve a file path and ensure its canonical location stays under one of
/// `roots`. Symlinks are resolved first, so a link inside an allowed root that
/// points into private app storage is rejected.
pub(crate) fn canonical_allowed_path<I>(path: &Path, roots: I) -> Option<PathBuf>
where
    I: IntoIterator<Item = PathBuf>,
{
    let resolved = fs::canonicalize(path).ok()?;
    if !resolved.is_file() {
        return None;
    }
    let allowed = roots
        .into_iter()
        .filter_map(|root| fs::canonicalize(root).ok())
        .any(|root| resolved.starts_with(&root));
    allowed.then_some(resolved)
}

/// Roots the Android `darky share` helper may read files from.
pub(crate) fn canonical_allowed_share_path(path: &Path) -> Option<PathBuf> {
    let roots = [
        darky_core::pty::android_guest_host_rootfs(),
        darky_core::pty::android_guest_host_home(),
        darky_core::pty::android_guest_host_cache(),
        darky_core::pty::android_guest_host_tmp(),
        Some(PathBuf::from("/sdcard")),
        Some(PathBuf::from("/storage")),
    ];
    canonical_allowed_path(path, roots.into_iter().flatten())
}

/// Validate an archive member name for extraction. Absolute paths, NUL bytes
/// and any `..` component are rejected before touching the destination.
pub(crate) fn safe_relative_bytes(name: &[u8]) -> Option<PathBuf> {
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

/// Whether an archive symlink target stays within the guest root relative to
/// its containing entry. Absolute guest targets are allowed as long as they
/// contain no `..` traversal above the root.
pub(crate) fn safe_zip_symlink_target(relative: &Path, target: &Path) -> bool {
    if target.as_os_str().is_empty() {
        return false;
    }
    if target.is_absolute() {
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

/// Paths under the guest root that are bind mounts or volatile scratch space
/// and must never be stored in a rootfs backup archive.
pub(crate) fn is_volatile_rootfs_path(relative: &Path) -> bool {
    let mut components = relative.components();
    let first = match components.next() {
        Some(std::path::Component::Normal(part)) => part.to_string_lossy(),
        _ => return false,
    };
    if matches!(first.as_ref(), "proc" | "sys" | "dev" | "run" | "tmp") {
        return true;
    }
    if first == "var" {
        return matches!(
            components.next(),
            Some(std::path::Component::Normal(part)) if part == "tmp"
        );
    }
    false
}

/// Live rootfs changes (vanished files) and empty Android mount-point
/// skeletons (mode 000 `/data` bind dirs) must not abort the usage walk.
fn skippable_fs_error(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
    )
}

/// Standard Android shared-storage directories exposed at the guest root as
/// `/Download -> /sdcard/Download`, `/DCIM -> /sdcard/DCIM`, and so on.
pub(crate) const ANDROID_ROOT_STORAGE_ALIASES: &[&str] = &[
    "Alarms",
    "Android",
    "Audiobooks",
    "DCIM",
    "Documents",
    "Download",
    "Movies",
    "Music",
    "Notifications",
    "Pictures",
    "Podcasts",
    "Recordings",
    "Ringtones",
    "Screenshots",
];

/// Create root-level shared-storage aliases in the guest rootfs without ever
/// replacing an existing guest entry. Only aliases whose real Android directory
/// exists are created so we never install dangling links for absent folders.
pub(crate) fn ensure_root_storage_aliases(
    rootfs: &Path,
    storage_root: &Path,
) -> Result<(), String> {
    if !rootfs.is_dir() {
        return Ok(());
    }
    let mut first_error = None;
    for name in ANDROID_ROOT_STORAGE_ALIASES {
        if !storage_root.join(name).is_dir() {
            continue;
        }
        let link = rootfs.join(name);
        match fs::symlink_metadata(&link) {
            Ok(_) => continue,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => {
                if first_error.is_none() {
                    first_error = Some(format!(
                        "could not inspect guest storage alias {}: {err}",
                        link.display()
                    ));
                }
                continue;
            }
        }
        let target = format!("/sdcard/{name}");
        if let Err(err) = std::os::unix::fs::symlink(&target, &link) {
            if first_error.is_none() {
                first_error = Some(format!(
                    "could not create guest storage alias {}: {err}",
                    link.display()
                ));
            }
        }
    }
    match first_error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// Sum regular file lengths under `rootfs` without following symlinks.
///
/// Installs and caches mutate the live rootfs while this runs, so entries that
/// disappear between listing and inspection are simply skipped.
pub(crate) fn rootfs_disk_usage(rootfs: &Path) -> Result<u64, String> {
    fn walk(dir: &Path, total: &mut u64) -> Result<(), String> {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if skippable_fs_error(&err) => return Ok(()),
            Err(err) => return Err(format!("could not read {}: {err}", dir.display())),
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(err) if skippable_fs_error(&err) => continue,
                Err(err) => return Err(format!("could not read directory entry: {err}")),
            };
            let path = entry.path();
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(err) if skippable_fs_error(&err) => continue,
                Err(err) => return Err(format!("could not inspect {}: {err}", path.display())),
            };
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                walk(&path, total)?;
            } else if metadata.is_file() {
                *total = total.saturating_add(metadata.len());
            }
        }
        Ok(())
    }
    let mut total = 0u64;
    if rootfs.is_dir() {
        walk(rootfs, &mut total)?;
    }
    Ok(total)
}

fn has_l2s_component(target: &[u8]) -> bool {
    target
        .split(|byte| *byte == b'/')
        .any(|component| component.starts_with(L2S_PREFIX))
}

fn path_bytes(path: &Path) -> &[u8] {
    path.as_os_str().as_bytes()
}

/// Android exposes the same app data directory as both `/data/user/<uid>/<pkg>`
/// and `/data/data/<pkg>`. PROOT paths and Java/NDK paths can use either alias,
/// so canonicalize the prefix while preserving the remaining raw bytes (which
/// may include non-UTF-8 filenames).
fn canonical_android_data_bytes(path: &[u8]) -> Vec<u8> {
    const USER_PREFIX: &[u8] = b"/data/user/";
    let Some(after_user) = path.strip_prefix(USER_PREFIX) else {
        return path.to_vec();
    };
    let Some(slash) = after_user.iter().position(|byte| *byte == b'/') else {
        return path.to_vec();
    };
    let uid = &after_user[..slash];
    if uid.is_empty() || !uid.iter().all(u8::is_ascii_digit) {
        return path.to_vec();
    }
    let rest = &after_user[slash..];
    // Require a package/component after the user id so bare `/data/user/0`
    // keeps its original form.
    if rest.len() <= 1 {
        return path.to_vec();
    }
    let mut out = Vec::with_capacity(b"/data/data".len() + rest.len());
    out.extend_from_slice(b"/data/data");
    out.extend_from_slice(rest);
    out
}

/// Strip a root prefix from `target` matching either the same host path or
/// Android's `/data/user/<uid>` ↔ `/data/data` alias. Returns the suffix after
/// the separating slash.
fn strip_aliased_prefix<'a>(target: &'a [u8], root: &[u8]) -> Option<&'a [u8]> {
    if let Some(rest) = target.strip_prefix(root) {
        if let Some(rest) = rest.strip_prefix(b"/") {
            return Some(rest);
        }
    }
    let canonical_target = canonical_android_data_bytes(target);
    let canonical_root = canonical_android_data_bytes(root);
    let rest = canonical_target.strip_prefix(canonical_root.as_slice())?;
    let rest = rest.strip_prefix(b"/")?;
    // Canonicalization only rewrites the prefix, so the suffix has the same
    // length and bytes at the end of the original target.
    target.get(target.len() - rest.len()..)
}

/// PROOT's link2symlink extension fakes hard links with symlinks whose targets
/// are absolute host paths inside the rootfs or the bind-mounted home. Store
/// them as guest paths in backups so the archive is portable and cannot point
/// outside the restored tree. Other symlinks (including non-UTF-8 targets) are
/// preserved as raw bytes.
pub(crate) fn rewrite_backup_symlink_target(target: &[u8], rootfs: &Path, home: &Path) -> Vec<u8> {
    if !target.starts_with(b"/") || !has_l2s_component(target) {
        return target.to_vec();
    }
    let rootfs_bytes = path_bytes(rootfs);
    if let Some(rest) = strip_aliased_prefix(target, rootfs_bytes) {
        let mut out = Vec::with_capacity(rest.len() + 1);
        out.push(b'/');
        out.extend_from_slice(rest);
        return out;
    }
    let home_bytes = path_bytes(home);
    if let Some(rest) = strip_aliased_prefix(target, home_bytes) {
        let mut out = Vec::with_capacity(rest.len() + 6);
        out.extend_from_slice(b"/root/");
        out.extend_from_slice(rest);
        return out;
    }
    target.to_vec()
}

/// Turn a guest-path `.l2s.` symlink target from a backup back into the
/// absolute host path PROOT expects for the current install location.
pub(crate) fn rewrite_restored_symlink_target(
    target: &[u8],
    rootfs: &Path,
    home: &Path,
) -> Vec<u8> {
    if !target.starts_with(b"/") || !has_l2s_component(target) {
        return target.to_vec();
    }
    let rootfs_bytes = path_bytes(rootfs);
    let home_bytes = path_bytes(home);
    // Older backups stored absolute host paths. Keep them unchanged when they
    // already point at this installation's rootfs/home instead of prefixing
    // them a second time. Match Android's `/data/data` and `/data/user/<uid>`
    // aliases in both directions.
    if strip_aliased_prefix(target, rootfs_bytes).is_some()
        || strip_aliased_prefix(target, home_bytes).is_some()
    {
        return target.to_vec();
    }
    if let Some(rest) = target.strip_prefix(b"/root/") {
        let mut out = Vec::with_capacity(home_bytes.len() + rest.len() + 1);
        out.extend_from_slice(home_bytes);
        out.push(b'/');
        out.extend_from_slice(rest);
        return out;
    }
    let mut out = Vec::with_capacity(rootfs_bytes.len() + target.len());
    out.extend_from_slice(rootfs_bytes);
    out.extend_from_slice(target);
    out
}

pub(crate) fn format_storage_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{} {}", bytes, UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "darky-rootfs-util-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn volatile_paths_cover_bind_mounts_and_scratch_space() {
        for path in [
            "proc",
            "proc/cpuinfo",
            "sys",
            "sys/kernel",
            "dev/null",
            "run/darky",
            "tmp",
            "tmp/picked/file",
            "var/tmp",
            "var/tmp/cache",
        ] {
            assert!(
                is_volatile_rootfs_path(Path::new(path)),
                "{path} should be excluded"
            );
        }
        for path in [
            "etc/debian_version",
            "var/log/dpkg.log",
            "var/tmp-old",
            "root",
            "home/user/tmp",
            "usr/share/terminfo/d/darky",
        ] {
            assert!(
                !is_volatile_rootfs_path(Path::new(path)),
                "{path} should be archived"
            );
        }
    }

    #[test]
    fn root_storage_aliases_are_created_without_clobbering_guest_entries() {
        let rootfs = temp_root("aliases-rootfs");
        let storage = temp_root("aliases-storage");
        fs::create_dir_all(storage.join("Download")).unwrap();
        fs::create_dir_all(storage.join("DCIM")).unwrap();
        fs::create_dir_all(storage.join("Pictures")).unwrap();
        // Missing real directories are not aliased.
        assert!(!storage.join("Music").exists());

        // Existing guest directory, file, and custom symlink must survive untouched.
        fs::create_dir_all(rootfs.join("Music")).unwrap();
        fs::write(rootfs.join("Music/keep.txt"), b"user").unwrap();
        fs::write(rootfs.join("Download"), b"custom path").unwrap();
        std::os::unix::fs::symlink("/custom/pictures", rootfs.join("Pictures")).unwrap();

        ensure_root_storage_aliases(&rootfs, &storage).unwrap();
        assert_eq!(
            fs::read_link(rootfs.join("DCIM")).unwrap(),
            PathBuf::from("/sdcard/DCIM")
        );
        assert!(!rootfs.join("Movies").exists());
        assert!(rootfs.join("Alarms").symlink_metadata().is_err());
        assert!(rootfs.join("Music").is_dir());
        assert_eq!(fs::read(rootfs.join("Music/keep.txt")).unwrap(), b"user");
        assert_eq!(fs::read(rootfs.join("Download")).unwrap(), b"custom path");
        assert_eq!(
            fs::read_link(rootfs.join("Pictures")).unwrap(),
            PathBuf::from("/custom/pictures")
        );

        // Idempotent: a second run keeps the existing links.
        ensure_root_storage_aliases(&rootfs, &storage).unwrap();
        assert_eq!(
            fs::read_link(rootfs.join("DCIM")).unwrap(),
            PathBuf::from("/sdcard/DCIM")
        );
        // A missing rootfs is a harmless no-op.
        assert!(ensure_root_storage_aliases(&rootfs.join("missing"), &storage).is_ok());
        let _ = fs::remove_dir_all(&rootfs);
        let _ = fs::remove_dir_all(&storage);
    }

    #[test]
    fn disk_usage_counts_regular_files_without_following_symlinks() {
        let root = temp_root("usage");
        fs::create_dir_all(root.join("etc")).unwrap();
        fs::create_dir_all(root.join("usr/bin")).unwrap();
        fs::write(root.join("etc/a"), vec![1u8; 10]).unwrap();
        fs::write(root.join("usr/bin/tool"), vec![1u8; 25]).unwrap();
        let outside = root.with_extension("outside");
        fs::write(&outside, vec![1u8; 1024]).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("etc/link-file")).unwrap();
        std::os::unix::fs::symlink("/usr", root.join("usr-link")).unwrap();
        assert_eq!(rootfs_disk_usage(&root).unwrap(), 35);
        assert_eq!(rootfs_disk_usage(&root.join("missing")).unwrap(), 0);
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_file(&outside);
    }

    #[test]
    fn l2s_symlink_targets_round_trip_through_guest_paths() {
        let rootfs = Path::new("/data/user/0/dev.darky.darky/files/rootfs");
        let home = Path::new("/data/user/0/dev.darky.darky/files/home");
        let rootfs_link = format!("{}/usr/bin/.l2s.tool0001", rootfs.display());
        let stored = rewrite_backup_symlink_target(rootfs_link.as_bytes(), rootfs, home);
        assert_eq!(stored, b"/usr/bin/.l2s.tool0001");
        assert_eq!(
            rewrite_restored_symlink_target(&stored, rootfs, home),
            rootfs_link.as_bytes()
        );

        let home_link = format!("{}/.l2s.cache0001", home.display());
        let stored_home = rewrite_backup_symlink_target(home_link.as_bytes(), rootfs, home);
        assert_eq!(stored_home, b"/root/.l2s.cache0001");
        assert_eq!(
            rewrite_restored_symlink_target(&stored_home, rootfs, home),
            home_link.as_bytes()
        );

        let normal = b"/etc/alternatives/awk";
        assert_eq!(rewrite_backup_symlink_target(normal, rootfs, home), normal);
        assert_eq!(
            rewrite_restored_symlink_target(normal, rootfs, home),
            normal
        );
        let raw = b"../non-utf8-\xff-target";
        assert_eq!(rewrite_backup_symlink_target(raw, rootfs, home), raw);
        assert_eq!(rewrite_restored_symlink_target(raw, rootfs, home), raw);
        assert_eq!(
            rewrite_restored_symlink_target(rootfs_link.as_bytes(), rootfs, home),
            rootfs_link.as_bytes()
        );
        assert_eq!(
            rewrite_restored_symlink_target(home_link.as_bytes(), rootfs, home),
            home_link.as_bytes()
        );
    }

    #[test]
    fn disk_usage_ignores_missing_live_entries() {
        let root = temp_root("usage-live");
        fs::create_dir_all(root.join("var/cache")).unwrap();
        fs::write(root.join("var/cache/a"), vec![0u8; 7]).unwrap();
        fs::write(root.join("var/cache/b"), vec![0u8; 5]).unwrap();
        // A dangling symlink and a vanished subtree are both skipped.
        std::os::unix::fs::symlink(root.join("does-not-exist"), root.join("var/cache/dangling"))
            .unwrap();
        assert_eq!(rootfs_disk_usage(&root).unwrap(), 12);
        fs::remove_dir_all(root.join("var/cache")).unwrap();
        assert_eq!(rootfs_disk_usage(&root).unwrap(), 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn l2s_symlink_targets_normalize_android_data_aliases() {
        let user_rootfs = Path::new("/data/user/0/dev.darky.darky/files/rootfs");
        let user_home = Path::new("/data/user/0/dev.darky.darky/files/home");
        let data_link = b"/data/data/dev.darky.darky/files/rootfs/usr/bin/.l2s.tool0001";
        assert_eq!(
            rewrite_backup_symlink_target(data_link, user_rootfs, user_home),
            b"/usr/bin/.l2s.tool0001"
        );
        let data_home_link = b"/data/data/dev.darky.darky/files/home/.l2s.cache0001";
        assert_eq!(
            rewrite_backup_symlink_target(data_home_link, user_rootfs, user_home),
            b"/root/.l2s.cache0001"
        );
        // Restored links use the configured install root; legacy absolute
        // host links under either alias are left untouched.
        assert_eq!(
            rewrite_restored_symlink_target(b"/usr/bin/.l2s.tool0001", user_rootfs, user_home),
            b"/data/user/0/dev.darky.darky/files/rootfs/usr/bin/.l2s.tool0001"
        );
        assert_eq!(
            rewrite_restored_symlink_target(data_link, user_rootfs, user_home),
            data_link
        );
        let data_rootfs = Path::new("/data/data/dev.darky.darky/files/rootfs");
        let user_link = b"/data/user/0/dev.darky.darky/files/rootfs/usr/bin/.l2s.tool0001";
        assert_eq!(
            rewrite_backup_symlink_target(
                user_link,
                data_rootfs,
                Path::new("/data/data/dev.darky.darky/files/home")
            ),
            b"/usr/bin/.l2s.tool0001"
        );
        assert_eq!(
            rewrite_restored_symlink_target(
                user_link,
                data_rootfs,
                Path::new("/data/data/dev.darky.darky/files/home")
            ),
            user_link
        );
        // Non-UTF-8 tails survive both directions byte-for-byte.
        let mut raw_link = b"/data/data/dev.darky.darky/files/home/".to_vec();
        raw_link.extend_from_slice(b".l2s.n\xff0001");
        let stored = rewrite_backup_symlink_target(&raw_link, user_rootfs, user_home);
        assert_eq!(stored, b"/root/.l2s.n\xff0001");
        let restored = rewrite_restored_symlink_target(&stored, user_rootfs, user_home);
        let mut expected = b"/data/user/0/dev.darky.darky/files/home/".to_vec();
        expected.extend_from_slice(b".l2s.n\xff0001");
        assert_eq!(restored, expected);
    }

    #[test]
    fn disk_usage_skips_unreadable_directories() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("usage-perm");
        let locked = root.join("data");
        fs::create_dir_all(&locked).unwrap();
        fs::write(locked.join("secret"), vec![1u8; 64]).unwrap();
        fs::write(root.join("visible"), vec![1u8; 9]).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let readable_as_privileged = fs::read_dir(&locked).is_ok();
        let result = rootfs_disk_usage(&root);
        let _ = fs::set_permissions(&locked, fs::Permissions::from_mode(0o700));
        let _ = fs::remove_dir_all(&root);
        assert_eq!(result.unwrap(), if readable_as_privileged { 73 } else { 9 });
        assert!(skippable_fs_error(&io::Error::from(
            io::ErrorKind::PermissionDenied
        )));
    }

    #[test]
    fn storage_size_formatting_uses_compact_binary_units() {
        assert_eq!(format_storage_size(0), "0 B");
        assert_eq!(format_storage_size(1023), "1023 B");
        assert_eq!(format_storage_size(1024), "1.0 KiB");
        assert_eq!(format_storage_size(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(format_storage_size(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }
}
