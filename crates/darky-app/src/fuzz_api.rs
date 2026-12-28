//! Stable read-only entry points for the coverage-guided fuzz targets in
//! `fuzz/`. Enabled only through the `fuzzing` feature so production builds
//! and public APIs stay unchanged.

use crate::helper_proto;
use crate::rootfs_util;
use crate::zmodem;
use darky_render::{presets, Config};
use std::path::Path;

/// Fuzz `DKY1` request framing.
pub fn helper_decode_request(data: &[u8]) {
    let _ = helper_proto::decode_request(data);
}

/// Fuzz `DKY1` response framing.
pub fn helper_decode_response(data: &[u8]) {
    let _ = helper_proto::decode_response(data);
}

/// Fuzz the POSIX-like shell-word parser used by the guest helper client.
pub fn helper_parse_shell_words(input: &str) {
    let _ = helper_proto::parse_shell_words(input);
}

/// Fuzz helper argument parsing and filename sanitization.
pub fn helper_arguments(input: &str) {
    let words = helper_proto::parse_shell_words(input).unwrap_or_default();
    let _ = helper_proto::parse_notification_args(&words);
    let _ = helper_proto::parse_dialog_args(&words);
    let _ = helper_proto::safe_share_file_name(Path::new(input));
    let _ = helper_proto::expand_guest_path(input);
    let _ = helper_proto::pack_packages(input);
}

/// Fuzz `config.json` parsing (theme, clamps, keybindings, word chars).
pub fn config_json(raw: &str) {
    let presets = presets();
    let _ = Config::from_json(raw, &presets);
}

/// Fuzz SSH config and Termux-style keybar parsers.
pub fn keybar_properties(raw: &str) {
    let _ = crate::app::keybar::parse_keybar_properties(raw);
}

/// Fuzz OpenSSH client config parsing.
pub fn ssh_config(raw: &str) {
    let _ = darky_core::snippets::parse_ssh_config(raw);
}

/// Fuzz archive member name/symlink validation helpers.
pub fn archive_paths(member: &[u8], base: &[u8], target: &[u8]) -> bool {
    let safe_member = rootfs_util::safe_relative_bytes(member);
    let base = rootfs_util::safe_relative_bytes(base).unwrap_or_default();
    let safe_link = rootfs_util::safe_zip_symlink_target(&base, Path::new(
        std::ffi::OsStr::from_bytes(target),
    ));
    // Also exercise the Android `/data/user/<uid>` <-> `/data/data` symlink
    // rewrite helpers with arbitrary byte targets.
    let rootfs = Path::new("/data/user/0/dev.darky.darky/files/rootfs");
    let home = Path::new("/data/user/0/dev.darky.darky/files/home");
    let stored = rootfs_util::rewrite_backup_symlink_target(target, rootfs, home);
    let _ = rootfs_util::rewrite_restored_symlink_target(&stored, rootfs, home);
    let _ = rootfs_util::is_volatile_rootfs_path(Path::new(
        std::ffi::OsStr::from_bytes(member),
    ));
    safe_member.is_some() && safe_link
}

/// Fuzz ZModem marker detection, hold-back and header stripping.
pub fn zmodem_scan(data: &[u8]) {
    let _ = zmodem::detect(data);
    let _ = zmodem::marker_hold_back(data);
    let mut tail = Vec::new();
    let _ = zmodem::strip_any_pending_headers(&mut tail, data);
    let mut tail = Vec::new();
    let _ = zmodem::strip_pending_headers(&mut tail, data, zmodem::ZmodemKind::Download);
}

/// Fuzz PNG decoding used for terminal background images.
pub fn png_rgba(data: &[u8]) {
    let _ = crate::decode_png_rgba(data);
}

use std::os::unix::ffi::OsStrExt;
