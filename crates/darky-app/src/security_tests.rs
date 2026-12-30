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

    for url in [
        "http://example.com",
        "https://example.com/a?b=c",
        "mailto:a@b.com",
    ] {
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
    assert!(
        app_tag.contains("android:dataExtractionRules=\"@xml/data_extraction_rules\""),
        "application must reference dataExtractionRules: {app_tag}"
    );
    assert!(
        app_tag.contains("android:fullBackupContent=\"@xml/backup_rules\""),
        "application must reference fullBackupContent backup rules: {app_tag}"
    );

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

    // Exported components are intentional and keep their permission/token
    // guards documented in SECURITY.md and the threat model.
    let provider = manifest
        .match_indices("<provider")
        .map(|(start, _)| {
            let end = start + manifest[start..].find('>').expect("provider tag end");
            &manifest[start..=end]
        })
        .find(|tag| tag.contains("DarkyDocumentsProvider"))
        .expect("DarkyDocumentsProvider declared");
    assert!(provider.contains("android:permission=\"android.permission.MANAGE_DOCUMENTS\""));
}

#[test]
fn backup_and_data_extraction_rules_exclude_all_domains() {
    let backup = include_str!("../../../packaging/android/res/xml/backup_rules.xml");
    let extraction = include_str!("../../../packaging/android/res/xml/data_extraction_rules.xml");
    let domains = [
        "root",
        "file",
        "database",
        "sharedpref",
        "external",
        "device_root",
        "device_file",
        "device_database",
        "device_sharedpref",
    ];
    for domain in domains {
        let exclude = format!("<exclude domain=\"{domain}\" path=\".\" />");
        assert!(
            backup.contains(&exclude),
            "backup_rules.xml must exclude domain {domain}"
        );
        let extraction_excludes = extraction.matches(&exclude).count();
        assert_eq!(
            extraction_excludes, 2,
            "data_extraction_rules.xml must exclude domain {domain} from both cloud-backup and device-transfer"
        );
    }
    assert!(extraction.contains("<cloud-backup>"));
    assert!(extraction.contains("<device-transfer>"));
    assert!(!backup.contains("<include"));
    assert!(!extraction.contains("<include"));
}

#[test]
fn helper_policy_denies_clipboard_reads_unless_on_and_foreground() {
    for policy in ["off", "ask", "on", "", "invalid"] {
        for foreground in [false, true] {
            let allowed = crate::helper_proto::helper_clipboard_read_allowed(policy, foreground);
            assert_eq!(
                allowed,
                policy == "on" && foreground,
                "policy={policy:?} foreground={foreground}"
            );
        }
    }

    for command in [
        "open-url",
        "setup-storage",
        "share",
        "pick-file",
        "storage-get",
        "dialog",
        "rc-intent-enable",
        "rc-intent-disable",
        "display",
        "xwayland",
    ] {
        assert!(
            crate::helper_proto::helper_requires_foreground(command),
            "{command} must require foreground"
        );
    }
    for command in [
        "clipboard-get",
        "clipboard-set",
        "toast",
        "notification",
        "vibrate",
        "version",
        "help",
        "battery-status",
        "network-info",
    ] {
        assert!(
            !crate::helper_proto::helper_requires_foreground(command),
            "{command} should not require foreground"
        );
    }
}

