//! Shell rc helpers, Starship palette syncing and fastfetch sizing.
//!
//! These live inside the app so the settings panel can rewrite the Starship
//! palette and enable Starship in the configured shell without shelling out
//! to the legacy installer.

use darky_core::config as app_config;
use darky_render::theme::STARSHIP_THEMES;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub const STARSHIP_TEMPLATE: &str = include_str!("../../../legacy/starship.toml");
pub const FASTFETCH_CONFIG: &str = include_str!("../../../legacy/fastfetch.jsonc");

pub const SHELL_IDS: [&str; 3] = ["bash", "zsh", "fish"];

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
        .unwrap_or(false)
}

fn guest_bin_path(name: &str) -> PathBuf {
    PathBuf::from(format!("{}/bin/{name}", darky_core::pty::GUEST_PREFIX))
}

/// Search `PATH` (plus optional extra directories) for an executable.
pub fn find_executable(
    binary: &str,
    path_env: Option<&str>,
    extra_dirs: &[PathBuf],
) -> Option<PathBuf> {
    if binary.contains('/') {
        let path = PathBuf::from(binary);
        return is_executable(&path).then_some(path);
    }
    let mut dirs: Vec<PathBuf> = path_env
        .unwrap_or("")
        .split(':')
        .filter(|entry| !entry.is_empty())
        .map(PathBuf::from)
        .collect();
    dirs.extend(extra_dirs.iter().cloned());
    for dir in dirs {
        let candidate = dir.join(binary);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

pub fn common_bin_dirs() -> [PathBuf; 3] {
    [
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/bin"),
    ]
}

pub fn find_in_env(binary: &str) -> Option<PathBuf> {
    let path_env = std::env::var("PATH").ok();
    let extra = common_bin_dirs();
    find_executable(binary, path_env.as_deref(), &extra)
}

/// Palette key (`blue`, `purple`, ...) for a `darky-*` Starship palette.
pub fn palette_short(id: &str) -> &str {
    id.strip_prefix("darky-").unwrap_or(id)
}

/// Produce the new Starship config text for `palette`.
///
/// If the existing file already carries the Darky palette tables we only
/// rewrite the top-level `palette` key, keeping personal prompt tweaks.
/// Otherwise the shipped Darky template is used so every palette exists.
pub fn starship_config_with_palette(existing: Option<&str>, palette: &str) -> String {
    let template = set_starship_palette_line(STARSHIP_TEMPLATE, palette);
    let Some(text) = existing.filter(|text| !text.trim().is_empty()) else {
        return template;
    };
    if !text.contains(&format!("[palettes.{palette}]")) {
        return template;
    }
    let has_top_level_palette = text
        .lines()
        .take_while(|line| !line.trim_start().starts_with('['))
        .any(is_palette_assignment);
    if has_top_level_palette {
        return set_starship_palette_line(text, palette);
    }
    // Our palette tables are present but the top-level key was removed:
    // insert it before the first table header.
    let mut out = String::with_capacity(text.len() + 40);
    let mut inserted = false;
    for line in text.split_inclusive('\n') {
        if !inserted && line.trim_start().starts_with('[') {
            out.push_str(&format!("palette = \"{palette}\"\n\n"));
            inserted = true;
        }
        out.push_str(line);
    }
    if !inserted {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!("palette = \"{palette}\"\n"));
    }
    out
}

fn is_palette_assignment(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("palette")
        .is_some_and(|rest| rest.trim_start().starts_with('='))
}

fn set_starship_palette_line(text: &str, palette: &str) -> String {
    let replacement = format!("palette = \"{palette}\"");
    let mut replaced = false;
    let mut in_table = false;
    let mut lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            if line.trim_start().starts_with('[') {
                in_table = true;
            }
            if !in_table && is_palette_assignment(line) {
                replaced = true;
                replacement.clone()
            } else {
                line.to_string()
            }
        })
        .collect();
    if !replaced {
        let pos = lines
            .iter()
            .position(|line| line.trim_start().starts_with('['))
            .unwrap_or(lines.len());
        if pos == 0 {
            lines.insert(0, replacement);
        } else {
            lines.insert(pos, String::new());
            lines.insert(pos + 1, replacement);
        }
    }
    lines.join("\n")
}

fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    // Follow dotfile symlinks so Stow/chezmoi/Nix-managed files keep their
    // symlink instead of being replaced by a regular file.
    let resolved;
    let path = if path.is_symlink() {
        resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        resolved.as_path()
    } else {
        path
    };
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("starship.toml");
    let tmp = path.with_file_name(format!("{name}.{}.darky-tmp", std::process::id()));
    {
        let mut file = fs::File::create(&tmp)
            .map_err(|err| format!("could not write {}: {err}", tmp.display()))?;
        file.write_all(content.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|err| format!("could not write {}: {err}", tmp.display()))?;
    }
    fs::rename(&tmp, path).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        format!("could not replace {}: {err}", path.display())
    })
}

