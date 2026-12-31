//! Shared Android helper protocol: framed `DKY1` requests/responses and the
//! POSIX-like shell-word parser used by the guest helper client.
#![cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]

use std::path::Path;

pub const HELPER_MAGIC: &[u8; 4] = b"DKY1";
pub const HELPER_MAX_FRAME: usize = 1024 * 1024;
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const HELPER_PROGRESS_MAGIC: &[u8; 4] = b"DKYP";
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const HELPER_PROGRESS_MAX_LABEL: usize = 256;

/// Encode a helper request frame: `DKY1` + big-endian payload length + UTF-8
/// command. Mirrors `write_request` in `packaging/android-helper/darky.c`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn encode_request(command: &str) -> Vec<u8> {
    let bytes = command.as_bytes();
    let mut out = Vec::with_capacity(8 + bytes.len());
    out.extend_from_slice(HELPER_MAGIC);
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
    out
}

/// Decode one framed request from `data`. Returns `Ok(None)` when more bytes
/// are needed.
pub fn decode_request(data: &[u8]) -> Result<Option<(String, usize)>, String> {
    if data.len() < 8 {
        return Ok(None);
    }
    if &data[..4] != HELPER_MAGIC {
        return Err("invalid helper request magic".to_string());
    }
    let len = u32::from_be_bytes([data[4], data[5], data[6], data[7]]) as usize;
    if len > HELPER_MAX_FRAME {
        return Err("helper command too large".to_string());
    }
    let total = 8 + len;
    if data.len() < total {
        return Ok(None);
    }
    Ok(Some((
        String::from_utf8_lossy(&data[8..total]).into_owned(),
        total,
    )))
}

/// Encode a helper response frame: `DKY1` + exit code + stdout length +
/// stderr length + stdout bytes + stderr bytes. Mirrors `parse_response` in
/// `packaging/android-helper/darky.c`.
pub fn encode_response(code: i32, stdout: &str, stderr: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + stdout.len() + stderr.len());
    out.extend_from_slice(HELPER_MAGIC);
    out.extend_from_slice(&(code.clamp(0, 255) as u32).to_be_bytes());
    out.extend_from_slice(&(stdout.len() as u32).to_be_bytes());
    out.extend_from_slice(&(stderr.len() as u32).to_be_bytes());
    out.extend_from_slice(stdout.as_bytes());
    out.extend_from_slice(stderr.as_bytes());
    out
}

/// Encode a streamed progress frame sent before a command's final response:
/// `DKYP` + big-endian permille (0..=1000) + big-endian label length + label.
/// Mirrors the streaming parser in `packaging/android-helper/darky.c`.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn encode_progress(permille: u32, label: &str) -> Vec<u8> {
    let mut bytes = label.as_bytes();
    if bytes.len() > HELPER_PROGRESS_MAX_LABEL {
        let mut end = HELPER_PROGRESS_MAX_LABEL;
        while end > 0 && !label.is_char_boundary(end) {
            end -= 1;
        }
        bytes = &bytes[..end];
    }
    let mut out = Vec::with_capacity(12 + bytes.len());
    out.extend_from_slice(HELPER_PROGRESS_MAGIC);
    out.extend_from_slice(&permille.min(1000).to_be_bytes());
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
    out
}

/// Decode one framed helper response.
#[cfg_attr(not(test), allow(dead_code))]
pub fn decode_response(data: &[u8]) -> Result<(i32, String, String), String> {
    if data.len() < 16 {
        return Err("helper response too short".to_string());
    }
    if &data[..4] != HELPER_MAGIC {
        return Err("invalid helper response magic".to_string());
    }
    let code = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
    if code > 255 {
        return Err("invalid helper exit code".to_string());
    }
    let out_len = u32::from_be_bytes([data[8], data[9], data[10], data[11]]) as usize;
    let err_len = u32::from_be_bytes([data[12], data[13], data[14], data[15]]) as usize;
    let end = 16usize
        .checked_add(out_len)
        .and_then(|value| value.checked_add(err_len))
        .ok_or_else(|| "helper response length overflow".to_string())?;
    if data.len() < end {
        return Err("helper response truncated".to_string());
    }
    let stdout = String::from_utf8_lossy(&data[16..16 + out_len]).into_owned();
    let stderr = String::from_utf8_lossy(&data[16 + out_len..end]).into_owned();
    Ok((code as i32, stdout, stderr))
}

