//! Searchable Unicode / emoji / Nerd-icon picker (kitten unicode_input).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnicodeEntry {
    pub glyph: &'static str,
    pub name: &'static str,
    pub keywords: &'static str,
}

pub const UNICODE_TABLE: &[UnicodeEntry] = &[
    UnicodeEntry {
        glyph: "\u{2713}",
        name: "check mark",
        keywords: "tick ok success done",
    },
    UnicodeEntry {
        glyph: "\u{2717}",
        name: "ballot x",
        keywords: "cross fail error wrong",
    },
    UnicodeEntry {
        glyph: "\u{2714}",
        name: "heavy check mark",
        keywords: "tick ok",
    },
    UnicodeEntry {
        glyph: "\u{26a0}",
        name: "warning sign",
        keywords: "warn alert",
    },
    UnicodeEntry {
        glyph: "\u{2192}",
        name: "rightwards arrow",
        keywords: "right arrow",
    },
    UnicodeEntry {
        glyph: "\u{2190}",
        name: "leftwards arrow",
        keywords: "left arrow",
    },
    UnicodeEntry {
        glyph: "\u{2191}",
        name: "upwards arrow",
        keywords: "up arrow",
    },
    UnicodeEntry {
        glyph: "\u{2193}",
        name: "downwards arrow",
        keywords: "down arrow",
    },
    UnicodeEntry {
        glyph: "\u{21d2}",
        name: "rightwards double arrow",
        keywords: "implies arrow",
    },
    UnicodeEntry {
        glyph: "\u{2194}",
        name: "left right arrow",
        keywords: "swap arrow",
    },
    UnicodeEntry {
        glyph: "\u{221a}",
        name: "square root",
        keywords: "math sqrt radical",
    },
    UnicodeEntry {
        glyph: "\u{221e}",
        name: "infinity",
        keywords: "math infinite",
    },
    UnicodeEntry {
        glyph: "\u{2248}",
        name: "almost equal to",
        keywords: "math approx",
    },
    UnicodeEntry {
        glyph: "\u{2260}",
        name: "not equal to",
        keywords: "math neq",
    },
    UnicodeEntry {
        glyph: "\u{2264}",
        name: "less-than or equal to",
        keywords: "math le",
    },
    UnicodeEntry {
        glyph: "\u{2265}",
        name: "greater-than or equal to",
        keywords: "math ge",
    },
    UnicodeEntry {
        glyph: "\u{00d7}",
        name: "multiplication sign",
        keywords: "math times",
    },
    UnicodeEntry {
        glyph: "\u{00f7}",
        name: "division sign",
        keywords: "math divide",
    },
    UnicodeEntry {
        glyph: "\u{00b1}",
        name: "plus-minus sign",
        keywords: "math pm",
    },
    UnicodeEntry {
        glyph: "\u{2211}",
        name: "n-ary summation",
        keywords: "math sum sigma",
    },
    UnicodeEntry {
        glyph: "\u{220f}",
        name: "n-ary product",
        keywords: "math product",
    },
    UnicodeEntry {
        glyph: "\u{222b}",
        name: "integral",
        keywords: "math",
    },
    UnicodeEntry {
        glyph: "\u{2202}",
        name: "partial differential",
        keywords: "math",
    },
    UnicodeEntry {
        glyph: "\u{2207}",
        name: "nabla",
        keywords: "math del gradient",
    },
    UnicodeEntry {
        glyph: "\u{2208}",
        name: "element of",
        keywords: "math in set",
    },
    UnicodeEntry {
        glyph: "\u{2205}",
        name: "empty set",
        keywords: "math null",
    },
    UnicodeEntry {
        glyph: "\u{2229}",
        name: "intersection",
        keywords: "math cap",
    },
    UnicodeEntry {
        glyph: "\u{222a}",
        name: "union",
        keywords: "math cup",
    },
    UnicodeEntry {
        glyph: "\u{2500}",
        name: "box drawings light horizontal",
        keywords: "box line",
    },
    UnicodeEntry {
        glyph: "\u{2502}",
        name: "box drawings light vertical",
        keywords: "box line",
    },
    UnicodeEntry {
        glyph: "\u{250c}",
        name: "box drawings light down and right",
        keywords: "box corner",
    },
    UnicodeEntry {
        glyph: "\u{2510}",
        name: "box drawings light down and left",
        keywords: "box corner",
    },
    UnicodeEntry {
        glyph: "\u{2514}",
        name: "box drawings light up and right",
        keywords: "box corner",
    },
    UnicodeEntry {
        glyph: "\u{2518}",
        name: "box drawings light up and left",
        keywords: "box corner",
    },
    UnicodeEntry {
        glyph: "\u{251c}",
        name: "box drawings light vertical and right",
        keywords: "box tee",
    },
    UnicodeEntry {
        glyph: "\u{2524}",
        name: "box drawings light vertical and left",
        keywords: "box tee",
    },
    UnicodeEntry {
        glyph: "\u{252c}",
        name: "box drawings light down and horizontal",
        keywords: "box tee",
    },
    UnicodeEntry {
        glyph: "\u{2534}",
        name: "box drawings light up and horizontal",
        keywords: "box tee",
    },
    UnicodeEntry {
        glyph: "\u{253c}",
        name: "box drawings light vertical and horizontal",
        keywords: "box cross",
    },
    UnicodeEntry {
        glyph: "\u{2571}",
        name: "box drawings light diagonal upper right to lower left",
        keywords: "box diagonal",
    },
    UnicodeEntry {
        glyph: "\u{2572}",
        name: "box drawings light diagonal upper left to lower right",
        keywords: "box diagonal",
    },
    UnicodeEntry {
        glyph: "\u{2588}",
        name: "full block",
        keywords: "block bar progress",
    },
    UnicodeEntry {
        glyph: "\u{2591}",
        name: "light shade",
        keywords: "block shade",
    },
    UnicodeEntry {
        glyph: "\u{2592}",
        name: "medium shade",
        keywords: "block shade",
    },
    UnicodeEntry {
        glyph: "\u{2593}",
        name: "dark shade",
        keywords: "block shade",
    },
    UnicodeEntry {
        glyph: "\u{2800}",
        name: "braille pattern blank",
        keywords: "braille blank",
    },
    UnicodeEntry {
        glyph: "\u{2801}",
        name: "braille pattern dots-1",
        keywords: "braille",
    },
    UnicodeEntry {
        glyph: "\u{28ff}",
        name: "braille pattern all dots",
        keywords: "braille full",
    },
    UnicodeEntry {
        glyph: "\u{e0b0}",
        name: "powerline right triangle",
        keywords: "powerline nerd prompt",
    },
    UnicodeEntry {
        glyph: "\u{e0b2}",
        name: "powerline right arrow",
        keywords: "powerline nerd prompt",
    },
    UnicodeEntry {
        glyph: "\u{e0b4}",
        name: "powerline left half circle",
        keywords: "powerline nerd prompt",
    },
    UnicodeEntry {
        glyph: "\u{f07b}",
        name: "nerd folder",
        keywords: "nerd font folder directory",
    },
    UnicodeEntry {
        glyph: "\u{f15b}",
        name: "nerd file",
        keywords: "nerd font file",
    },
    UnicodeEntry {
        glyph: "\u{f121}",
        name: "nerd terminal",
        keywords: "nerd font terminal shell",
    },
    UnicodeEntry {
        glyph: "\u{f0c5}",
        name: "nerd copy",
        keywords: "nerd font copy files",
    },
    UnicodeEntry {
        glyph: "\u{f1c0}",
        name: "nerd database",
        keywords: "nerd font database",
    },
    UnicodeEntry {
        glyph: "\u{f0e7}",
        name: "nerd bolt",
        keywords: "nerd font flash fast",
    },
    UnicodeEntry {
        glyph: "\u{f00c}",
        name: "nerd check",
        keywords: "nerd font ok",
    },
    UnicodeEntry {
        glyph: "\u{f00d}",
        name: "nerd times",
        keywords: "nerd font close cancel",
    },
    UnicodeEntry {
        glyph: "\u{f05a}",
        name: "nerd info circle",
        keywords: "nerd font info",
    },
    UnicodeEntry {
        glyph: "\u{1f680}",
        name: "rocket",
        keywords: "emoji launch deploy ship",
    },
    UnicodeEntry {
        glyph: "\u{2728}",
        name: "sparkles",
        keywords: "emoji magic new clean",
    },
    UnicodeEntry {
        glyph: "\u{1f525}",
        name: "fire",
        keywords: "emoji hot",
    },
    UnicodeEntry {
        glyph: "\u{1f41b}",
        name: "bug",
        keywords: "emoji debug insect",
    },
    UnicodeEntry {
        glyph: "\u{1f4a1}",
        name: "light bulb",
        keywords: "emoji idea tip",
    },
    UnicodeEntry {
        glyph: "\u{1f4dd}",
        name: "memo",
        keywords: "emoji note write",
    },
    UnicodeEntry {
        glyph: "\u{1f4e6}",
        name: "package",
        keywords: "emoji box build",
    },
    UnicodeEntry {
        glyph: "\u{1f527}",
        name: "wrench",
        keywords: "emoji fix tool",
    },
    UnicodeEntry {
        glyph: "\u{1f6e0}",
        name: "hammer and wrench",
        keywords: "emoji tools",
    },
    UnicodeEntry {
        glyph: "\u{1f9ea}",
        name: "test tube",
        keywords: "emoji science test",
    },
    UnicodeEntry {
        glyph: "\u{1f4bb}",
        name: "laptop",
        keywords: "emoji computer code",
    },
    UnicodeEntry {
        glyph: "\u{1f30d}",
        name: "globe europe africa",
        keywords: "emoji world earth",
    },
    UnicodeEntry {
        glyph: "\u{26a1}",
        name: "high voltage",
        keywords: "emoji bolt zap lightning",
    },
    UnicodeEntry {
        glyph: "\u{2705}",
        name: "check mark button",
        keywords: "emoji ok done",
    },
    UnicodeEntry {
        glyph: "\u{274c}",
        name: "cross mark",
        keywords: "emoji no fail error",
    },
    UnicodeEntry {
        glyph: "\u{2b50}",
        name: "star",
        keywords: "emoji favorite",
    },
    UnicodeEntry {
        glyph: "\u{1f44d}",
        name: "thumbs up",
        keywords: "emoji like ok",
    },
    UnicodeEntry {
        glyph: "\u{1f44b}",
        name: "waving hand",
        keywords: "emoji hello hi",
    },
];