pub fn starship_config_path() -> PathBuf {
    if darky_core::pty::android_guest_active() {
        if let Ok(home) = home_dir() {
            return home.join(".config/starship.toml");
        }
    }
    app_config::config_base().join("starship.toml")
}

/// Apply a Starship palette to `~/.config/starship.toml` atomically.
pub fn apply_starship_palette(path: &Path, palette: &str) -> Result<(), String> {
    if !STARSHIP_THEMES.contains(&palette) {
        return Err(format!("unknown Starship palette: {palette}"));
    }
    let existing = fs::read_to_string(path).ok();
    let next = starship_config_with_palette(existing.as_deref(), palette);
    if existing.as_deref() == Some(next.as_str()) {
        return Ok(());
    }
    if let Some(raw) = &existing {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("starship.toml");
        let backup = path.with_file_name(format!("{name}.darky-backup"));
        if !backup.exists() {
            let _ = fs::write(&backup, raw);
        }
    }
    write_atomic(path, &next)
}

// ─── Starship shell setup ───────────────────────────────────────────

fn home_dir() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".to_string())
}

/// Map a shell path or basename to one of the supported shell ids.
pub fn shell_id_from_path(path: &str) -> Option<&'static str> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let name = Path::new(trimmed).file_name().and_then(|n| n.to_str())?;
    SHELL_IDS.iter().copied().find(|id| *id == name)
}

pub fn shell_rc_path(home: &Path, shell_id: &str) -> Option<PathBuf> {
    match shell_id {
        "bash" => Some(home.join(".bashrc")),
        "zsh" => Some(home.join(".zshrc")),
        "fish" => Some(home.join(".config/fish/config.fish")),
        _ => None,
    }
}

/// Whether any non-comment line contains `needle`.
fn has_active_line(text: &str, needle: &str) -> bool {
    text.lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with('#'))
        .any(|line| line.contains(needle))
}

/// Whether any active rc line adds `~/.local/bin` to `PATH`.
fn has_local_bin_path(text: &str) -> bool {
    text.lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with('#'))
        .any(|line| {
            let lower = line.to_ascii_lowercase();
            let sets_path = lower.starts_with("export path=")
                || lower.starts_with("path=")
                || lower.starts_with("typeset -x path=")
                || lower.starts_with("fish_add_path");
            sets_path
                && (line.contains("$HOME/.local/bin")
                    || line.contains("${HOME}/.local/bin")
                    || line.contains("~/.local/bin"))
        })
}

pub fn starship_init_line(shell_id: &str) -> Option<&'static str> {
    match shell_id {
        "bash" => Some("eval \"$(starship init bash)\"  # Darky"),
        "zsh" => Some("eval \"$(starship init zsh)\"  # Darky"),
        "fish" => Some("starship init fish | source  # Darky"),
        _ => None,
    }
}

fn append_rc_line(text: &mut String, line: &str) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(line);
    text.push('\n');
}

/// Make sure `rc` loads Starship and can find a user-local binary.
/// Returns `true` when the file was changed.
pub fn ensure_starship_init(rc: &Path, shell_id: &str) -> Result<bool, String> {
    let init =
        starship_init_line(shell_id).ok_or_else(|| format!("unsupported shell: {shell_id}"))?;
    let existing = fs::read_to_string(rc).unwrap_or_default();
    let mut next = existing.clone();
    if !has_local_bin_path(&next) {
        let path_line = match shell_id {
            "fish" => "fish_add_path --global $HOME/.local/bin  # Darky",
            _ => "export PATH=\"$HOME/.local/bin:$PATH\"  # Darky",
        };
        append_rc_line(&mut next, path_line);
    }
    if !has_active_line(&next, "starship init") {
        append_rc_line(&mut next, init);
    }
    if next == existing && rc.exists() {
        return Ok(false);
    }
    write_atomic(rc, &next)?;
    Ok(true)
}