/// Parse POSIX-like shell words as sent by the guest helper client. Supports
/// single quotes, double quotes with `\$`/`\``/`\"`/`\\` escapes, backslash
/// escapes and `$'...'` ANSI-C quoting.
pub fn parse_shell_words(input: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            c if c.is_whitespace() => {
                if in_token {
                    args.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            '\'' => {
                in_token = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => current.push(c),
                        None => return Err("unterminated single quote".to_string()),
                    }
                }
            }
            '"' => {
                in_token = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('$' | '`' | '"' | '\\')) => current.push(c),
                            Some('\n') => {}
                            Some(c) => {
                                current.push('\\');
                                current.push(c);
                            }
                            None => return Err("unterminated escape in double quote".to_string()),
                        },
                        Some(c) => current.push(c),
                        None => return Err("unterminated double quote".to_string()),
                    }
                }
            }
            '\\' => {
                in_token = true;
                match chars.next() {
                    Some('\n') => {}
                    Some(c) => current.push(c),
                    None => return Err("trailing escape".to_string()),
                }
            }
            '$' if chars.peek() == Some(&'\'') => {
                chars.next();
                in_token = true;
                let mut bytes: Vec<u8> = Vec::new();
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some('\\') => match chars.next() {
                            Some('n') => bytes.push(b'\n'),
                            Some('r') => bytes.push(b'\r'),
                            Some('t') => bytes.push(b'\t'),
                            Some('a') => bytes.push(0x07),
                            Some('b') => bytes.push(0x08),
                            Some('f') => bytes.push(0x0c),
                            Some('v') => bytes.push(0x0b),
                            Some('e') | Some('E') => bytes.push(0x1b),
                            Some('\\') => bytes.push(b'\\'),
                            Some('\'') => bytes.push(b'\''),
                            Some('"') => bytes.push(b'"'),
                            Some('?') => bytes.push(b'?'),
                            Some('x') => {
                                let mut value = 0u8;
                                let mut digits = 0;
                                while digits < 2 {
                                    if let Some(c) = chars.peek().copied() {
                                        if let Some(d) = c.to_digit(16) {
                                            value = value << 4 | d as u8;
                                            chars.next();
                                            digits += 1;
                                            continue;
                                        }
                                    }
                                    break;
                                }
                                if digits > 0 {
                                    bytes.push(value);
                                } else {
                                    // Bash keeps a bare `\x` without digits.
                                    bytes.extend_from_slice(b"\\x");
                                }
                            }
                            Some(c) if ('0'..='7').contains(&c) => {
                                let mut value = c.to_digit(8).unwrap_or(0) as u8;
                                for _ in 0..2 {
                                    if let Some(next) = chars.peek().copied() {
                                        if let Some(d) = next.to_digit(8) {
                                            value = (value << 3) | d as u8;
                                            chars.next();
                                            continue;
                                        }
                                    }
                                    break;
                                }
                                bytes.push(value);
                            }
                            Some(esc @ ('u' | 'U')) => {
                                // `\uHHHH` / `\UHHHHHHHH` produce a Unicode scalar.
                                let max = if esc == 'u' { 4 } else { 8 };
                                let mut value = 0u32;
                                let mut digits = 0;
                                while digits < max {
                                    if let Some(c) = chars.peek().copied() {
                                        if let Some(d) = c.to_digit(16) {
                                            value = value << 4 | d;
                                            chars.next();
                                            digits += 1;
                                            continue;
                                        }
                                    }
                                    break;
                                }
                                if digits > 0 {
                                    let ch = char::from_u32(value).unwrap_or('\u{FFFD}');
                                    let mut buf = [0u8; 4];
                                    bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                                } else {
                                    bytes.push(b'\\');
                                    bytes.push(esc as u8);
                                }
                            }
                            Some(c) => {
                                bytes.push(b'\\');
                                let mut buf = [0u8; 4];
                                bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                            }
                            None => return Err("unterminated ANSI-C quote".to_string()),
                        },
                        Some(c) => {
                            let mut buf = [0u8; 4];
                            bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                        }
                        None => return Err("unterminated ANSI-C quote".to_string()),
                    }
                }
                let decoded = String::from_utf8(bytes)
                    .map_err(|_| "invalid UTF-8 in ANSI-C quote".to_string())?;
                current.push_str(&decoded);
            }
            c => {
                in_token = true;
                current.push(c);
            }
        }
    }
    if in_token {
        args.push(current);
    }
    Ok(args)
}

