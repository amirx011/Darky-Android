//! Shared Android helper protocol: framed `DKY1` requests/responses and the
//! POSIX-like shell-word parser used by the guest helper client.
#![cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]

use std::path::Path;

pub const HELPER_MAGIC: &[u8; 4] = b"DKY1";
pub const HELPER_MAX_FRAME: usize = 1024 * 1024;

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
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some('\\') => match chars.next() {
                            Some('n') => current.push('\n'),
                            Some('r') => current.push('\r'),
                            Some('t') => current.push('\t'),
                            Some('a') => current.push('\x07'),
                            Some('b') => current.push('\x08'),
                            Some('f') => current.push('\x0c'),
                            Some('v') => current.push('\x0b'),
                            Some('e') | Some('E') => current.push('\x1b'),
                            Some('\\') => current.push('\\'),
                            Some('\'') => current.push('\''),
                            Some('"') => current.push('"'),
                            Some('?') => current.push('?'),
                            Some('x') => {
                                let mut hex = String::new();
                                for _ in 0..2 {
                                    if let Some(c) = chars.peek().copied() {
                                        if c.is_ascii_hexdigit() {
                                            hex.push(c);
                                            chars.next();
                                        } else {
                                            break;
                                        }
                                    }
                                }
                                if let Ok(value) = u8::from_str_radix(&hex, 16) {
                                    current.push(value as char);
                                }
                            }
                            Some(c) if ('0'..='7').contains(&c) => {
                                let mut oct = String::from(c);
                                for _ in 0..2 {
                                    if let Some(c) = chars.peek().copied() {
                                        if ('0'..='7').contains(&c) {
                                            oct.push(c);
                                            chars.next();
                                        } else {
                                            break;
                                        }
                                    }
                                }
                                if let Ok(value) = u8::from_str_radix(&oct, 8) {
                                    current.push(value as char);
                                }
                            }
                            Some(c) => current.push(c),
                            None => return Err("unterminated ANSI-C quote".to_string()),
                        },
                        Some(c) => current.push(c),
                        None => return Err("unterminated ANSI-C quote".to_string()),
                    }
                }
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

/// Sanitize a shared file name so it cannot escape `cacheDir/shared/`.
pub fn safe_share_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            {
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
        assert!(parse_shell_words("\"unterminated").is_err());
        assert!(parse_shell_words("'unterminated").is_err());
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
}