/// Enable Starship in the configured shell and the login shell (when they
/// differ). Returns the rc files that were created or changed.
pub fn enable_starship_for_shells(
    configured_shell: &str,
    login_shell: Option<&str>,
    home: &Path,
) -> Result<Vec<PathBuf>, String> {
    let mut ids: Vec<&'static str> = Vec::new();
    if let Some(id) = shell_id_from_path(configured_shell) {
        ids.push(id);
    }
    if let Some(login) = login_shell {
        if let Some(id) = shell_id_from_path(login) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    if ids.is_empty() {
        return Err("no supported shell found for Starship init".to_string());
    }
    let mut changed = Vec::new();
    for id in ids {
        let rc = shell_rc_path(home, id).ok_or_else(|| format!("no rc file for shell: {id}"))?;
        if ensure_starship_init(&rc, id)? {
            changed.push(rc);
        }
    }
    Ok(changed)
}

fn android_guest_default_shell() -> Option<PathBuf> {
    if !darky_core::pty::android_guest_active() {
        return None;
    }
    let home = home_dir().ok()?;
    let link = home.join(".config/darky/shell");
    if let Ok(target) = fs::read_link(&link) {
        if shell_id_from_path(&target.to_string_lossy()).is_some() {
            let text = target.to_string_lossy().into_owned();
            if darky_core::pty::guest_to_host(&text).is_file() {
                return Some(PathBuf::from(text));
            }
            if let Some(name) = target.file_name().and_then(|name| name.to_str()) {
                for guest in [
                    format!("{}/bin/{name}", darky_core::pty::GUEST_PREFIX),
                    format!("/bin/{name}"),
                ] {
                    if darky_core::pty::guest_to_host(&guest).is_file() {
                        return Some(PathBuf::from(guest));
                    }
                }
            }
        }
    }
    for name in ["bash", "zsh", "fish", "sh"] {
        for guest in [
            format!("{}/bin/{name}", darky_core::pty::GUEST_PREFIX),
            format!("/bin/{name}"),
        ] {
            if darky_core::pty::guest_to_host(&guest).is_file() {
                return Some(PathBuf::from(guest));
            }
        }
    }
    None
}

pub fn enable_starship_prompt(configured_shell: &str) -> Result<Vec<PathBuf>, String> {
    let home = home_dir()?;
    let configured =
        if configured_shell.trim().is_empty() && darky_core::pty::android_guest_active() {
            android_guest_default_shell()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            configured_shell.to_string()
        };
    let login = std::env::var("SHELL").ok();
    enable_starship_for_shells(&configured, login.as_deref(), &home)
}

/// Locate the Starship binary on PATH, in common system dirs, or in
/// `~/.local/bin`.
pub fn find_starship_in(path_env: Option<&str>, home: Option<&Path>) -> Option<PathBuf> {
    let mut extra = common_bin_dirs().to_vec();
    if let Some(home) = home {
        extra.push(home.join(".local/bin"));
    }
    find_executable("starship", path_env, &extra)
}

pub fn find_starship() -> Option<PathBuf> {
    if darky_core::pty::android_guest_active() {
        for guest in [
            format!("{}/.local/bin/starship", darky_core::pty::GUEST_HOME),
            format!("{}/bin/starship", darky_core::pty::GUEST_PREFIX),
            "/usr/local/bin/starship".to_string(),
        ] {
            let host = darky_core::pty::guest_to_host(&guest);
            if is_executable(&host) {
                return Some(PathBuf::from(guest));
            }
        }
        return None;
    }
    let path_env = std::env::var("PATH").ok();
    let home = home_dir().ok();
    find_starship_in(path_env.as_deref(), home.as_deref())
}

/// Locate fastfetch in the guest rootfs (Android) or on `PATH`.
pub fn find_fastfetch() -> Option<PathBuf> {
    if darky_core::pty::android_guest_active() {
        for guest in [
            format!("{}/bin/fastfetch", darky_core::pty::GUEST_PREFIX),
            "/usr/local/bin/fastfetch".to_string(),
            format!("{}/.local/bin/fastfetch", darky_core::pty::GUEST_HOME),
            "/bin/fastfetch".to_string(),
        ] {
            let host = darky_core::pty::guest_to_host(&guest);
            if is_executable(&host) {
                return Some(PathBuf::from(guest));
            }
        }
        return None;
    }
    find_in_env("fastfetch")
}

pub fn fastfetch_config_path() -> PathBuf {
    if darky_core::pty::android_guest_active() {
        if let Ok(home) = home_dir() {
            return home.join(".config/fastfetch/config.jsonc");
        }
    }
    app_config::config_base().join("fastfetch/config.jsonc")
}

fn fastfetch_config_for(existing: Option<&str>) -> Option<&'static str> {
    match existing {
        None => Some(FASTFETCH_CONFIG),
        Some(text) if text.trim().is_empty() => Some(FASTFETCH_CONFIG),
        // Respect an existing user configuration; only add ours when fastfetch
        // would otherwise fall back to its wide, wrapping default layout.
        Some(_) => None,
    }
}

/// Install the compact fastfetch config once fastfetch is present. Returns
/// `true` when the config file was created or upgraded.
pub fn ensure_fastfetch_config() -> Result<bool, String> {
    if find_fastfetch().is_none() {
        return Ok(false);
    }
    let path = fastfetch_config_path();
    let existing = match fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(format!("could not read {}: {err}", path.display())),
    };
    let Some(next) = fastfetch_config_for(existing.as_deref()) else {
        return Ok(false);
    };
    write_atomic(&path, next)?;
    Ok(true)
}

fn starship_release_arch(machine: &str) -> Option<&'static str> {
    match machine.trim() {
        "x86_64" | "amd64" => Some("x86_64-unknown-linux-musl"),
        "aarch64" | "arm64" => Some("aarch64-unknown-linux-musl"),
        "armv7l" | "armv7" => Some("armv7-unknown-linux-gnueabihf"),
        _ => None,
    }
}

pub fn starship_release_url(machine: &str) -> Option<String> {
    let arch = starship_release_arch(machine)?;
    Some(format!(
        "https://github.com/starship/starship/releases/latest/download/starship-{arch}.tar.gz"
    ))
}

