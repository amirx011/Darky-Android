//! Kitty-style hints: scan the visible terminal for actionable text and
//! assign home-row labels so keyboard and touch users can jump to them.

use darky_term::Terminal;
use regex::Regex;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HintKind {
    Url,
    Hyperlink,
    Path,
    Hash,
    Ipv4,
    Ipv6,
    Line,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HintMatch {
    pub label: String,
    pub kind: HintKind,
    /// Viewport coordinates (top row of the match, column range on that row).
    pub start_row: usize,
    pub start_col: usize,
    pub end_row: usize,
    pub end_col: usize,
    /// Absolute history rows used for selection and scrolling.
    pub abs_start: usize,
    pub abs_end: usize,
    /// Target text (URL, path, hyperlink URI, hash, IP, or line text).
    pub value: String,
}

impl HintMatch {
    /// Build a linear selection covering the hint's cell range.
    pub fn selection(&self) -> crate::Selection {
        use crate::SelectionMode;
        let mut end_col = self.end_col.saturating_sub(1);
        if self.abs_start == self.abs_end {
            end_col = end_col.max(self.start_col);
        }
        crate::Selection {
            anchor: (self.abs_start, self.start_col),
            head: (self.abs_end, end_col),
            mode: SelectionMode::Linear,
        }
    }
}

/// Home-row label alphabet used by Kitty hints.
pub const LABEL_ALPHABET: &[char] = &[
    'a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l', ';', 'q', 'w', 'e', 'r', 't', 'y', 'u', 'i', 'o',
    'p', 'z', 'x', 'c', 'v', 'b', 'n', 'm', ',', '.', '/',
];

pub fn hint_labels(count: usize) -> Vec<String> {
    let base = LABEL_ALPHABET.len();
    let mut width = 1usize;
    let mut capacity = base;
    while capacity < count {
        capacity = capacity.saturating_mul(base);
        width += 1;
    }
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let mut digits = vec![' '; width];
        let mut n = index;
        for slot in digits.iter_mut().rev() {
            *slot = LABEL_ALPHABET[n % base];
            n /= base;
        }
        out.push(digits.into_iter().collect());
    }
    out
}

fn url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)(?:https?|ftp|file)://[^\s<>"'`]+|www\.[^\s<>"'`]+"#).unwrap()
    })
}

fn path_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?:^|[\s(\[{'\"`])((?:~/|~|\./|\.\./|/)[A-Za-z0-9._~+@%-]+(?:/[A-Za-z0-9._~+@%-]+)*)"#)
            .unwrap()
    })
}

fn hash_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b(?:[0-9a-fA-F]{64}|[0-9a-fA-F]{40})\b").unwrap())
}

fn ipv4_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b(?:\d{1,3}\.){3}\d{1,3}\b").unwrap())
}

/// Locate standalone IPv6 literals, validated by the standard parser so values
/// like `::1` and `fe80::` match while times such as `12:34:56` do not.
fn find_ipv6_spans(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let is_candidate = |b: u8| b.is_ascii_hexdigit() || b == b':' || b == b'.';
    let boundary_ok = |start: usize, end: usize| {
        if text[..start]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
        {
            return false;
        }
        let mut after = text[end..].chars();
        match after.next() {
            Some(c) if c.is_ascii_alphanumeric() || c == '_' || c == ':' => return false,
            Some('.')
                if after
                    .next()
                    .is_some_and(|n| n.is_ascii_alphanumeric() || n == '_' || n == ':') =>
            {
                return false
            }
            _ => {}
        }
        true
    };
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if !(bytes[i].is_ascii_hexdigit() || bytes[i] == b':') {
            i += 1;
            continue;
        }
        let start = i;
        let mut end = i;
        while end < bytes.len() && is_candidate(bytes[end]) {
            end += 1;
        }
        let mut trimmed_end = end;
        while trimmed_end > start && bytes[trimmed_end - 1] == b'.' {
            trimmed_end -= 1;
        }
        let candidate = &text[start..trimmed_end];
        if candidate.contains(':')
            && candidate.parse::<std::net::Ipv6Addr>().is_ok()
            && boundary_ok(start, trimmed_end)
        {
            spans.push((start, trimmed_end));
        }
        i = end;
    }
    spans
}

