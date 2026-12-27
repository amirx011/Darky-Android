//! Security regression tests for app/Android boundary logic.
//!
//! Kept as a `#[cfg(test)]` module so private helpers (URL allowlists, paste
//! normalization, rootfs/zip path checks, ZModem chunk filtering) can be
//! tested directly without exposing them as public API.

use crate::zmodem::{self, ChunkAction, ZmodemKind};
use crate::*;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "darky-app-sec-{tag}-{}-{}",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn url_allowlists_reject_dangerous_schemes() {
    let rejected = [
        "content://dev.darky.darky.documents/document/root%2F.ssh%2Fid_ed25519",
        "content://dev.darky.darky.fileprovider/shared/secret",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "intent:#Intent;component=dev.darky.darky/.DarkyActivity;end",
        "tel:12345",
        "sms:12345",
        "",
    ];
    for url in rejected {
        assert!(!url_allowed(url), "url_allowed accepted {url:?}");
        assert!(
            !terminal_url_allowed(url),
            "terminal_url_allowed accepted {url:?}"
        );
    }

    for url in ["http://example.com", "https://example.com/a?b=c", "mailto:a@b.com"] {
        assert!(url_allowed(url), "url_allowed rejected {url:?}");
        assert!(
            terminal_url_allowed(url),
            "terminal_url_allowed rejected {url:?}"
        );
    }
    // Control characters can smuggle terminal/escape sequences into an intent.
    for url in [
        "https://example.com/\x1b]",
        "https://example.com/\n",
        "http://example.com/\x00",
    ] {
        assert!(!url_allowed(url));
        assert!(!terminal_url_allowed(url));
    }
}

#[test]
fn guest_to_host_normalizes_parent_traversal_without_escaping_root() {
    let escaped = darky_core::pty::guest_to_host("/root/../../shared_prefs/darky.xml");
    assert!(escaped.is_absolute(), "got {:?}", escaped);
    assert!(
        escaped
            .components()
            .all(|component| !matches!(component, Component::ParentDir)),
        "traversal escaped lexically: {escaped:?}"
    );
    assert!(
        escaped.ends_with("shared_prefs/darky.xml"),
        "got {:?}",
        escaped
    );
    assert_eq!(
        escaped,
        darky_core::pty::guest_to_host("/shared_prefs/darky.xml")
    );
    // A legitimate guest absolute path maps to itself on host binds.
    assert_eq!(
        darky_core::pty::guest_to_host("/sdcard/DCIM/photo.jpg"),
        PathBuf::from("/sdcard/DCIM/photo.jpg")
    );
}

#[test]
fn share_path_allowlist_rejects_symlink_escape_into_shared_prefs() {
    let sandbox = temp_dir("share");
    let rootfs = sandbox.join("rootfs");
    let home = sandbox.join("home");
    let cache = sandbox.join("cache");
    let tmp = sandbox.join("tmp");
    let private = sandbox.join("shared_prefs");
    for dir in [&rootfs, &home, &cache, &tmp, &private] {
        fs::create_dir_all(dir).unwrap();
    }
    let secret = private.join("darky.xml");
    fs::write(&secret, b"<secret/>").unwrap();
    let allowed_file = tmp.join("shared.txt");
    fs::write(&allowed_file, b"hello").unwrap();

    let roots = vec![rootfs.clone(), home.clone(), cache.clone(), tmp.clone()];
    let ok = crate::rootfs_util::canonical_allowed_path(&allowed_file, roots.clone())
        .expect("file inside allowed root");
    assert_eq!(ok, fs::canonicalize(&allowed_file).unwrap());

    // A file living in private storage is rejected even when named like a
    // shareable target.
    assert!(crate::rootfs_util::canonical_allowed_path(&secret, roots.clone()).is_none());

    // Symlink inside an allowed root pointing into shared_prefs resolves
    // outside the roots and must be rejected.
    let escape = rootfs.join("escape.xml");
    std::os::unix::fs::symlink(&secret, &escape).unwrap();
    assert!(
        crate::rootfs_util::canonical_allowed_path(&escape, roots.clone()).is_none(),
        "symlink escape into shared_prefs must be rejected"
    );

    // Directories are not shareable files.
    assert!(crate::rootfs_util::canonical_allowed_path(&rootfs, roots).is_none());

    let _ = fs::remove_dir_all(&sandbox);
}

#[test]
fn paste_normalization_neutralizes_bracketed_breakout_and_flags_danger() {
    let hostile = "safe\x1b[201~\rrm -rf ~\x03\nnext\tline";
    let clean = normalize_paste(hostile);
    assert!(!clean.contains('\x1b'), "ESC must be stripped: {clean:?}");
    assert!(!clean.contains('\x03'), "ETX must be stripped: {clean:?}");
    assert!(clean.contains("[201~"), "visible remainder preserved");
    assert!(clean.contains('\r') && clean.contains('\t'));

    assert!(is_unsafe_paste("line one\nline two", false));
    assert!(is_unsafe_paste("echo done\rrm -rf /", false));
    assert!(is_unsafe_paste("sudo rm -rf /", false));
    assert!(!is_unsafe_paste("sudo rm -rf /", true));
    assert!(!is_unsafe_paste("cargo test --workspace", false));
}