pub const STARSHIP_PINNED_VERSION: &str = "1.28.0";
const STARSHIP_PINNED_AARCH64_ASSET: &str = "aarch64-unknown-linux-musl";
const STARSHIP_PINNED_AARCH64_SHA256: &str =
    "d29296faadd11db877086492dca0a3e8bb042ddaf9c3501323102a35ea20a499";
const STARSHIP_PINNED_X86_64_ASSET: &str = "x86_64-unknown-linux-musl";
const STARSHIP_PINNED_X86_64_SHA256: &str =
    "fbb1a6b10f148b0cc7a174601430d0f29b80df2a115f2ab2cfc3b1c744df0e04";

fn starship_pinned_url(asset: &str) -> String {
    format!(
        "https://github.com/starship/starship/releases/download/v{STARSHIP_PINNED_VERSION}/starship-{asset}.tar.gz"
    )
}

/// Pinned official Starship release for the Android guest architectures.
pub fn starship_pinned_release(machine: &str) -> Option<(String, &'static str)> {
    match machine.trim() {
        "aarch64" | "arm64" => Some((
            starship_pinned_url(STARSHIP_PINNED_AARCH64_ASSET),
            STARSHIP_PINNED_AARCH64_SHA256,
        )),
        "x86_64" | "amd64" => Some((
            starship_pinned_url(STARSHIP_PINNED_X86_64_ASSET),
            STARSHIP_PINNED_X86_64_SHA256,
        )),
        _ => None,
    }
}

/// Create a private (0700) staging directory under `~/.cache/darky` instead
/// of a predictable world-writable `/tmp` path.
fn private_staging_dir(tag: &str) -> Result<PathBuf, String> {
    let home = home_dir()?;
    let base = home.join(".cache/darky");
    fs::create_dir_all(&base)
        .map_err(|err| format!("could not create {}: {err}", base.display()))?;
    let _ = fs::set_permissions(&base, fs::Permissions::from_mode(0o700));
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = base.join(format!("{tag}-{}-{nanos}", std::process::id()));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|err| format!("could not create {}: {err}", dir.display()))?;
    Ok(dir)
}

/// Download the official Starship release into `~/.local/bin` without
/// requiring administrator rights.
pub fn install_starship_local() -> Result<PathBuf, String> {
    if let Some(existing) = find_starship() {
        return Ok(existing);
    }
    let home = home_dir()?;
    if darky_core::pty::android_guest_active() {
        return install_starship_android_guest(&home);
    }
    let machine = Command::new("uname")
        .arg("-m")
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| std::env::consts::ARCH.to_string());
    let url = starship_release_url(&machine)
        .ok_or_else(|| format!("unsupported architecture for Starship: {machine}"))?;
    let curl = find_in_env("curl").ok_or_else(|| "curl is not installed".to_string())?;
    let tar = find_in_env("tar").ok_or_else(|| "tar is not installed".to_string())?;
    let tmp = private_staging_dir("starship")?;
    let result = (|| -> Result<PathBuf, String> {
        let archive = tmp.join("starship.tar.gz");
        let output = Command::new(&curl)
            .args(["-fsSL", "--connect-timeout", "20", "--max-time", "180"])
            .arg(&url)
            .arg("-o")
            .arg(&archive)
            .output()
            .map_err(|err| format!("could not run curl: {err}"))?;
        if !output.status.success() {
            return Err(format!(
                "could not download Starship: {}",
                short_error(&output)
            ));
        }
        let output = Command::new(&tar)
            .arg("-xzf")
            .arg(&archive)
            .arg("-C")
            .arg(&tmp)
            .output()
            .map_err(|err| format!("could not run tar: {err}"))?;
        if !output.status.success() {
            return Err(format!(
                "could not unpack Starship: {}",
                short_error(&output)
            ));
        }
        let binary = tmp.join("starship");
        if !binary.is_file() {
            return Err("the Starship archive did not contain a binary".to_string());
        }
        let dest = home.join(".local/bin/starship");
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
        }
        let staged = dest.with_file_name(format!(".starship.{}.tmp", std::process::id()));
        let _ = fs::remove_file(&staged);
        let staged_result = (|| -> Result<(), String> {
            fs::copy(&binary, &staged)
                .map_err(|err| format!("could not write {}: {err}", staged.display()))?;
            fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))
                .map_err(|err| format!("could not mark {} executable: {err}", staged.display()))?;
            let check = Command::new(&staged)
                .arg("--version")
                .output()
                .map_err(|err| format!("could not run Starship: {err}"))?;
            if !check.status.success() {
                return Err(format!("Starship did not start: {}", short_error(&check)));
            }
            fs::rename(&staged, &dest)
                .map_err(|err| format!("could not install {}: {err}", dest.display()))?;
            Ok(())
        })();
        if let Err(err) = staged_result {
            let _ = fs::remove_file(&staged);
            return Err(err);
        }
        Ok(dest)
    })();
    let _ = fs::remove_dir_all(&tmp);
    result
}