#[test]
fn helper_rate_limit_enforces_cooldown_windows() {
    assert_eq!(crate::helper_proto::rate_limit_next(None, 100, 500), Some(100));
    assert_eq!(
        crate::helper_proto::rate_limit_next(Some(100), 599, 500),
        None
    );
    assert_eq!(
        crate::helper_proto::rate_limit_next(Some(100), 600, 500),
        Some(600)
    );
    // A non-monotonic clock must not allow immediate replays.
    assert_eq!(
        crate::helper_proto::rate_limit_next(Some(1000), 500, 500),
        None
    );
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

#[test]
fn zmodem_cancel_suppresses_queued_headers_for_the_grace_window() {
    let mut app = App::new_for_test();
    let mut tab = test_tab(1, 1);
    tab.pty = Some(7);
    app.tabs.push(tab);

    let mut upload = crate::zmodem::UPLOAD_MARKER.to_vec();
    upload.extend_from_slice(&[b'0'; 14]);
    let out = app.filter_zmodem_data(0, upload.clone());
    assert!(out.is_empty());
    assert!(
        app.pending_zmodem.is_some(),
        "first header opens confirmation"
    );

    app.cancel_zmodem();
    assert!(app.pending_zmodem.is_none());
    assert!(app.tabs[0].zmodem_suppress_until.is_some());

    // A queued repeat of the header must be stripped and never re-prompt.
    let mut queued = b"late ".to_vec();
    queued.extend_from_slice(&upload);
    queued.extend_from_slice(b" tail");
    let out = app.filter_zmodem_data(0, queued);
    let text = String::from_utf8_lossy(&out);
    assert!(!text.contains("**\x18"), "header leaked: {text:?}");
    assert!(text.contains("late "));
    assert!(text.contains(" tail"));
    assert!(app.pending_zmodem.is_none());

    // Once the grace window expires a new transfer prompts normally again.
    app.tabs[0].zmodem_suppress_until =
        Some(std::time::Instant::now() - std::time::Duration::from_millis(1));
    app.filter_zmodem_data(0, upload);
    assert!(app.pending_zmodem.is_some());
}

#[test]
fn zmodem_failed_bridge_sends_cancel_and_suppresses_headers() {
    use crate::zmodem::{ZmodemBridge, CANCEL_SEQUENCE};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let sandbox = temp_dir("zmodem-cancel");
    let capture = sandbox.join("cancel.bin");
    let script = format!(
        "stty raw -echo && printf 'DARKY_PTY_READY\\n' && dd bs=1 count={} of={} 2>/dev/null",
        CANCEL_SEQUENCE.len(),
        capture.display()
    );
    let mut app = App::new_for_test();
    let (tx, rx) = mpsc::channel();
    let pty_id = app
        .pty
        .spawn(
            Some("/bin/sh".to_string()),
            None,
            Some(vec!["/bin/sh".to_string(), "-c".to_string(), script]),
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
        .expect("spawn capture shell");
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut ready = false;
    while Instant::now() < deadline && !ready {
        if let Ok(PtyEvent::Data { data }) = rx.recv_timeout(Duration::from_millis(100)) {
            ready = String::from_utf8_lossy(&data).contains("DARKY_PTY_READY");
        }
    }
    assert!(ready, "capture shell did not become ready");

    let mut tab = test_tab(1, 1);
    tab.pty = Some(pty_id);
    app.tabs.push(tab);
    app.zmodem = Some(ZmodemBridge::test_stub(1, pty_id, 127));

    app.finish_zmodem_bridge();
    assert!(app.zmodem.is_none());
    assert!(
        app.ui.toast.as_ref().is_some_and(|(_, error)| *error),
        "failed bridge must report an error toast"
    );
    assert!(
        app.tabs[0].zmodem_suppress_until.is_some(),
        "failed bridge must start the header suppression window"
    );

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut captured = Vec::new();
    while Instant::now() < deadline {
        captured = fs::read(&capture).unwrap_or_default();
        if captured.len() >= CANCEL_SEQUENCE.len() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        captured, CANCEL_SEQUENCE,
        "failed bridge did not send CANCEL"
    );
    let _ = app.pty.close(pty_id);
    let _ = fs::remove_dir_all(&sandbox);
}

#[test]
fn url_allowlists_accept_oauth_handoff_urls_and_keep_local_schemes_rejected() {
    let oauth = "https://accounts.example.com/oauth/authorize?client_id=cli-agent&redirect_uri=http%3A%2F%2F127.0.0.1%3A53682%2Fcallback&response_type=code&scope=openid%20profile%20email%20offline_access&state=0123456789abcdef0123456789abcdef&code_challenge=abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_&code_challenge_method=S256&prompt=select_account";
    for url in [
        oauth,
        "http://127.0.0.1:53682/callback?code=abc123&state=xyz",
        "http://localhost:1455/auth/callback?code=abc123",
        "http://[::1]:53682/callback?code=abc123",
    ] {
        assert!(url_allowed(url), "url_allowed rejected OAuth URL {url:?}");
        assert!(
            terminal_url_allowed(url),
            "terminal_url_allowed rejected OAuth URL {url:?}"
        );
    }
    for url in [
        "file:///etc/passwd",
        "javascript:alert(document.cookie)",
        "intent:#Intent;action=android.intent.action.VIEW;end",
        "content://dev.darky.darky.documents/document/root%2F.ssh%2Fid_ed25519",
    ] {
        assert!(!url_allowed(url), "url_allowed accepted dangerous URL {url:?}");
        assert!(
            !terminal_url_allowed(url),
            "terminal_url_allowed accepted dangerous URL {url:?}"
        );
    }
}

#[test]
fn ssh_host_argv_keeps_option_termination_and_rejects_unsafe_specs() {
    use darky_core::snippets::SshHost;

    let host = SshHost {
        name: "agent".into(),
        hostname: Some("agent.example.com".into()),
        user: Some("ops".into()),
        port: Some(2222),
        identity_file: Some("~/.ssh/agent".into()),
        use_mosh: true,
        local_forwards: vec![
            "8080:127.0.0.1:80".into(),
            "-oProxyCommand=evil".into(),
        ],
        dynamic_port: Some(1080),
        remote_command: Some("tmux new-session -A -s darky".into()),
        ..SshHost::default()
    };
    assert!(host.validate().is_err(), "unsafe forward must fail validation");
    let argv = host.argv();
    assert_eq!(argv[0], "mosh");
    assert!(argv[1].starts_with("--ssh=ssh -p 2222 -i ~/.ssh/agent -L 8080:127.0.0.1:80 -D 1080"));
    assert_eq!(&argv[2..5], &["--", "ops@agent.example.com", "--"]);
    assert_eq!(argv[5], "tmux new-session -A -s darky");
    assert!(!argv.iter().any(|arg| arg.contains("ProxyCommand")));

    let safe_host = SshHost {
        name: "prod".into(),
        hostname: Some("prod.example.com".into()),
        user: Some("deploy".into()),
        port: Some(2222),
        identity_file: Some("~/.ssh/prod".into()),
        local_forwards: vec!["8443:localhost:443".into()],
        dynamic_port: Some(1080),
        remote_command: Some("tmux new-session -A -s darky".into()),
        ..SshHost::default()
    };
    safe_host.validate().expect("safe host");
    assert_eq!(
        safe_host.argv(),
        vec![
            "ssh",
            "-p",
            "2222",
            "-i",
            "~/.ssh/prod",
            "-L",
            "8443:localhost:443",
            "-D",
            "1080",
            "-t",
            "--",
            "deploy@prod.example.com",
            "tmux new-session -A -s darky",
        ]
    );

    for bad in [
        "fd00::1:8080:host:80",
        "-D 1080",
        "8080:host:0",
        "8080:host:99999",
        "bad:host:80",
        "8080:host:80\u{0}",
        "8080:host:80\n",
    ] {
        let dirty = SshHost {
            name: "prod".into(),
            local_forwards: vec![bad.into()],
            ..SshHost::default()
        };
        assert!(dirty.validate().is_err(), "accepted forward {bad:?}");
        assert!(!dirty.argv().contains(&bad.to_string()));
    }
    for bad in [
        SshHost {
            name: "prod".into(),
            dynamic_port: Some(0),
            ..SshHost::default()
        },
        SshHost {
            name: "prod".into(),
            remote_command: Some("tmux\nrm -rf /".into()),
            ..SshHost::default()
        },
        SshHost {
            name: "prod".into(),
            hostname: Some("-oProxyCommand=evil".into()),
            ..SshHost::default()
        },
    ] {
        assert!(bad.validate().is_err());
    }
}

#[test]
fn rdp_cli_and_tunnel_reject_unsafe_targets() {
    use darky_core::snippets::{RdpHost, SshHost};

    let jump = SshHost {
        name: "jump".into(),
        hostname: Some("jump.example.com".into()),
        user: Some("ops".into()),
        port: Some(2222),
        ..SshHost::default()
    };
    let host = RdpHost {
        name: "desk".into(),
        hostname: Some("10.0.0.20".into()),
        ssh_host: Some("jump".into()),
        ssh_remote_host: Some("rdp.internal".into()),
        ..RdpHost::default()
    };
    host.validate().expect("valid RDP host");
    assert_eq!(
        host.connect_endpoint(),
        ("127.0.0.1".to_string(), 3389)
    );
    let (port, argv) =
        crate::app::rdp::plan_rdp_tunnel(&host, std::slice::from_ref(&jump), Some(41000))
            .expect("tunnel plan")
            .expect("some tunnel");
    assert_eq!(port, 41000);
    assert!(argv
        .iter()
        .any(|arg| arg == "127.0.0.1:41000:rdp.internal:3389"));
    assert!(argv.iter().any(|arg| arg == "--"));
    assert!(crate::app::rdp::plan_rdp_tunnel(
        &RdpHost {
            ssh_remote_host: Some("-oProxyCommand=evil".into()),
            ..host.clone()
        },
        std::slice::from_ref(&jump),
        Some(41000)
    )
    .is_err());
    assert!(crate::app::rdp::plan_rdp_tunnel(&host, &[], Some(41000)).is_err());

    for bad in [
        RdpHost {
            ssh_local_port: Some(0),
            ..host.clone()
        },
        RdpHost {
            hostname: Some("-oProxyCommand=evil".into()),
            ..host.clone()
        },
        RdpHost {
            width: Some(0),
            ..host.clone()
        },
        RdpHost {
            height: Some(9000),
            ..host.clone()
        },
    ] {
        assert!(bad.validate().is_err());
    }
    assert!(crate::app::rdp::allocate_ephemeral_local_port().unwrap() > 0);

    let dir = temp_dir("rdp-cli");
    let snippets_file = dir.join("snippets.json");
    let outcome = crate::cli::dispatch_cli(
        &[
            "rdp".to_string(),
            "add".to_string(),
            "evil".to_string(),
            "--ssh-remote-host".to_string(),
            "-oProxyCommand=evil".to_string(),
        ],
        &snippets_file,
        None,
    )
    .unwrap();
    assert_ne!(outcome.code, 0);
    assert!(!snippets_file.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn agents_and_dev_packs_parse_for_guest_install() {
    let dev = crate::helper_proto::pack_packages("dev").unwrap();
    assert!(dev.contains(&"mosh"));
    assert!(dev.contains(&"tmux"));
    let agents = crate::helper_proto::pack_packages("agents").unwrap();
    for package in [
        "nodejs",
        "npm",
        "python3",
        "python3-venv",
        "ripgrep",
        "fd-find",
        "jq",
        "tmux",
        "mosh",
        "git",
        "openssh-client",
        "curl",
        "ca-certificates",
    ] {
        assert!(
            agents.contains(&package),
            "agents pack missing {package}"
        );
    }
    assert!(agents.iter().all(|line| !line.starts_with('#')));
    let gui = crate::helper_proto::pack_packages("gui").unwrap();
    for package in [
        "xwayland",
        "xauth",
        "xkb-data",
        "libxkbcommon0",
        "mesa-utils",
        "libgl1-mesa-dri",
        "libvulkan1",
        "mesa-vulkan-drivers",
    ] {
        assert!(gui.contains(&package), "gui pack missing {package}");
    }
    assert!(gui.iter().all(|line| !line.starts_with('#')));
    assert!(crate::helper_proto::pack_packages("agents ").is_some());
    assert!(crate::helper_proto::pack_packages("gui ").is_some());
    assert!(crate::helper_proto::pack_packages("missing").is_none());
}