#[test]
fn archive_paths_reject_traversal_and_symlinks_stay_bounded() {
    // Zip-slip entries are rejected before extraction.
    for bad in [
        b"../evil".as_slice(),
        b"a/../../evil".as_slice(),
        b"/etc/passwd".as_slice(),
        b"a\0b".as_slice(),
        b"".as_slice(),
        b".".as_slice(),
    ] {
        assert!(
            crate::rootfs_util::safe_relative_bytes(bad).is_none(),
            "accepted unsafe archive entry {:?}",
            String::from_utf8_lossy(bad)
        );
    }
    assert_eq!(
        crate::rootfs_util::safe_relative_bytes(b"./usr/bin/tool"),
        Some(PathBuf::from("usr/bin/tool"))
    );

    let rel = Path::new("usr/bin/tool");
    assert!(crate::rootfs_util::safe_zip_symlink_target(
        rel,
        Path::new("../lib/x")
    ));
    assert!(crate::rootfs_util::safe_zip_symlink_target(
        rel,
        Path::new("/etc/alternatives/awk")
    ));
    assert!(crate::rootfs_util::safe_zip_symlink_target(
        rel,
        Path::new("/usr/bin/.l2s.tool0001")
    ));
    for bad in [
        "",
        "../../../etc/passwd",
        "/../etc/passwd",
        "//etc/passwd",
        "../../../.l2s.escape",
        "/usr/../etc/passwd",
    ] {
        assert!(
            !crate::rootfs_util::safe_zip_symlink_target(rel, Path::new(bad)),
            "accepted unsafe symlink target {bad:?}"
        );
    }
}

#[test]
fn android_manifest_disables_backup_cleartext_and_service_export() {
    let manifest = include_str!("../../../packaging/android/AndroidManifest.xml");
    let app_start = manifest.find("<application").expect("application tag");
    let app_open_end = app_start
        + manifest[app_start..]
            .find('>')
            .expect("application tag end");
    let app_tag = &manifest[app_start..=app_open_end];
    assert!(app_tag.contains("android:allowBackup=\"false\""));
    assert!(!app_tag.contains("android:allowBackup=\"true\""));
    assert!(app_tag.contains("android:usesCleartextTraffic=\"false\""));
    assert!(!app_tag.contains("android:usesCleartextTraffic=\"true\""));

    let service = manifest
        .match_indices("<service")
        .map(|(start, _)| {
            let end = start + manifest[start..].find('>').expect("service tag end");
            &manifest[start..=end]
        })
        .find(|tag| tag.contains("dev.darky.darky.DarkyService"))
        .expect("DarkyService declared");
    assert!(
        service.contains("android:exported=\"false\""),
        "DarkyService must not be exported: {service}"
    );
    assert!(!service.contains("android:exported=\"true\""));
}

#[test]
fn zmodem_chunks_are_queued_for_confirmation_and_never_auto_spawned() {
    let mut tail = Vec::new();
    let download = b"shell prompt **\x18B00000000000000data";
    match zmodem::scan_chunk(&mut tail, download, None, false) {
        ChunkAction::Pending {
            kind,
            prefix,
            protocol,
        } => {
            assert_eq!(kind, ZmodemKind::Download);
            assert_eq!(prefix, b"shell prompt ");
            assert!(protocol.starts_with(zmodem::DOWNLOAD_MARKER));
            assert!(tail.is_empty());
        }
        _ => panic!("download marker must be queued for confirmation"),
    }

    // Upload initiation is likewise pending, with the marker split across reads
    // and held until the next chunk.
    let mut tail = Vec::new();
    match zmodem::scan_chunk(&mut tail, b"rz **\x18", None, false) {
        ChunkAction::Pass(bytes) => {
            assert_eq!(bytes, b"rz ");
            assert_eq!(tail, b"**\x18");
        }
        _ => panic!("split marker prefix must be held"),
    }
    let upload = format!("B01{}payload", "0".repeat(14));
    match zmodem::scan_chunk(&mut tail, upload.as_bytes(), None, false) {
        ChunkAction::Pending {
            kind,
            prefix,
            protocol,
        } => {
            assert_eq!(kind, ZmodemKind::Upload);
            assert!(prefix.is_empty());
            assert!(protocol.starts_with(zmodem::UPLOAD_MARKER));
        }
        _ => panic!("upload marker must be queued for confirmation"),
    }

    // While waiting for confirmation, repeated headers are stripped.
    let mut tail = Vec::new();
    let mut repeated = b"before ".to_vec();
    repeated.extend_from_slice(zmodem::DOWNLOAD_MARKER);
    repeated.extend_from_slice(&[b'0'; 14]);
    repeated.extend_from_slice(b"after");
    match zmodem::scan_chunk(&mut tail, &repeated, Some(ZmodemKind::Download), true) {
        ChunkAction::Pass(bytes) => {
            assert!(!bytes.windows(3).any(|w| w == b"**\x18"));
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains("before"));
            assert!(text.contains("after"));
        }
        _ => panic!("pending headers should pass through stripped"),
    }

    // Another tab/modal owns the bridge: bytes pass through unchanged.
    let mut tail = Vec::new();
    match zmodem::scan_chunk(&mut tail, b"raw **\x18B00", None, true) {
        ChunkAction::Pass(bytes) => assert_eq!(bytes, b"raw **\x18B00"),
        _ => panic!("blocked chunks must pass through"),
    }

    assert_eq!(
        zmodem::CANCEL_SEQUENCE,
        b"\x18\x18\x18\x18\x18\x08\x08\x08\x08\x08\r"
    );
}