/// Parse a hex codepoint entry such as `U+2713`, `u2713`, or `0x2713`.
pub fn parse_codepoint_entry(query: &str) -> Option<char> {
    let trimmed = query.trim();
    // Bare hex must contain at least two digits, otherwise ordinary single
    // letters such as "e" would be interpreted as control characters.
    let (hex, prefixed) = if let Some(rest) = trimmed
        .strip_prefix("U+")
        .or_else(|| trimmed.strip_prefix("u+"))
        .or_else(|| trimmed.strip_prefix("0x"))
        .or_else(|| trimmed.strip_prefix("0X"))
        .or_else(|| trimmed.strip_prefix('u'))
        .or_else(|| trimmed.strip_prefix('U'))
    {
        (rest, true)
    } else if trimmed.len() >= 2 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        (trimmed, false)
    } else {
        return None;
    };
    if hex.is_empty() || hex.len() > 6 || (!prefixed && hex.len() < 2) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
}

pub fn entry_matches(entry: &UnicodeEntry, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    entry.glyph == needle
        || entry.name.to_ascii_lowercase().contains(needle)
        || entry.keywords.to_ascii_lowercase().contains(needle)
        || format!(
            "u+{:04x}",
            entry.glyph.chars().next().unwrap_or('\0') as u32
        )
        .contains(needle)
}

