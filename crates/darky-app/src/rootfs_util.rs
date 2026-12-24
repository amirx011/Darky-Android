//! Platform-independent helpers for Android guest rootfs management.
//!
//! These are kept outside the Android-only module so the volatile-path
//! filtering, disk-usage walk and size formatting can be unit tested on the
//! host offline.

#![cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]

use std::fs;
use std::path::Path;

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
pub(crate) fn rootfs_disk_usage(rootfs: &Path) -> Result<u64, String> {
    fn walk(dir: &Path, total: &mut u64) -> Result<(), String> {
        let entries = fs::read_dir(dir)
            .map_err(|err| format!("could not read {}: {err}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|err| format!("could not read directory entry: {err}"))?;
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path)
                .map_err(|err| format!("could not inspect {}: {err}", path.display()))?;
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
    fn storage_size_formatting_uses_compact_binary_units() {
        assert_eq!(format_storage_size(0), "0 B");
        assert_eq!(format_storage_size(1023), "1023 B");
        assert_eq!(format_storage_size(1024), "1.0 KiB");
        assert_eq!(format_storage_size(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(format_storage_size(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }
}
