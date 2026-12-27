//! Security regression tests for terminal output handling.
//!
//! These tests guard invariants that prevent untrusted PTY output from
//! injecting commands, exfiltrating screen contents, or reading files outside
//! the allowed image roots.

use base64::Engine as _;
use darky_term::{KittyGraphics, MimeClipboardRequest, Terminal};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

fn unique_temp_path(tag: &str) -> PathBuf {
    let name = format!(
        "darky-sec-{tag}-{}-{}",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    );
    std::env::temp_dir().join(name)
}

fn encoded(path: &Path) -> String {
    base64::engine::general_purpose::STANDARD.encode(path.to_string_lossy().as_bytes())
}

fn kitty_file_payload(transmit: &str, path: &Path) -> Vec<u8> {
    format!(
        "Ga=t,f=32,s=1,v=1,t={transmit};{}",
        encoded(path)
    )
    .into_bytes()
}

fn last_kitty_reply(graphics: &mut KittyGraphics) -> String {
    let reply = graphics
        .responses
        .pop()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    assert!(
        graphics.responses.is_empty(),
        "unexpected extra Kitty replies: {:?}",
        graphics.responses
    );
    reply
}

#[test]
fn title_queries_produce_no_pty_responses_and_strip_controls() {
    let mut term = Terminal::new(20, 4, 100);
    term.feed(b"visible screen text\r\nsecond line");

    // OSC 0/1/2 titles must never retain control characters after cleaning.
    let mut title = b"\x1b]0;safe".to_vec();
    title.extend_from_slice(b"\r\n\x01\x08\x7fTitle\x07");
    term.feed(&title);
    assert!(!term.title.chars().any(|c| c.is_control()));
    assert_eq!(term.title, "safeTitle");
    assert_eq!(term.icon_title, "safeTitle");

    let mut icon = b"\x1b]1;icon\r\n\tname\x1b\\".to_vec();
    term.feed(&icon);
    assert!(!term.icon_title.chars().any(|c| c.is_control()));
    assert_eq!(term.icon_title, "iconname");

    let mut win_title = b"\x1b]2;win\r\x01title\x07".to_vec();
    term.feed(&win_title);
    assert_eq!(term.title, "wintitle");
    win_title.clear();
    icon.clear();

    // CSI 20 t (window title report) and CSI 21 t (icon title report) are
    // classic terminal command-injection vectors and must emit zero bytes.
    term.feed(b"\x1b[20t\x1b[21t\x1b[20;0t\x1b[21;0t");
    assert!(
        term.take_responses().is_empty(),
        "title reporting must be disabled"
    );
    assert!(term.take_window_ops().is_empty());
}

#[test]
fn decrqcra_produces_no_pty_response_bytes() {
    let mut term = Terminal::new(12, 3, 100);
    term.feed(b"TOP SECRET\r\nline two\x1b[1m styled");
    // DECRQCRA (CSI ... * y) with and without explicit checksum coordinates.
    term.feed(b"\x1b[1;0;1;1;1;12*y\x1b[2;0;2;1;1;5*y\x1b[0*y\x1b[1;1;1;1;1;1*y");
    assert!(
        term.take_responses().is_empty(),
        "DECRQCRA must not disclose screen contents"
    );
    // Also verify the sequence did not clear or perturb the visible grid.
    let text: String = term.lines()[0]
        .cells
        .iter()
        .map(|cell| cell.text())
        .collect::<String>()
        .trim_end()
        .to_string();
    assert_eq!(text, "TOP SECRET");
}