/// Search the table by name, keyword, glyph or hex codepoint. A hex-query
/// result is prepended as a direct codepoint entry.
pub fn search(query: &str) -> Vec<UnicodeEntry> {
    let needle = query.trim().to_ascii_lowercase();
    let mut out: Vec<UnicodeEntry> = Vec::new();
    if let Some(ch) = parse_codepoint_entry(query) {
        let glyph = ch.to_string();
        // Static strings cannot be built for arbitrary codepoints; only
        // reuse table entries and let the caller handle free-form codepoints.
        if let Some(entry) = UNICODE_TABLE.iter().find(|e| e.glyph == glyph) {
            out.push(*entry);
        }
    }
    for entry in UNICODE_TABLE {
        if (needle.is_empty() || entry_matches(entry, &needle)) && !out.contains(entry) {
            out.push(*entry);
        }
    }
    out
}

/// Resolve a selection into the text to write/copy. Free-form hex input
/// resolves to its UTF-8 glyph; table entries use their glyph.
pub fn resolve_glyph(query_or_glyph: &str) -> Option<String> {
    if parse_codepoint_entry(query_or_glyph).is_some() {
        return parse_codepoint_entry(query_or_glyph).map(|ch| ch.to_string());
    }
    let trimmed = query_or_glyph.trim();
    if trimmed.chars().count() == 1 {
        return Some(trimmed.to_string());
    }
    None
}

pub fn glyph_bytes(glyph: &str) -> Vec<u8> {
    glyph.as_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codepoint_and_name_search_find_glyphs() {
        assert_eq!(parse_codepoint_entry("U+2713"), Some('\u{2713}'));
        assert_eq!(parse_codepoint_entry("u2713"), Some('\u{2713}'));
        assert_eq!(parse_codepoint_entry("0x1F680"), Some('\u{1f680}'));
        assert_eq!(parse_codepoint_entry("e"), None);
        assert_eq!(parse_codepoint_entry("e9"), Some('\u{e9}'));
        assert_eq!(parse_codepoint_entry("U+XYZ"), None);
        assert_eq!(resolve_glyph("U+2713").as_deref(), Some("\u{2713}"));
        assert_eq!(glyph_bytes("\u{2713}"), vec![0xe2, 0x9c, 0x93]);

        let arrow = search("rightwards arrow");
        assert!(arrow.iter().any(|e| e.glyph == "\u{2192}"));
        let nerd = search("powerline");
        assert!(nerd.iter().all(|e| e.keywords.contains("powerline")));
        assert!(!nerd.is_empty());
        let rocket = search("rocket");
        assert_eq!(rocket[0].glyph, "\u{1f680}");
        let hex = search("U+2713");
        assert!(hex.iter().any(|e| e.glyph == "\u{2713}"));
    }

    #[test]
    fn table_entries_are_unique_and_non_empty() {
        let mut seen = std::collections::HashSet::new();
        for entry in UNICODE_TABLE {
            assert!(!entry.glyph.is_empty());
            assert!(!entry.name.is_empty());
            assert!(
                seen.insert(entry.glyph),
                "duplicate glyph {:?}",
                entry.glyph
            );
        }
    }
}