fn trim_url_span(text: &str, start: usize, mut end: usize) -> usize {
    loop {
        if end <= start {
            return end;
        }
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
            return end;
        }
    }
}

struct LogicalLine {
    text: String,
    /// One entry per char in `text`: (viewport row, column).
    owners: Vec<(usize, usize)>,
    rows: Vec<usize>,
}

fn collect_logical_lines(term: &Terminal) -> Vec<LogicalLine> {
    let scroll = term.scroll_offset;
    let mut out = Vec::new();
    let mut current: Option<LogicalLine> = None;
    for row in 0..term.rows {
        let Some(line) = term.view_line(row, scroll) else {
            break;
        };
        let entry = current.get_or_insert_with(|| LogicalLine {
            text: String::new(),
            owners: Vec::new(),
            rows: Vec::new(),
        });
        entry.rows.push(row);
        for (col, cell) in line.cells.iter().enumerate() {
            if cell.is_spacer() {
                continue;
            }
            let before = entry.text.len();
            entry.text.push(cell.ch);
            if let Some(extra) = &cell.extra {
                entry.text.push_str(extra);
            }
            let added = entry.text[before..].chars().count();
            for _ in 0..added {
                entry.owners.push((row, col));
            }
        }
        if !line.wrapped {
            out.push(current.take().unwrap());
        }
    }
    if let Some(last) = current {
        out.push(last);
    }
    out
}

fn span_to_hint(
    term: &Terminal,
    logical: &LogicalLine,
    start: usize,
    end: usize,
    kind: HintKind,
    value: String,
) -> Option<HintMatch> {
    if end <= start {
        return None;
    }
    let start_char = logical.text[..start].chars().count();
    let end_char = logical.text[..end].chars().count().saturating_sub(1);
    let &(start_row, start_col) = logical.owners.get(start_char)?;
    let &(end_row, mut end_col) = logical.owners.get(end_char)?;
    // An exclusive end column is easier to render; clamp to the line width + 1.
    end_col = end_col.saturating_add(1);
    let abs_start = term.absolute_row(start_row);
    let abs_end = term.absolute_row(end_row);
    Some(HintMatch {
        label: String::new(),
        kind,
        start_row,
        start_col,
        end_row,
        end_col,
        abs_start,
        abs_end,
        value,
    })
}

