
/// Quote a dropped path for the shell, using ANSI-C `$'...'` quoting when
/// control characters are present so raw Ctrl/ESC/CR bytes can never reach
/// the PTY.
pub(crate) fn shell_quote_path(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    if text.chars().any(|c| c.is_control()) {
        let mut out = String::from("$'");
        for ch in text.chars() {
            match ch {
                '\'' => out.push_str("\\'"),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c.is_control() => {
                    let mut buf = [0u8; 4];
                    for b in c.encode_utf8(&mut buf).as_bytes() {
                        out.push_str(&format!("\\x{b:02x}"));
                    }
                }
                c => out.push(c),
            }
        }
        out.push('\'');
        return out;
    }
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Decode a `file://` URI (or a plain filesystem path) into a local path.
pub(crate) fn file_uri_to_path(uri: &str) -> Option<String> {
    let uri = uri.trim();
    if uri.is_empty() {
        return None;
    }
    let raw = if let Some(rest) = uri.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        if !rest.starts_with('/') {
            return None;
        }
        rest
    } else if uri.starts_with('/') || uri.starts_with("./") || uri.starts_with("../") {
        uri
    } else {
        return None;
    };
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(value) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    let path = String::from_utf8(out).ok()?;
    (!path.is_empty()).then_some(path)
}

pub(crate) fn looks_like_drop_path(line: &str) -> bool {
    let line = line.trim();
    if line.is_empty() || line.contains('\0') {
        return false;
    }
    (line.starts_with('/') || line.starts_with("./") || line.starts_with("../"))
        && std::path::Path::new(line).exists()
}

/// Multi-line or destructive text pasted while bracketed paste is off needs
/// explicit confirmation before it is sent to the shell.
pub(crate) fn is_unsafe_paste(text: &str, bracketed: bool) -> bool {
    if bracketed {
        return false;
    }
    if text.contains('\n') || text.contains('\r') {
        return true;
    }
    let lower = text.to_ascii_lowercase();
    // Split shell separators into their own tokens so `;sudo` and `x|sh`
    // cannot hide dangerous commands from the token checks below.
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in lower.chars() {
        if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else if matches!(ch, ';' | '|' | '&' | '(' | ')' | '`' | '<' | '>') {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            tokens.push(ch.to_string());
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    let normalized: Vec<&str> = tokens
        .iter()
        .map(|token| token.rsplit('/').next().unwrap_or(token))
        .collect();
    let padded = format!(" {} ", normalized.join(" "));
    const DANGEROUS: &[&str] = &[
        " sudo ",
        " doas ",
        " pkexec ",
        " rm -rf ",
        " rm -fr ",
        " rm -r -f ",
        " shutdown ",
        " reboot ",
        " mkfs",
        " dd if=",
        " chmod -r 777 ",
        ":(){",
    ];
    let compact = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    if DANGEROUS
        .iter()
        .any(|pattern| padded.contains(pattern) || compact.contains(pattern))
    {
        return true;
    }
    // Piping downloaded or generated content straight into a shell.
    tokens.windows(2).any(|pair| {
        pair[0] == "|"
            && matches!(
                pair[1].rsplit('/').next().unwrap_or(""),
                "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish"
            )
    })
}

/// Find plain URLs in a logical line and return byte ranges.
pub(crate) fn find_urls(text: &str) -> Vec<(usize, usize, String)> {
    const PREFIXES: [&str; 5] = ["https://", "http://", "file://", "mailto:", "www."];
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < text.len() {
        let Some((start, prefix)) = PREFIXES
            .iter()
            .filter_map(|prefix| text[index..].find(prefix).map(|rel| (index + rel, *prefix)))
            .min_by_key(|(start, _)| *start)
        else {
            break;
        };
        let mut end = text.len();
        for (offset, ch) in text[start..].char_indices() {
            if offset == 0 {
                continue;
            }
            if ch.is_whitespace() || ch.is_control() || matches!(ch, '<' | '>' | '"' | '\'' | '`') {
                end = start + offset;
                break;
            }
        }
        loop {
            let candidate = &text[start..end];
            let last = candidate.chars().next_back().unwrap_or(' ');
            let unbalanced = match last {
                ')' => candidate.matches(')').count() > candidate.matches('(').count(),
                ']' => candidate.matches(']').count() > candidate.matches('[').count(),
                '}' => candidate.matches('}').count() > candidate.matches('{').count(),
                _ => false,
            };
            if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') || unbalanced {
                end -= last.len_utf8();
            } else {
                break;
            }
        }
        let candidate = &text[start..end];
        let valid = match prefix {
            "www." => candidate.len() > 4,
            "mailto:" => candidate.len() > 7,
            _ => candidate.len() > prefix.len() + 1,
        };
        if valid {
            let url = if prefix == "www." {
                format!("https://{candidate}")
            } else {
                candidate.to_string()
            };
            out.push((start, end, url));
        }
        index = end.max(start + 1);
    }
    out
}

/// True when the trimmed text is exactly one plain URL recognised by the
/// link detector (used for the selection "Open URL" action).
pub(crate) fn looks_like_url(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    find_urls(trimmed)
        .iter()
        .any(|(start, end, _)| *start == 0 && *end == trimmed.len())
}

/// Normalize clipboard text before sending it to the shell. Control characters
/// other than CR/TAB are dropped so an embedded `ESC[201~` cannot terminate
/// bracketed paste and turn the remainder into typed input.
pub(crate) fn normalize_paste(text: &str) -> String {
    text.replace("\r\n", "\r")
        .replace('\n', "\r")
        .chars()
        .filter(|&c| c == '\r' || c == '\t' || !c.is_control())
        .collect()
}