/// Install the pinned official Starship release into the guest-visible
/// `$HOME/.local/bin/starship` using the guest's curl/tar/sha256sum. The
/// binary is downloaded and verified inside proot, then copied atomically
/// into the host home bind.
fn install_starship_android_guest(home: &Path) -> Result<PathBuf, String> {
    let machine = std::env::consts::ARCH;
    let (url, expected_sha) = starship_pinned_release(machine)
        .ok_or_else(|| format!("unsupported architecture for Starship: {machine}"))?;
    let tmp_host = private_staging_dir("starship")?;
    let guest_tmp = darky_core::pty::host_to_guest(&tmp_host);
    if !guest_tmp.starts_with('/') {
        let _ = fs::remove_dir_all(&tmp_host);
        return Err("could not map Starship staging directory into the guest".to_string());
    }
    let guest_archive = format!("{guest_tmp}/starship.tar.gz");
    let guest_binary = format!("{guest_tmp}/starship");
    let result = (|| -> Result<PathBuf, String> {
        let curl = guest_bin_path("curl");
        let download = darky_core::pty::run_android_guest(&[
            curl.to_string_lossy().into_owned(),
            "-fsSL".to_string(),
            "--connect-timeout".to_string(),
            "20".to_string(),
            "--max-time".to_string(),
            "180".to_string(),
            url.clone(),
            "-o".to_string(),
            guest_archive.clone(),
        ])?;
        if !download.status.success() {
            return Err(format!(
                "could not download Starship: {}",
                short_error(&download)
            ));
        }

        let sha256sum = guest_bin_path("sha256sum");
        let checksum = darky_core::pty::run_android_guest(&[
            sha256sum.to_string_lossy().into_owned(),
            guest_archive.clone(),
        ])?;
        if !checksum.status.success() {
            return Err(format!(
                "could not checksum Starship: {}",
                short_error(&checksum)
            ));
        }
        let actual_sha = String::from_utf8_lossy(&checksum.stdout)
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if actual_sha != expected_sha.to_ascii_lowercase() {
            return Err(format!(
                "Starship checksum mismatch: expected {expected_sha}, got {actual_sha}"
            ));
        }

        let tar = guest_bin_path("tar");
        let unpack = darky_core::pty::run_android_guest(&[
            tar.to_string_lossy().into_owned(),
            "-xzf".to_string(),
            guest_archive.clone(),
            "-C".to_string(),
            guest_tmp.clone(),
        ])?;
        if !unpack.status.success() {
            return Err(format!(
                "could not unpack Starship: {}",
                short_error(&unpack)
            ));
        }
        let source = tmp_host.join("starship");
        let metadata = fs::symlink_metadata(&source)
            .map_err(|err| format!("the Starship archive did not contain a binary: {err}"))?;
        if !metadata.file_type().is_file() {
            return Err("the Starship archive entry is not a regular binary".to_string());
        }

        let check =
            darky_core::pty::run_android_guest(&[guest_binary.clone(), "--version".to_string()])?;
        if !check.status.success() {
            return Err(format!("Starship did not start: {}", short_error(&check)));
        }

        let dest = home.join(".local/bin/starship");
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
        }
        let staged = dest.with_file_name(format!(".starship.{}.tmp", std::process::id()));
        let _ = fs::remove_file(&staged);
        let staged_result = (|| -> Result<(), String> {
            fs::copy(&source, &staged)
                .map_err(|err| format!("could not write {}: {err}", staged.display()))?;
            fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))
                .map_err(|err| format!("could not mark {} executable: {err}", staged.display()))?;
            fs::rename(&staged, &dest)
                .map_err(|err| format!("could not install {}: {err}", dest.display()))?;
            Ok(())
        })();
        if let Err(err) = staged_result {
            let _ = fs::remove_file(&staged);
            return Err(err);
        }
        Ok(dest)
    })();
    let _ = fs::remove_dir_all(&tmp_host);
    result
}

// ─── Shell installation ─────────────────────────────────────────────

#[cfg(target_os = "android")]
const SHELL_APT_TTL: std::time::Duration = std::time::Duration::from_secs(15 * 60);
#[cfg(target_os = "android")]
static SHELL_APT_UPDATED: std::sync::Mutex<Option<std::time::Instant>> =
    std::sync::Mutex::new(None);

#[cfg(target_os = "android")]
fn shell_apt_lists_fresh(now: std::time::Instant) -> bool {
    SHELL_APT_UPDATED
        .lock()
        .ok()
        .and_then(|updated| *updated)
        .is_some_and(|updated| now.duration_since(updated) < SHELL_APT_TTL)
}

#[cfg(target_os = "android")]
fn mark_shell_apt_updated(now: std::time::Instant) {
    if let Ok(mut updated) = SHELL_APT_UPDATED.lock() {
        *updated = Some(now);
    }
}