/// Whether `clipboard-get` from the guest helper may read the Android
/// clipboard. Reads require both the explicit OSC 52 `on` policy and a
/// foregrounded app; `off`/`ask` and background states fail closed.
pub fn helper_clipboard_read_allowed(policy: &str, foreground: bool) -> bool {
    foreground && policy == "on"
}

/// Sensitive helper commands that open UI, request permissions, or hand data
/// to another app. These require Darky to be in the foreground so a
/// background guest process cannot silently trigger user-facing actions.
pub fn helper_requires_foreground(command: &str) -> bool {
    matches!(
        command,
        "open-url"
            | "setup-storage"
            | "share"
            | "pick-file"
            | "storage-get"
            | "dialog"
            | "rc-intent-enable"
            | "rc-intent-disable"
            | "display"
            | "xwayland"
    )
}

/// Fixed-window rate limiter used for guest-requested UI operations.
/// Returns `Some(now)` when the operation is allowed and `None` when it is
/// still inside the cooldown window.
pub fn rate_limit_next(
    last_ms: Option<u64>,
    now_ms: u64,
    min_interval_ms: u64,
) -> Option<u64> {
    match last_ms {
        Some(last) if now_ms.saturating_sub(last) < min_interval_ms => None,
        _ => Some(now_ms),
    }
}

/// Return the package list for an on-demand guest pack installed with
/// `darky install-pack <name>`. The lists live in `packaging/packs/<name>.txt`
/// so the Android app and the Debian rootfs builder share one source of truth.
pub fn pack_packages(name: &str) -> Option<Vec<&'static str>> {
    let text = match name.trim() {
        "dev" => include_str!("../../../packaging/packs/dev.txt"),
        "agents" => include_str!("../../../packaging/packs/agents.txt"),
        "gui" => include_str!("../../../packaging/packs/gui.txt"),
        _ => return None,
    };
    Some(
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect(),
    )
}

/// Sanitize a shared file name so it cannot escape `cacheDir/shared/`.
pub fn safe_share_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('.').trim();
    if cleaned.is_empty() {
        "file".to_string()
    } else {
        cleaned.to_string()
    }
}

/// Expand a guest-side `~`/`~/...` path to `/root` (the guest runs as root).
pub fn expand_guest_path(path: &str) -> String {
    if path == "~" {
        "/root".to_string()
    } else if let Some(rest) = path.strip_prefix("~/") {
        format!("/root/{rest}")
    } else {
        path.to_string()
    }
}

pub fn safe_share_file_name(path: &Path) -> String {
    let raw = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    safe_share_name(raw)
}

pub struct NotificationArgs {
    pub id: Option<String>,
    pub urgency: u8,
    pub title: String,
    pub body: String,
}

fn parse_urgency(value: &str) -> Result<u8, String> {
    match value.to_ascii_lowercase().as_str() {
        "low" | "min" | "0" => Ok(0),
        "default" | "normal" | "1" => Ok(1),
        "high" | "urgent" | "2" => Ok(2),
        other => Err(format!("invalid urgency: {other}")),
    }
}

