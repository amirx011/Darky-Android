//! Platform-independent helpers for Android guest rootfs management.
//!
//! These are kept outside the Android-only module so the volatile-path
//! filtering, disk-usage walk and size formatting can be unit tested on the
//! host offline.

#![cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]

use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const L2S_PREFIX: &[u8] = b".l2s.";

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

/// Sum regular file lengths under `rootfs` without following symlinks.
///
/// Installs and caches mutate the live rootfs while this runs, so entries that
/// disappear between listing and inspection are simply skipped.
pub(crate) fn rootfs_disk_usage(rootfs: &Path) -> Result<u64, String> {
    fn walk(dir: &Path, total: &mut u64) -> Result<(), String> {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(format!("could not read {}: {err}", dir.display())),
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => return Err(format!("could not read directory entry: {err}")),
            };
            let path = entry.path();
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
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

/// PROOT's link2symlink extension fakes hard links with symlinks whose targets
/// are absolute host paths inside the rootfs or the bind-mounted home. Store
/// them as guest paths in backups so the archive is portable and cannot point
/// outside the restored tree. Other symlinks (including non-UTF-8 targets) are
/// preserved as raw bytes.
pub(crate) fn rewrite_backup_symlink_target(
    target: &[u8],
    rootfs: &Path,
    home: &Path,
) -> Vec<u8> {
    if !target.starts_with(b"/") || !has_l2s_component(target) {
        return target.to_vec();
    }
    let rootfs_bytes = path_bytes(rootfs);
    if let Some(rest) = target.strip_prefix(rootfs_bytes) {
        if let Some(rest) = rest.strip_prefix(b"/") {
            let mut out = Vec::with_capacity(rest.len() + 1);
            out.push(b'/');
            out.extend_from_slice(rest);
            return out;
        }
    }
    let home_bytes = path_bytes(home);
    if let Some(rest) = target.strip_prefix(home_bytes) {
        if let Some(rest) = rest.strip_prefix(b"/") {
            let mut out = Vec::with_capacity(rest.len() + 6);
            out.extend_from_slice(b"/root/");
            out.extend_from_slice(rest);
            return out;
        }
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
    // them a second time.
    if target
        .strip_prefix(rootfs_bytes)
        .is_some_and(|rest| rest.starts_with(b"/"))
        || target
            .strip_prefix(home_bytes)
            .is_some_and(|rest| rest.starts_with(b"/"))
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
        assert_eq!(
            rewrite_backup_symlink_target(normal, rootfs, home),
            normal
        );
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
        std::os::unix::fs::symlink(
            root.join("does-not-exist"),
            root.join("var/cache/dangling"),
        )
        .unwrap();
        assert_eq!(rootfs_disk_usage(&root).unwrap(), 12);
        fs::remove_dir_all(root.join("var/cache")).unwrap();
        assert_eq!(rootfs_disk_usage(&root).unwrap(), 0);
        let _ = fs::remove_dir_all(&root);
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