fn short_error(output: &std::process::Output) -> String {
    let text = if output.stderr.is_empty() {
        String::from_utf8_lossy(&output.stdout).into_owned()
    } else {
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        format!("exit status {}", output.status)
    } else {
        trimmed
            .lines()
            .rev()
            .take(3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Install a supported shell inside the Android guest when it is missing.
/// Uses the guest's apt with noninteractive frontend; returns the resolved
/// guest path on success.
#[cfg(target_os = "android")]
pub fn install_guest_shell(id: &str) -> Result<String, String> {
    let package = match id {
        "bash" => "bash",
        "zsh" => "zsh",
        "fish" => "fish",
        _ => return Err(format!("unsupported shell: {id}")),
    };
    if let Some(path) = darky_core::pty::android_guest_shell(id) {
        return Ok(path);
    }
    crate::android::with_guest_package_lock(|| {
        if !shell_apt_lists_fresh(std::time::Instant::now()) {
            let update =
                crate::android::run_guest_package_command(&["/usr/bin/apt-get", "update"])?;
            if !update.status.success() {
                return Err(format!("apt-get update failed: {}", short_error(&update)));
            }
            mark_shell_apt_updated(std::time::Instant::now());
        }
        let install = crate::android::run_guest_package_command(&[
            "/usr/bin/apt-get",
            "install",
            "--yes",
            "--no-install-recommends",
            package,
        ])?;
        if !install.status.success() {
            return Err(format!(
                "apt-get install {package} failed: {}",
                short_error(&install)
            ));
        }
        darky_core::pty::android_guest_shell(id)
            .ok_or_else(|| format!("{package} was installed but no executable was found"))
    })
}

#[cfg(not(target_os = "android"))]
#[allow(dead_code)]
pub fn install_guest_shell(_id: &str) -> Result<String, String> {
    Err("guest shell installation is only available on Android".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "darky-app-integrations-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn starship_palette_rewrites_only_palette_line() {
        let text = starship_config_with_palette(None, "darky-purple");
        assert!(text.contains("palette = \"darky-purple\""));
        assert!(!text.contains("palette = \"darky-blue\""));
        assert!(text.contains("[palettes.darky-purple]"));
        let custom = format!("{text}\n[custom]\nkey = \"value\"\n");
        let again = starship_config_with_palette(Some(&custom), "darky-green");
        assert!(again.contains("palette = \"darky-green\""));
        assert!(again.contains("[custom]"));
        assert!(again.contains("key = \"value\""));
    }

    #[test]
    fn starship_palette_inserts_missing_key_and_upgrades_old_config() {
        let with_tables = "[palettes.darky-blue]\nprimary = \"#fff\"\n";
        let fixed = starship_config_with_palette(Some(with_tables), "darky-orange");
        assert!(fixed.contains("palette = \"darky-orange\""));
        assert!(fixed.contains("[palettes.darky-orange]"));
        assert!(fixed.contains("[palettes.darky-blue]"));
        // Old configuration without the Darky palettes falls back to the template.
        let old = "add_newline = true\npalette = \"darky\"\n";
        let upgraded = starship_config_with_palette(Some(old), "darky-green");
        assert!(upgraded.contains("palette = \"darky-green\""));
        assert!(upgraded.contains("[palettes.darky-green]"));
        assert!(!upgraded.contains("palette = \"darky\""));
    }

    #[test]
    fn apply_starship_palette_writes_atomically_with_backup() {
        let dir = temp_dir("starship-apply");
        let path = dir.join("starship.toml");
        let original = starship_config_with_palette(None, "darky-blue");
        fs::write(&path, &original).unwrap();
        apply_starship_palette(&path, "darky-orange").unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("palette = \"darky-orange\""));
        assert_eq!(
            fs::read_to_string(dir.join("starship.toml.darky-backup")).unwrap(),
            original
        );
        assert!(!dir
            .join(format!("starship.toml.{}.darky-tmp", std::process::id()))
            .exists());
        assert!(apply_starship_palette(&path, "bogus").is_err());
        let missing = dir.join("fresh/starship.toml");
        apply_starship_palette(&missing, "darky-blue").unwrap();
        assert!(missing.is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn executable_search_respects_path_order_and_permissions() {
        let dir = temp_dir("find-exe");
        let first = dir.join("first");
        let second = dir.join("second");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        let non_exec = second.join("fish");
        fs::write(&non_exec, "#!/bin/sh\n").unwrap();
        let path_env = format!("{}:{}", first.display(), second.display());
        assert_eq!(find_executable("fish", Some(&path_env), &[]), None);
        let exec = second.join("fish");
        fs::write(&exec, "#!/bin/sh\n").unwrap();
        let mut perms = fs::metadata(&exec).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&exec, perms).unwrap();
        assert_eq!(
            find_executable("fish", Some(&path_env), &[]),
            Some(exec.clone())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_starship_palette_exists_in_the_shipped_template() {
        for palette in STARSHIP_THEMES {
            assert!(
                STARSHIP_TEMPLATE.contains(&format!("[palettes.{palette}]")),
                "missing table for {palette}"
            );
            let text = starship_config_with_palette(None, palette);
            assert!(text.contains(&format!("palette = \"{palette}\"")));
            assert_eq!(
                text.matches("\npalette = ").count() + usize::from(text.starts_with("palette = ")),
                1,
                "exactly one top-level palette for {palette}"
            );
        }
    }

    #[test]
    fn shell_rc_paths_and_starship_init_lines_cover_supported_shells() {
        let home = Path::new("/tmp/example-home");
        assert_eq!(shell_rc_path(home, "bash"), Some(home.join(".bashrc")));
        assert_eq!(shell_rc_path(home, "zsh"), Some(home.join(".zshrc")));
        assert_eq!(
            shell_rc_path(home, "fish"),
            Some(home.join(".config/fish/config.fish"))
        );
        assert_eq!(shell_rc_path(home, "sh"), None);
        assert_eq!(shell_id_from_path("/usr/bin/bash"), Some("bash"));
        assert_eq!(shell_id_from_path("/usr/bin/zsh"), Some("zsh"));
        assert_eq!(shell_id_from_path("/usr/bin/fish"), Some("fish"));
        assert_eq!(shell_id_from_path("fish"), Some("fish"));
        assert_eq!(shell_id_from_path(""), None);
        assert_eq!(shell_id_from_path("/bin/tcsh"), None);
        assert_eq!(
            starship_init_line("bash"),
            Some("eval \"$(starship init bash)\"  # Darky")
        );
        assert_eq!(
            starship_init_line("zsh"),
            Some("eval \"$(starship init zsh)\"  # Darky")
        );
        assert_eq!(
            starship_init_line("fish"),
            Some("starship init fish | source  # Darky")
        );
        assert_eq!(starship_init_line("tcsh"), None);
    }

    #[test]
    fn ensure_starship_init_appends_path_and_init_once() {
        let dir = temp_dir("starship-rc");
        let bashrc = dir.join(".bashrc");
        fs::write(&bashrc, "export EDITOR=nano").unwrap();
        assert!(ensure_starship_init(&bashrc, "bash").unwrap());
        let first = fs::read_to_string(&bashrc).unwrap();
        assert!(first.contains("export EDITOR=nano\n"));
        assert!(first.contains("export PATH=\"$HOME/.local/bin:$PATH\"  # Darky"));
        assert!(first.contains("eval \"$(starship init bash)\"  # Darky"));
        assert!(!ensure_starship_init(&bashrc, "bash").unwrap());
        assert_eq!(fs::read_to_string(&bashrc).unwrap(), first);
        let zshrc = dir.join(".zshrc");
        assert!(ensure_starship_init(&zshrc, "zsh").unwrap());
        let zsh_text = fs::read_to_string(&zshrc).unwrap();
        assert!(zsh_text.contains("eval \"$(starship init zsh)\"  # Darky"));
        assert!(!ensure_starship_init(&zshrc, "zsh").unwrap());
        let fish_config = dir.join(".config/fish/config.fish");
        assert!(ensure_starship_init(&fish_config, "fish").unwrap());
        let fish_text = fs::read_to_string(&fish_config).unwrap();
        assert!(fish_text.contains("fish_add_path --global $HOME/.local/bin  # Darky"));
        assert!(fish_text.contains("starship init fish | source  # Darky"));
        assert!(!ensure_starship_init(&fish_config, "fish").unwrap());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enable_starship_updates_configured_and_login_shells() {
        let dir = temp_dir("starship-enable");
        fs::write(dir.join(".bashrc"), "# bash\n").unwrap();
        let changed =
            enable_starship_for_shells("/usr/bin/bash", Some("/usr/bin/bash"), &dir).unwrap();
        assert_eq!(changed.len(), 1);
        assert!(fs::read_to_string(dir.join(".bashrc"))
            .unwrap()
            .contains("starship init bash"));
        // Same shell twice keeps one set of lines.
        let changed =
            enable_starship_for_shells("/usr/bin/bash", Some("/usr/bin/bash"), &dir).unwrap();
        assert!(changed.is_empty());
        assert!(enable_starship_for_shells("", None, &dir).is_err());
        let zsh_changed =
            enable_starship_for_shells("/usr/bin/zsh", Some("/bin/zsh"), &dir).unwrap();
        assert_eq!(zsh_changed.len(), 1);
        assert!(fs::read_to_string(dir.join(".zshrc"))
            .unwrap()
            .contains("starship init zsh"));
        let fish_changed = enable_starship_for_shells("/usr/bin/fish", None, &dir).unwrap();
        assert_eq!(fish_changed.len(), 1);
        assert!(fs::read_to_string(dir.join(".config/fish/config.fish"))
            .unwrap()
            .contains("starship init fish | source"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn starship_pinned_release_has_verified_guest_checksums() {
        let (arm_url, arm_sha) = starship_pinned_release("aarch64").unwrap();
        assert_eq!(
            arm_url,
            "https://github.com/starship/starship/releases/download/v1.28.0/starship-aarch64-unknown-linux-musl.tar.gz"
        );
        assert_eq!(arm_sha.len(), 64);
        assert!(arm_sha.starts_with("d29296fa"));
        let (x86_url, x86_sha) = starship_pinned_release("x86_64").unwrap();
        assert_eq!(
            x86_url,
            "https://github.com/starship/starship/releases/download/v1.28.0/starship-x86_64-unknown-linux-musl.tar.gz"
        );
        assert_eq!(x86_sha.len(), 64);
        assert!(x86_sha.starts_with("fbb1a6b1"));
        assert!(starship_pinned_release("riscv64").is_none());
        assert_eq!(starship_pinned_release("arm64"), Some((arm_url, arm_sha)));
    }

    #[test]
    fn starship_release_url_maps_supported_arches() {
        assert_eq!(
            starship_release_url("x86_64").unwrap(),
            "https://github.com/starship/starship/releases/latest/download/starship-x86_64-unknown-linux-musl.tar.gz"
        );
        assert!(starship_release_url("aarch64")
            .unwrap()
            .contains("aarch64-unknown-linux-musl"));
        assert!(starship_release_url("armv7l").is_some());
        assert!(starship_release_url("riscv64").is_none());
    }

    #[test]
    fn find_starship_checks_user_local_bin() {
        let dir = temp_dir("starship-find");
        let bin_dir = dir.join(".local/bin");
        fs::create_dir_all(&bin_dir).unwrap();
        let starship = bin_dir.join("starship");
        fs::write(&starship, "#!/bin/sh\nexit 0\n").unwrap();
        let mut perms = fs::metadata(&starship).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&starship, perms).unwrap();
        assert_eq!(
            find_starship_in(Some(""), Some(&dir)),
            Some(starship.clone())
        );
        assert_eq!(
            find_starship_in(Some(""), Some(&dir.join("empty-home"))),
            None
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn starship_palette_upgrades_when_target_table_missing() {
        let old = "[palettes.darky-blue]\nprimary = \"#fff\"\n";
        let fixed = starship_config_with_palette(Some(old), "darky-teal");
        assert!(fixed.contains("palette = \"darky-teal\""));
        assert!(fixed.contains("[palettes.darky-teal]"));
    }

    #[test]
    fn starship_no_space_palette_is_replaced_once() {
        let text =
            STARSHIP_TEMPLATE.replacen("palette = \"darky-blue\"", "palette=\"darky-blue\"", 1);
        let fixed = starship_config_with_palette(Some(&text), "darky-rose");
        assert_eq!(
            fixed.matches("\npalette = ").count() + usize::from(fixed.starts_with("palette = ")),
            1
        );
        assert!(fixed.contains("palette = \"darky-rose\""));
        assert!(!fixed.contains("palette=\"darky-blue\""));
    }

    #[test]
    fn starship_path_check_requires_an_active_path_export() {
        let dir = temp_dir("starship-path-check");
        let rc = dir.join(".bashrc");
        fs::write(&rc, "echo \"$HOME/.local/bin\"\n").unwrap();
        assert!(ensure_starship_init(&rc, "bash").unwrap());
        let text = fs::read_to_string(&rc).unwrap();
        assert!(text.contains("export PATH=\"$HOME/.local/bin:$PATH\"  # Darky"));

        let zshrc = dir.join(".zshrc");
        fs::write(&zshrc, "export PATH=\"$PATH:$HOME/.local/bin\"\n").unwrap();
        assert!(ensure_starship_init(&zshrc, "zsh").unwrap());
        let text = fs::read_to_string(&zshrc).unwrap();
        assert!(!text.contains("export PATH=\"$HOME/.local/bin:$PATH\"  # Darky"));
        assert!(text.contains("starship init zsh"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn commented_starship_init_does_not_block_setup() {
        let dir = temp_dir("starship-commented");
        let rc = dir.join(".bashrc");
        fs::write(
            &rc,
            "# eval \"$(starship init bash)\"\n# export PATH=\"$HOME/.local/bin:$PATH\"\n",
        )
        .unwrap();
        assert!(ensure_starship_init(&rc, "bash").unwrap());
        let text = fs::read_to_string(&rc).unwrap();
        assert!(text.contains("eval \"$(starship init bash)\"  # Darky"));
        assert!(text.contains("export PATH=\"$HOME/.local/bin:$PATH\"  # Darky"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fastfetch_config_uses_compact_logo_and_no_wrap() {
        assert!(FASTFETCH_CONFIG.contains("\"type\": \"small\""));
        assert!(FASTFETCH_CONFIG.contains("\"disableLinewrap\": true"));
        assert!(FASTFETCH_CONFIG.contains("\"width\": 10"));
        assert!(FASTFETCH_CONFIG.contains("\"left\": 1"));
        assert!(FASTFETCH_CONFIG.contains("\"right\": 1"));
        assert!(FASTFETCH_CONFIG.contains("\"modules\""));
    }

    #[test]
    fn fastfetch_config_is_only_created_when_missing_or_empty() {
        assert_eq!(fastfetch_config_for(None), Some(FASTFETCH_CONFIG));
        assert_eq!(fastfetch_config_for(Some(" \n")), Some(FASTFETCH_CONFIG));
        assert_eq!(fastfetch_config_for(Some(FASTFETCH_CONFIG)), None);
        let custom = "{\"logo\": {\"type\": \"none\"}}\n";
        assert_eq!(fastfetch_config_for(Some(custom)), None);
    }
}