/// Parse `[--id ID] [--urgency low|default|high] <title> [body...]`.
pub fn parse_notification_args(args: &[String]) -> Result<NotificationArgs, String> {
    let mut id = None;
    let mut urgency = 1u8;
    let mut positional = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--id" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--id needs a value".to_string());
            };
            if value.trim().is_empty() {
                return Err("--id needs a value".to_string());
            }
            id = Some(value.clone());
        } else if let Some(value) = arg.strip_prefix("--id=") {
            if value.trim().is_empty() {
                return Err("--id needs a value".to_string());
            }
            id = Some(value.to_string());
        } else if arg == "--urgency" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--urgency needs low, default or high".to_string());
            };
            urgency = parse_urgency(value)?;
        } else if let Some(value) = arg.strip_prefix("--urgency=") {
            urgency = parse_urgency(value)?;
        } else if arg == "--" {
            positional.extend(args[index + 1..].iter().cloned());
            break;
        } else {
            positional.push(arg.clone());
        }
        index += 1;
    }
    let Some(title) = positional.first().cloned() else {
        return Err("missing title".to_string());
    };
    let body = positional[1..].join(" ");
    Ok(NotificationArgs {
        id,
        urgency,
        title,
        body,
    })
}

pub struct DialogArgs {
    pub title: String,
    pub message: String,
}