/// Scan the visible viewport for URLs, OSC 8 hyperlinks, paths, hashes, IPs and
/// non-empty lines. Matches are ordered top-left to bottom-right and labelled.
pub fn scan_viewport(term: &Terminal) -> Vec<HintMatch> {
    let mut found: Vec<HintMatch> = Vec::new();
    let lines = collect_logical_lines(term);

    // OSC 8 hyperlinks: contiguous cells sharing a link id, merged across
    // soft-wrapped rows so a wrapped link stays one hint.
    let scroll = term.scroll_offset;
    let mut last_segment_on_row: Option<(usize, u32)> = None;
    for row in 0..term.rows {
        let Some(line) = term.view_line(row, scroll) else {
            break;
        };
        let mut segments: Vec<(usize, usize, u32, String)> = Vec::new();
        let mut col = 0usize;
        while col < line.cells.len() {
            if line.cells[col].is_spacer() {
                col += 1;
                continue;
            }
            let Some(id) = line.cells[col].hyperlink else {
                col += 1;
                continue;
            };
            let start = col;
            while col < line.cells.len() && line.cells[col].hyperlink == Some(id) {
                col += 1;
            }
            if let Some(uri) = term.hyperlinks.get(&id) {
                segments.push((start, col, id, uri.clone()));
            }
        }
        let next_last = segments.last().map(|(_, _, id, _)| (row, *id));
        for (index, (start, end, id, uri)) in segments.into_iter().enumerate() {
            let abs = term.absolute_row(row);
            let continues = index == 0
                && start == 0
                && last_segment_on_row.is_some_and(|(prev_row, prev_id)| {
                    prev_row + 1 == row
                        && prev_id == id
                        && term
                            .view_line(prev_row, scroll)
                            .is_some_and(|prev| prev.wrapped)
                });
            if continues {
                if let Some(hint) = found.last_mut() {
                    if hint.kind == HintKind::Hyperlink {
                        hint.end_row = row;
                        hint.end_col = end;
                        hint.abs_end = abs;
                        continue;
                    }
                }
            }
            found.push(HintMatch {
                label: String::new(),
                kind: HintKind::Hyperlink,
                start_row: row,
                start_col: start,
                end_row: row,
                end_col: end,
                abs_start: abs,
                abs_end: abs,
                value: uri,
            });
        }
        last_segment_on_row = next_last;
    }

    for logical in &lines {
        let text = &logical.text;
        let mut special: Vec<(usize, usize, HintKind, String)> = Vec::new();
        for m in url_regex().find_iter(text) {
            let end = trim_url_span(text, m.start(), m.end());
            let raw = &text[m.start()..end];
            let value = if raw.to_ascii_lowercase().starts_with("www.") {
                format!("https://{raw}")
            } else {
                raw.to_string()
            };
            special.push((m.start(), end, HintKind::Url, value));
        }
        for m in hash_regex().find_iter(text) {
            special.push((m.start(), m.end(), HintKind::Hash, m.as_str().to_string()));
        }
        for m in ipv4_regex().find_iter(text) {
            let valid = m.as_str().split('.').all(|part| part.parse::<u8>().is_ok());
            if valid {
                special.push((m.start(), m.end(), HintKind::Ipv4, m.as_str().to_string()));
            }
        }
        for (start, end) in find_ipv6_spans(text) {
            special.push((start, end, HintKind::Ipv6, text[start..end].to_string()));
        }
        for caps in path_regex().captures_iter(text) {
            let Some(m) = caps.get(1) else { continue };
            let overlaps = special
                .iter()
                .any(|(s, e, kind, _)| *kind == HintKind::Url && m.start() < *e && m.end() > *s);
            if !overlaps {
                special.push((m.start(), m.end(), HintKind::Path, m.as_str().to_string()));
            }
        }
        // De-duplicate overlapping spans, preferring earlier/actionable kinds.
        special.sort_by_key(|(start, end, kind, _)| (*start, *end, kind_priority(*kind)));
        let mut accepted: Vec<(usize, usize, HintKind, String)> = Vec::new();
        for item in special {
            if accepted
                .iter()
                .any(|(s, e, _, _)| item.0 < *e && item.1 > *s)
            {
                continue;
            }
            accepted.push(item);
        }
        for (start, end, kind, value) in accepted {
            if let Some(hint) = span_to_hint(term, logical, start, end, kind, value) {
                found.push(hint);
            }
        }
        // Non-empty line fallback when the line has no actionable tokens.
        let has_special = found
            .iter()
            .any(|hint| logical.rows.contains(&hint.start_row) && hint.kind != HintKind::Line);
        if !has_special {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                let start = text.len() - text.trim_start().len();
                let end = start + trimmed.len();
                if let Some(hint) = span_to_hint(
                    term,
                    logical,
                    start,
                    end,
                    HintKind::Line,
                    trimmed.to_string(),
                ) {
                    found.push(hint);
                }
            }
        }
    }

    found.sort_by_key(|hint| (hint.start_row, hint.start_col, kind_priority(hint.kind)));
    found.dedup_by(|a, b| {
        a.start_row == b.start_row && a.start_col == b.start_col && a.kind == b.kind
    });
    let labels = hint_labels(found.len());
    for (hint, label) in found.iter_mut().zip(labels) {
        hint.label = label;
    }
    found
}