#[test]
fn kitty_file_transmit_rejects_hidden_and_outside_roots_with_uniform_eperm() {
    let base = unique_temp_path("root");
    fs::create_dir_all(&base).unwrap();
    let mut graphics = KittyGraphics::new();

    for hidden in [".ssh", ".gnupg", ".config", ".darky-secret"] {
        let path = base.join(hidden).join("image.png");
        graphics.handle_apc(
            &kitty_file_payload("f", &path),
            (0, 0),
            0,
            (10, 10),
            false,
        );
        let reply = last_kitty_reply(&mut graphics);
        assert!(
            reply.contains("EPERM:path not allowed"),
            "hidden component {hidden} must be rejected with EPERM, got {reply:?}"
        );
        assert!(reply.contains("EPERM"), "uniform EPERM for {hidden}");
        assert!(!reply.contains("ENOENT"));
        assert!(!reply.contains("EFBIG"));
    }

    // Existing and missing files outside the allowlist get the same EPERM
    // response before any existence/size oracle can run.
    let outside_existing = Path::new("/etc/hosts");
    let outside_missing = Path::new("/etc/darky-security-missing-file");
    let mut replies = Vec::new();
    for path in [outside_existing, outside_missing] {
        graphics.handle_apc(
            &kitty_file_payload("f", path),
            (0, 0),
            0,
            (10, 10),
            false,
        );
        replies.push(last_kitty_reply(&mut graphics));
    }
    assert_eq!(replies[0], replies[1]);
    assert!(replies[0].contains("EPERM:path not allowed"), "{replies:?}");
    assert!(!replies[0].contains("ENOENT"));
    assert!(!replies[0].contains("EFBIG"));

    // Parent traversal is rejected lexically before joining roots.
    let traversal = base.join("..").join("etc").join("passwd");
    graphics.handle_apc(
        &kitty_file_payload("f", &traversal),
        (0, 0),
        0,
        (10, 10),
        false,
    );
    assert!(last_kitty_reply(&mut graphics).contains("EPERM:path not allowed"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn kitty_temp_transmit_requires_temp_dir_marker_and_rejects_symlinks() {
    let base = unique_temp_path("temp");
    fs::create_dir_all(&base).unwrap();
    let mut graphics = KittyGraphics::new();

    // Outside temp roots (even with the marker in the name) is EPERM.
    let outside = Path::new("/root/tty-graphics-protocol-outside");
    graphics.handle_apc(
        &kitty_file_payload("t", outside),
        (0, 0),
        0,
        (10, 10),
        false,
    );
    assert!(last_kitty_reply(&mut graphics).contains("EPERM:path not allowed"));

    // A /tmp file without the marker in its basename is rejected and kept.
    let unmarked = base.join("payload.bin");
    fs::write(&unmarked, b"do-not-touch").unwrap();
    graphics.handle_apc(
        &kitty_file_payload("t", &unmarked),
        (0, 0),
        0,
        (10, 10),
        false,
    );
    assert!(last_kitty_reply(&mut graphics)
        .contains("EPERM:temp file must contain tty-graphics-protocol"));
    assert!(unmarked.exists(), "rejected temp file must not be unlinked");

    // Symlinked temp file is rejected and its target is never deleted.
    let target = base.join("real-target-secret");
    fs::write(&target, b"secret").unwrap();
    let link = base.join("tty-graphics-protocol-link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    graphics.handle_apc(
        &kitty_file_payload("t", &link),
        (0, 0),
        0,
        (10, 10),
        false,
    );
    let reply = last_kitty_reply(&mut graphics);
    assert!(reply.contains("EPERM:symlinks not allowed"), "{reply:?}");
    assert!(target.exists(), "symlink target must never be unlinked");
    assert!(fs::symlink_metadata(&link).is_ok(), "symlink itself must stay");

    // A valid marked regular temp file is consumed and removed.
    let valid = base.join("tty-graphics-protocol-ok");
    fs::write(&valid, [1u8, 2, 3, 4]).unwrap();
    graphics.handle_apc(
        &kitty_file_payload("t", &valid),
        (0, 0),
        0,
        (10, 10),
        false,
    );
    let reply = last_kitty_reply(&mut graphics);
    assert!(reply.contains("OK"), "valid temp transmit should succeed: {reply:?}");
    assert!(!valid.exists(), "consumed temp file must be removed");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn kitty_shm_transmit_rejects_symlinks_via_resolver() {
    let base = unique_temp_path("shm");
    fs::create_dir_all(&base).unwrap();
    let target = base.join("shm-target");
    fs::write(&target, b"shm-secret").unwrap();
    let link = base.join("shm-link");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    let mut graphics = KittyGraphics::new();
    let link_for_resolver = link.clone();
    graphics.path_resolver = Some(Box::new(move |_| Some(link_for_resolver.clone())));
    // t=s takes a bare name; the resolver maps it to the symlink host path.
    let payload = format!(
        "Ga=t,f=32,s=1,v=1,t=s;{}",
        base64::engine::general_purpose::STANDARD.encode(b"darky-sec-test-shm")
    );
    graphics.handle_apc(payload.as_bytes(), (0, 0), 0, (10, 10), false);
    let reply = last_kitty_reply(&mut graphics);
    assert!(reply.contains("EPERM:symlinks not allowed"), "{reply:?}");
    assert!(target.exists(), "symlink target must never be deleted");
    assert!(fs::symlink_metadata(&link).is_ok());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn oversized_osc52_and_osc5522_payloads_are_bounded_and_dropped() {
    const LIMIT: usize = 6 * 1024 * 1024;
    let mut term = Terminal::new(10, 2, 10);

    // OSC 52 payload longer than MAX_OSC must be discarded without allocating
    // clipboard contents or queueing a request.
    let mut osc52 = b"\x1b]52;c;".to_vec();
    osc52.resize(osc52.len() + LIMIT + 64, b'A');
    osc52.push(0x07);
    term.feed(&osc52);
    assert!(term.take_clipboard_requests().is_empty());

    let mut osc5522 = b"\x1b]5522;type=write:mime=text/plain;".to_vec();
    osc5522.resize(osc5522.len() + LIMIT + 64, b'B');
    osc5522.extend_from_slice(b"\x1b\\");
    term.feed(&osc5522);
    assert!(term.take_mime_clipboard_requests().is_empty());
}

#[test]
fn osc5522_standard_write_mime_list_is_never_stored_as_clipboard_text() {
    let mut term = Terminal::new(20, 2, 10);
    // Standard initiation encodes the list of offered MIME types in the
    // `type=write` payload; the actual clipboard bytes arrive via `wdata`.
    term.feed(b"\x1b]5522;type=write;dGV4dC9wbGFpbg==\x1b\\");
    assert!(
        term.take_mime_clipboard_requests().is_empty(),
        "MIME offer header must not be stored as clipboard data"
    );

    term.feed(b"\x1b]5522;type=wdata;aGVsbG8g\x1b\\");
    assert!(term.take_mime_clipboard_requests().is_empty());
    term.feed(b"\x1b]5522;type=wdata;d29ybGQ=\x1b\\");
    assert!(term.take_mime_clipboard_requests().is_empty());
    term.feed(b"\x1b]5522;type=wdata\x1b\\");

    let requests = term.take_mime_clipboard_requests();
    assert_eq!(
        requests,
        vec![MimeClipboardRequest::Write {
            mime: "text/plain".to_string(),
            data: b"hello world".to_vec(),
        }],
        "only the wdata payload may become clipboard text"
    );
}