/// Parse `[--title TITLE] <message...>`.
pub fn parse_dialog_args(args: &[String]) -> Result<DialogArgs, String> {
    let mut title = None;
    let mut positional = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--title" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("--title needs a value".to_string());
            };
            title = Some(value.clone());
        } else if let Some(value) = arg.strip_prefix("--title=") {
            title = Some(value.to_string());
        } else {
            positional.push(arg.clone());
        }
        index += 1;
    }
    let message = positional.join(" ");
    if message.trim().is_empty() {
        return Err("missing message".to_string());
    }
    Ok(DialogArgs {
        title: title
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "Darky".to_string()),
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framing_requests_and_responses_roundtrip() {
        let command = "share \"/sdcard/My Files/report (1).txt\"";
        let request = encode_request(command);
        assert_eq!(&request[..4], b"DKY1");
        assert_eq!(
            decode_request(&request).unwrap(),
            Some((command.to_string(), request.len()))
        );
        // Truncated frames ask for more data; bad magic and oversized frames fail.
        assert_eq!(decode_request(&request[..4]).unwrap(), None);
        assert_eq!(decode_request(&request[..10]).unwrap(), None);
        assert!(decode_request(b"NOPE\x00\x00\x00\x00").is_err());
        let mut huge = request.clone();
        huge[4..8].copy_from_slice(&((HELPER_MAX_FRAME as u32) + 1).to_be_bytes());
        assert!(decode_request(&huge).is_err());

        let pick_request = encode_request("pick-file");
        assert_eq!(
            decode_request(&pick_request).unwrap(),
            Some(("pick-file".to_string(), pick_request.len()))
        );
        let response = encode_response(7, "picked\n", "error message\n");
        assert_eq!(
            decode_response(&response).unwrap(),
            (7, "picked\n".to_string(), "error message\n".to_string())
        );
        let picked = encode_response(0, "/tmp/picked/My Report.txt\n", "");
        assert_eq!(
            decode_response(&picked).unwrap(),
            (0, "/tmp/picked/My Report.txt\n".to_string(), String::new())
        );
        assert!(decode_response(&response[..10]).is_err());
        let mut bad_code = response.clone();
        bad_code[4..8].copy_from_slice(&256u32.to_be_bytes());
        assert!(decode_response(&bad_code).is_err());
    }

    #[test]
    fn shell_words_parse_helper_quoting_and_escapes() {
        let words = parse_shell_words(
            "\"share\" \"/sdcard/a \\\"quoted\\\" \\$file.txt\" 'single quoted' plain\\ word",
        )
        .unwrap();
        assert_eq!(
            words,
            vec![
                "share",
                "/sdcard/a \"quoted\" $file.txt",
                "single quoted",
                "plain word"
            ]
        );
        assert_eq!(
            parse_shell_words("rc send-text $'line\\necho\\ta'").unwrap(),
            vec!["rc", "send-text", "line\necho\ta"]
        );
        assert_eq!(
            parse_shell_words("$'caf\\xc3\\xa9 \\303\\251 \\u00e9'").unwrap(),
            vec!["café é é"]
        );
        assert!(parse_shell_words("$'\\xff'").is_err());
        assert!(parse_shell_words("\"unterminated").is_err());
        assert!(parse_shell_words("'unterminated").is_err());
    }

    #[test]
    fn dev_pack_lists_expected_tools_and_rejects_unknown_packs() {
        let dev = pack_packages("dev").unwrap();
        for tool in [
            "bat",
            "fzf",
            "ripgrep",
            "zsh",
            "fastfetch",
            "starship",
            "tmux",
            "mosh",
        ] {
            assert!(dev.contains(&tool), "dev pack missing {tool}");
        }
        assert!(!dev.contains(&"bash"));
        let agents = pack_packages("agents").unwrap();
        for tool in [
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
            assert!(agents.contains(&tool), "agents pack missing {tool}");
        }
        assert!(agents.iter().all(|tool| !tool.starts_with('#')));
        let gui = pack_packages("gui").unwrap();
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
        assert!(gui.iter().all(|tool| !tool.starts_with('#')));
        assert!(pack_packages("nope").is_none());
        assert!(pack_packages("dev ").is_some());
        assert!(pack_packages("agents ").is_some());
        assert!(pack_packages("gui ").is_some());
    }

    #[test]
    fn share_names_and_guest_paths_are_sanitized() {
        assert_eq!(safe_share_name("report 2026.txt"), "report 2026.txt");
        assert_eq!(safe_share_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_share_name(".."), "file");
        assert_eq!(
            safe_share_file_name(Path::new("/tmp/report:final?.pdf")),
            "report_final_.pdf"
        );
        assert_eq!(expand_guest_path("~/notes.txt"), "/root/notes.txt");
        assert_eq!(expand_guest_path("~"), "/root");
        assert_eq!(expand_guest_path("/sdcard/a"), "/sdcard/a");
    }

    #[test]
    fn notification_and_dialog_options_parse_and_validate() {
        let args: Vec<String> = [
            "--id",
            "job-1",
            "--urgency",
            "high",
            "Build",
            "finished",
            "ok",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        let parsed = parse_notification_args(&args).unwrap();
        assert_eq!(parsed.id.as_deref(), Some("job-1"));
        assert_eq!(parsed.urgency, 2);
        assert_eq!(parsed.title, "Build");
        assert_eq!(parsed.body, "finished ok");

        let args: Vec<String> = ["--id=abc", "--urgency=low", "Title"]
            .into_iter()
            .map(str::to_string)
            .collect();
        let parsed = parse_notification_args(&args).unwrap();
        assert_eq!(parsed.id.as_deref(), Some("abc"));
        assert_eq!(parsed.urgency, 0);
        assert_eq!(parsed.body, "");
        assert!(parse_notification_args(&[]).is_err());
        assert!(parse_notification_args(&["--id".into()]).is_err());
        assert!(parse_notification_args(&["--urgency".into(), "huge".into(), "T".into()]).is_err());

        let args: Vec<String> = ["--title", "Notice", "hello", "world"]
            .into_iter()
            .map(str::to_string)
            .collect();
        let parsed = parse_dialog_args(&args).unwrap();
        assert_eq!(parsed.title, "Notice");
        assert_eq!(parsed.message, "hello world");
        let args: Vec<String> = vec!["hello".to_string()];
        assert_eq!(parse_dialog_args(&args).unwrap().title, "Darky");
        assert!(parse_dialog_args(&["--title".into()]).is_err());
        assert!(parse_dialog_args(&["--title".into(), "T".into()]).is_err());
    }
}