fn kind_priority(kind: HintKind) -> u8 {
    match kind {
        HintKind::Hyperlink => 0,
        HintKind::Url => 1,
        HintKind::Hash => 2,
        HintKind::Ipv4 => 3,
        HintKind::Ipv6 => 4,
        HintKind::Path => 5,
        HintKind::Line => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_prefix_free_at_every_alphabet_size() {
        let singles = hint_labels(30);
        assert_eq!(&singles[..4], &["a", "s", "d", "f"]);
        assert_eq!(singles[29], "/");

        let labels = hint_labels(32);
        assert_eq!(labels[0], "aa");
        assert_eq!(labels[29], "a/");
        assert_eq!(labels[30], "sa");
        assert_eq!(labels[31], "ss");
        for count in [30, 31, 32, 900, 901] {
            let labels = hint_labels(count);
            assert_eq!(labels.len(), count);
            for (i, label) in labels.iter().enumerate() {
                assert!(
                    labels
                        .iter()
                        .enumerate()
                        .all(|(j, other)| i == j || !other.starts_with(label.as_str())),
                    "label {label:?} prefixes another in {count}-label set"
                );
            }
        }
    }

    #[test]
    fn scans_url_path_hash_and_ip() {
        let mut term = Terminal::new(100, 5, 100);
        term.feed(
            b"visit https://example.com/a?b=1 and /usr/local/bin/tool\r\n\
              sha1 da39a3ee5e6b4b0d3255bfef95601890afd80709\r\n\
              sha256 e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\r\n\
              host 127.0.0.1 and 2001:db8::1\r\n",
        );
        let hints = scan_viewport(&term);
        let url = hints.iter().find(|h| h.kind == HintKind::Url).unwrap();
        assert_eq!(url.value, "https://example.com/a?b=1");
        assert_eq!(url.label, "a");
        let path = hints.iter().find(|h| h.kind == HintKind::Path).unwrap();
        assert_eq!(path.value, "/usr/local/bin/tool");
        let hashes: Vec<_> = hints.iter().filter(|h| h.kind == HintKind::Hash).collect();
        assert_eq!(hashes.len(), 2);
        assert!(hints
            .iter()
            .any(|h| h.kind == HintKind::Ipv4 && h.value == "127.0.0.1"));
        assert!(hints
            .iter()
            .any(|h| h.kind == HintKind::Ipv6 && h.value == "2001:db8::1"));
        assert!(hints.iter().all(|h| h.label != "\0"));
    }

    #[test]
    fn scans_soft_wrapped_urls_and_osc8_hyperlinks() {
        let mut term = Terminal::new(16, 4, 100);
        term.feed(b"https://example.com/very/long/path\r\n");
        let wrapped = scan_viewport(&term);
        let url = wrapped.iter().find(|h| h.kind == HintKind::Url).unwrap();
        assert!(url.end_row > url.start_row);
        assert_eq!(url.value, "https://example.com/very/long/path");

        let mut term2 = Terminal::new(40, 3, 100);
        term2.feed(b"\x1b]8;;https://kitty.dev\x1b\\click here\x1b]8;;\x1b\\\r\n");
        let hints = scan_viewport(&term2);
        let link = hints
            .iter()
            .find(|h| h.kind == HintKind::Hyperlink)
            .unwrap();
        assert_eq!(link.value, "https://kitty.dev");
        assert_eq!(link.start_col, 0);
        assert_eq!(link.end_col, 10);
        assert_eq!(
            link.selection(),
            crate::Selection {
                anchor: (link.abs_start, 0),
                head: (link.abs_end, 9),
                mode: crate::SelectionMode::Linear,
            }
        );
    }

    #[test]
    fn ipv6_hints_validate_literals_and_reject_times() {
        let mut term = Terminal::new(80, 4, 100);
        term.feed(
            b"loopback ::1 link-local fe80:: and 2001:db8::1\r\n\
              clock 12:34:56 word foo::bar\r\n",
        );
        let hints = scan_viewport(&term);
        let values: Vec<_> = hints
            .iter()
            .filter(|h| h.kind == HintKind::Ipv6)
            .map(|h| h.value.as_str())
            .collect();
        assert_eq!(values, vec!["::1", "fe80::", "2001:db8::1"]);
    }

    #[test]
    fn wrapped_osc8_hyperlink_merges_into_one_hint() {
        let mut term = Terminal::new(8, 4, 100);
        term.feed(b"\x1b]8;;https://kitty.dev/wrapped\x1b\\clickhere\x1b]8;;\x1b\\\r\n");
        let hints = scan_viewport(&term);
        let links: Vec<_> = hints
            .iter()
            .filter(|h| h.kind == HintKind::Hyperlink)
            .collect();
        assert_eq!(links.len(), 1);
        let link = links[0];
        assert_eq!(link.value, "https://kitty.dev/wrapped");
        assert_eq!((link.start_row, link.start_col), (0, 0));
        assert_eq!((link.end_row, link.end_col), (1, 1));
        assert_eq!(link.selection().head, (link.abs_end, 0));
    }

    #[test]
    fn non_empty_lines_get_fallback_hints() {
        let mut term = Terminal::new(20, 3, 100);
        term.feed(b"plain output line\r\n\r\n");
        let hints = scan_viewport(&term);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].kind, HintKind::Line);
        assert_eq!(hints[0].value, "plain output line");
    }

    #[test]
    fn scans_tilde_paths_with_nested_segments() {
        let mut term = Terminal::new(80, 4, 100);
        term.feed(b"PATH /etc/hosts and ~/notes.txt and ~/a/b/c.rs\r\n");
        let hints = scan_viewport(&term);
        let paths: Vec<_> = hints
            .iter()
            .filter(|h| h.kind == HintKind::Path)
            .map(|h| h.value.as_str())
            .collect();
        assert_eq!(paths, vec!["/etc/hosts", "~/notes.txt", "~/a/b/c.rs"]);
    }

    #[test]
    fn thirty_six_urls_get_prefix_free_two_char_labels() {
        let mut term = Terminal::new(48, 40, 100);
        for index in 1..=36 {
            term.feed(format!("https://example.com/link{index:02}\r\n").as_bytes());
        }
        let hints = scan_viewport(&term);
        let urls: Vec<_> = hints.iter().filter(|h| h.kind == HintKind::Url).collect();
        assert_eq!(urls.len(), 36);
        assert_eq!(urls[0].label, "aa");
        assert_eq!(urls[29].label, "a/");
        assert_eq!(urls[30].label, "sa");
        assert!(urls.iter().all(|hint| hint.label.chars().count() == 2));
        for (i, label) in urls.iter().enumerate() {
            assert!(
                urls.iter()
                    .enumerate()
                    .all(|(j, other)| i == j || !other.label.starts_with(label.label.as_str())),
                "label {label:?} prefixes another"
            );
        }
    }

    #[test]
    fn osc8_hyperlink_with_wide_cells_scans_without_stalling() {
        let mut term = Terminal::new(20, 3, 100);
        term.feed("\x1b]8;;https://kitty.dev\x1b\\📁中文\x1b]8;;\x1b\\".as_bytes());
        let hints = scan_viewport(&term);
        let link = hints
            .iter()
            .find(|h| h.kind == HintKind::Hyperlink)
            .expect("hyperlink hint");
        assert_eq!(link.value, "https://kitty.dev");
        assert_eq!(link.start_col, 0);
        assert_eq!(link.end_col, 6);
        let selection = link.selection();
        assert_eq!(selection.anchor, (link.abs_start, 0));
        assert_eq!(selection.head, (link.abs_end, 5));
    }

    #[test]
    fn wrapped_hint_selection_keeps_end_column_on_its_own_row() {
        let wrapped = HintMatch {
            label: "a".to_string(),
            kind: HintKind::Url,
            start_row: 0,
            start_col: 10,
            end_row: 1,
            end_col: 4,
            abs_start: 5,
            abs_end: 6,
            value: "https://example.com/very/long".to_string(),
        };
        assert_eq!(
            wrapped.selection(),
            crate::Selection {
                anchor: (5, 10),
                head: (6, 3),
                mode: crate::SelectionMode::Linear,
            }
        );
        let single = HintMatch {
            start_row: 0,
            end_row: 0,
            abs_start: 5,
            abs_end: 5,
            start_col: 10,
            end_col: 4,
            ..wrapped
        };
        assert_eq!(single.selection().head, (5, 10));
    }
}
