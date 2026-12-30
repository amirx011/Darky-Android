use crate::*;
use darky_term::terminal::{
    KITTY_KEY_DELETE, KITTY_KEY_DOWN, KITTY_KEY_END, KITTY_KEY_ESCAPE, KITTY_KEY_F1,
    KITTY_KEY_HOME, KITTY_KEY_INSERT, KITTY_KEY_LEFT, KITTY_KEY_PAGE_DOWN, KITTY_KEY_PAGE_UP,
    KITTY_KEY_RIGHT, KITTY_KEY_TAB, KITTY_KEY_UP,
};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// Editable keybar layout loaded from `keybar.properties`.
///
/// The format mirrors Termux's `extra-keys` property closely enough that an
/// existing two-row bar can be pasted in:
///
/// ```text
/// extra-keys = [['ESC','CTRL','ALT','SHIFT','TAB'],['HOME','END','PGUP','PGDN']]
/// ```
///
/// Each inner array is one visual row. A row wider than the screen becomes
/// horizontally scrollable; otherwise keys stretch evenly across the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeybarLayout {
    pub pages: Vec<Vec<Vec<MobileKey>>>,
}

impl KeybarLayout {
    /// Compact keybar preset suited to a remote desktop session: modifiers,
    /// window switching, and the secure attention sequence.
    pub fn rdp_preset() -> Self {
        Self {
            pages: vec![vec![rdp_preset_row()]],
        }
    }

    pub fn default_layout() -> Self {
        Self {
            pages: vec![vec![
                vec![
                    MobileKey::Esc,
                    MobileKey::Ctrl,
                    MobileKey::Alt,
                    MobileKey::Shift,
                    MobileKey::Tab,
                    MobileKey::Left,
                    MobileKey::Up,
                    MobileKey::Down,
                    MobileKey::Right,
                    MobileKey::Keyboard,
                ],
                vec![
                    MobileKey::Home,
                    MobileKey::End,
                    MobileKey::PgUp,
                    MobileKey::PgDn,
                    MobileKey::Delete,
                    MobileKey::Copy,
                    MobileKey::Paste,
                    MobileKey::More,
                ],
            ]],
        }
    }

    pub fn page_count(&self) -> usize {
        self.pages.len().max(1)
    }

    pub fn page_index(&self, page: u8) -> usize {
        (page as usize) % self.page_count()
    }

    pub fn rows_for_page(&self, page: u8) -> &[Vec<MobileKey>] {
        self.pages
            .get(self.page_index(page))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Maximum number of rows in any page, used to reserve keybar height.
    pub fn max_rows(&self) -> usize {
        self.pages
            .iter()
            .map(|page| page.len())
            .max()
            .unwrap_or(1)
            .clamp(1, 4)
    }
}

/// The single RDP keybar preset row.
pub fn rdp_preset_row() -> Vec<MobileKey> {
    vec![
        MobileKey::Esc,
        MobileKey::Ctrl,
        MobileKey::Alt,
        MobileKey::Super,
        MobileKey::Tab,
        MobileKey::AltTab,
        MobileKey::CtrlAltDel,
    ]
}

pub fn keybar_config_path() -> PathBuf {
    if let Some(explicit) = std::env::var_os("DARKY_KEYBAR_CONFIG") {
        if !explicit.is_empty() {
            return PathBuf::from(explicit);
        }
    }
    app_config::config_path().with_file_name("keybar.properties")
}

pub fn load_keybar_layout() -> KeybarLayout {
    let path = keybar_config_path();
    match fs::read_to_string(&path) {
        Ok(text) => parse_keybar_properties(&text).unwrap_or_else(|| {
            eprintln!("darky: ignoring invalid keybar config {}", path.display());
            KeybarLayout::default_layout()
        }),
        Err(_) => KeybarLayout::default_layout(),
    }
}

/// Join physical lines ending in an unescaped `\` into logical properties
/// lines, matching Java `.properties` continuation behaviour. Leading
/// whitespace on continuation lines is ignored.
fn property_lines(text: &str) -> Vec<String> {
    let mut logical = Vec::new();
    let mut pending: Option<String> = None;
    for raw_line in text.lines() {
        let trimmed = raw_line.trim_start();
        if pending.is_none() && (trimmed.starts_with('#') || trimmed.starts_with(';')) {
            logical.push(raw_line.to_string());
            continue;
        }
        let mut line = match pending.take() {
            Some(mut continued) => {
                continued.push_str(trimmed);
                continued
            }
            None => raw_line.to_string(),
        };
        let trailing_backslashes = line.chars().rev().take_while(|&c| c == '\\').count();
        if trailing_backslashes % 2 == 1 {
            line.pop();
            pending = Some(line);
        } else {
            logical.push(line);
        }
    }
    if let Some(line) = pending {
        logical.push(line);
    }
    logical
}

pub fn parse_keybar_properties(text: &str) -> Option<KeybarLayout> {
    // Page 1 is `extra-keys` (Termux-compatible). Additional pages can be
    // declared as `extra-keys-2`, `extra-keys-3`, ...; pages are switched by
    // swiping the bar (no numbered toggle button).
    let mut pages: std::collections::BTreeMap<usize, Vec<Vec<MobileKey>>> =
        std::collections::BTreeMap::new();
    for line in property_lines(text) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let page_index = match key.as_str() {
            "extra-keys" | "keybar.extra-keys" | "keybar" => Some(0usize),
            _ => key
                .strip_prefix("extra-keys-")
                .and_then(|suffix| suffix.parse::<usize>().ok())
                .filter(|index| *index >= 2)
                .map(|index| index - 1),
        };
        let Some(page_index) = page_index else {
            continue;
        };
        let parsed = parse_extra_keys(value.trim())?;
        if !parsed.is_empty() {
            pages.insert(page_index, parsed);
        }
    }
    if pages.is_empty() {
        return None;
    }
    let pages: Vec<Vec<Vec<MobileKey>>> = pages.into_values().collect();
    Some(KeybarLayout { pages })
}

fn parse_extra_keys(value: &str) -> Option<Vec<Vec<MobileKey>>> {
    let mut chars = value.chars().peekable();
    // Skip whitespace up to the outer `[`.
    while chars.peek().is_some_and(|c| c.is_whitespace()) {
        chars.next();
    }
    if chars.next()? != '[' {
        return None;
    }
    let mut rows = Vec::new();
    loop {
        skip_ws(&mut chars);
        match chars.peek().copied() {
            Some(']') => {
                chars.next();
                break;
            }
            Some(',') => {
                chars.next();
                continue;
            }
            Some('[') => {
                chars.next();
                let mut row = Vec::new();
                loop {
                    skip_ws(&mut chars);
                    match chars.peek().copied() {
                        Some(']') => {
                            chars.next();
                            break;
                        }
                        Some(',') => {
                            chars.next();
                            continue;
                        }
                        Some('\'') | Some('"') => {
                            let quote = chars.next()?;
                            let token = read_quoted(&mut chars, quote)?;
                            if let Some(key) = token_to_key(&token) {
                                row.push(key);
                            }
                        }
                        // Nested row brackets are malformed; consume them so
                        // the parser always makes progress instead of looping.
                        Some('[') => {
                            chars.next();
                        }
                        Some(_) => {
                            let token = read_bare(&mut chars);
                            if let Some(key) = token_to_key(&token) {
                                row.push(key);
                            }
                        }
                        None => return None,
                    }
                }
                if !row.is_empty() {
                    rows.push(row);
                }
            }
            Some(_) => {
                chars.next();
            }
            None => return None,
        }
    }
    Some(rows)
}

fn skip_ws(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while chars.peek().is_some_and(|c| c.is_whitespace()) {
        chars.next();
    }
}

fn read_quoted(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    quote: char,
) -> Option<String> {
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => return None,
            }
        } else if ch == quote {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn read_bare(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut out = String::new();
    while let Some(&ch) = chars.peek() {
        if matches!(ch, ',' | ']' | '[') || ch.is_whitespace() {
            break;
        }
        out.push(ch);
        chars.next();
    }
    out
}

pub fn token_to_key(token: &str) -> Option<MobileKey> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return None;
    }
    let upper = trimmed.to_ascii_uppercase();
    let key = match upper.as_str() {
        "ESC" | "ESCAPE" => MobileKey::Esc,
        "CTRL" | "CONTROL" => MobileKey::Ctrl,
        "ALT" | "META" => MobileKey::Alt,
        "SHIFT" => MobileKey::Shift,
        "SUPER" | "WIN" | "CMD" => MobileKey::Super,
        "TAB" => MobileKey::Tab,
        "ALT+TAB" | "ALT_TAB" | "ALTTAB" => MobileKey::AltTab,
        "CTRL+ALT+DEL" | "CTRL+ALT+DELETE" | "CTRL_ALT_DEL" | "CTRLALTDEL" | "CAD" => {
            MobileKey::CtrlAltDel
        }
        "LEFT" => MobileKey::Left,
        "UP" => MobileKey::Up,
        "DOWN" => MobileKey::Down,
        "RIGHT" => MobileKey::Right,
        "HOME" => MobileKey::Home,
        "END" => MobileKey::End,
        "PGUP" | "PAGEUP" | "PAGE_UP" => MobileKey::PgUp,
        "PGDN" | "PAGEDOWN" | "PAGE_DOWN" => MobileKey::PgDn,
        "DEL" | "DELETE" => MobileKey::Delete,
        "INS" | "INSERT" => MobileKey::Insert,
        "COPY" => MobileKey::Copy,
        "PASTE" => MobileKey::Paste,
        "KEYBOARD" | "KBD" => MobileKey::Keyboard,
        "PIPE" => MobileKey::Pipe,
        "SLASH" => MobileKey::Slash,
        "TILDE" => MobileKey::Tilde,
        "MINUS" => MobileKey::Minus,
        "BACKSLASH" => MobileKey::Backslash,
        "BRACE_OPEN" | "LBRACE" => MobileKey::BraceOpen,
        "BRACE_CLOSE" | "RBRACE" => MobileKey::BraceClose,
        "COLON" => MobileKey::Colon,
        "MORE" | "..." => MobileKey::More,
        "HINTS" => MobileKey::Hints,
        "ZOOM" => MobileKey::Zoom,
        "BCAST" | "BROADCAST" => MobileKey::Broadcast,
        "RO" | "READONLY" | "READ_ONLY" => MobileKey::ReadOnly,
        "SPACE" => MobileKey::Char(' '),
        "F1" => MobileKey::F1,
        "F2" => MobileKey::F2,
        "F3" => MobileKey::F3,
        "F4" => MobileKey::F4,
        "F5" => MobileKey::F5,
        "F6" => MobileKey::F6,
        "F7" => MobileKey::F7,
        "F8" => MobileKey::F8,
        "F9" => MobileKey::F9,
        "F10" => MobileKey::F10,
        "F11" => MobileKey::F11,
        "F12" => MobileKey::F12,
        _ => match trimmed {
            "|" => MobileKey::Pipe,
            "/" => MobileKey::Slash,
            "~" => MobileKey::Tilde,
            "-" => MobileKey::Minus,
            "\\" => MobileKey::Backslash,
            "{" => MobileKey::BraceOpen,
            "}" => MobileKey::BraceClose,
            ":" => MobileKey::Colon,
            _ => {
                let mut chars = trimmed.chars();
                let first = chars.next()?;
                if chars.next().is_some() {
                    return None;
                }
                MobileKey::Char(first)
            }
        },
    };
    Some(key)
}

pub const KEYBAR_REPEAT_INTERVAL: Duration = Duration::from_millis(65);

pub fn keybar_key_repeats(key: MobileKey) -> bool {
    matches!(
        key,
        MobileKey::Left
            | MobileKey::Right
            | MobileKey::Up
            | MobileKey::Down
            | MobileKey::PgUp
            | MobileKey::PgDn
            | MobileKey::Home
            | MobileKey::End
            | MobileKey::Delete
            | MobileKey::Insert
    )
}

/// Key event (Kitty code + optional legacy text) for named keybar keys.
pub fn mobile_key_event(key: MobileKey) -> Option<(u32, Option<String>)> {
    let (code, text) = match key {
        MobileKey::Esc => (KITTY_KEY_ESCAPE, Some("\x1b".to_string())),
        MobileKey::Tab => (KITTY_KEY_TAB, Some("\t".to_string())),
        MobileKey::Left => (KITTY_KEY_LEFT, None),
        MobileKey::Up => (KITTY_KEY_UP, None),
        MobileKey::Down => (KITTY_KEY_DOWN, None),
        MobileKey::Right => (KITTY_KEY_RIGHT, None),
        MobileKey::Home => (KITTY_KEY_HOME, None),
        MobileKey::End => (KITTY_KEY_END, None),
        MobileKey::PgUp => (KITTY_KEY_PAGE_UP, None),
        MobileKey::PgDn => (KITTY_KEY_PAGE_DOWN, None),
        MobileKey::Delete => (KITTY_KEY_DELETE, None),
        MobileKey::Insert => (KITTY_KEY_INSERT, None),
        MobileKey::F1 => (KITTY_KEY_F1, None),
        MobileKey::F2 => (KITTY_KEY_F1 + 1, None),
        MobileKey::F3 => (KITTY_KEY_F1 + 2, None),
        MobileKey::F4 => (KITTY_KEY_F1 + 3, None),
        MobileKey::F5 => (KITTY_KEY_F1 + 4, None),
        MobileKey::F6 => (KITTY_KEY_F1 + 5, None),
        MobileKey::F7 => (KITTY_KEY_F1 + 6, None),
        MobileKey::F8 => (KITTY_KEY_F1 + 7, None),
        MobileKey::F9 => (KITTY_KEY_F1 + 8, None),
        MobileKey::F10 => (KITTY_KEY_F1 + 9, None),
        MobileKey::F11 => (KITTY_KEY_F1 + 10, None),
        MobileKey::F12 => (KITTY_KEY_F1 + 11, None),
        _ => return None,
    };
    Some((code, text))
}

/// Display label for a keybar key. Copy/Paste and action keys are localized by
/// the caller.
pub fn mobile_key_label(key: MobileKey) -> String {
    match key {
        MobileKey::Esc => "Esc".into(),
        MobileKey::Ctrl => "Ctrl".into(),
        MobileKey::Alt => "Alt".into(),
        MobileKey::Shift => "Shift".into(),
        MobileKey::Super => "Super".into(),
        MobileKey::Tab => "Tab".into(),
        MobileKey::AltTab => "Alt+Tab".into(),
        MobileKey::CtrlAltDel => "Ctrl+Alt+Del".into(),
        MobileKey::Left => "\u{2190}".into(),
        MobileKey::Up => "\u{2191}".into(),
        MobileKey::Down => "\u{2193}".into(),
        MobileKey::Right => "\u{2192}".into(),
        MobileKey::Home => "Home".into(),
        MobileKey::End => "End".into(),
        MobileKey::PgUp => "PgUp".into(),
        MobileKey::PgDn => "PgDn".into(),
        MobileKey::Delete => "Del".into(),
        MobileKey::Insert => "Ins".into(),
        MobileKey::Copy => "Copy".into(),
        MobileKey::Paste => "Paste".into(),
        MobileKey::Keyboard => "Kbd".into(),
        MobileKey::Pipe => "|".into(),
        MobileKey::Slash => "/".into(),
        MobileKey::Tilde => "~".into(),
        MobileKey::Minus => "-".into(),
        MobileKey::Backslash => "\\".into(),
        MobileKey::BraceOpen => "{".into(),
        MobileKey::BraceClose => "}".into(),
        MobileKey::Colon => ":".into(),
        MobileKey::Char(c) => c.to_string(),
        MobileKey::More => "\u{2022}\u{2022}\u{2022}".into(),
        MobileKey::F1 => "F1".into(),
        MobileKey::F2 => "F2".into(),
        MobileKey::F3 => "F3".into(),
        MobileKey::F4 => "F4".into(),
        MobileKey::F5 => "F5".into(),
        MobileKey::F6 => "F6".into(),
        MobileKey::F7 => "F7".into(),
        MobileKey::F8 => "F8".into(),
        MobileKey::F9 => "F9".into(),
        MobileKey::F10 => "F10".into(),
        MobileKey::F11 => "F11".into(),
        MobileKey::F12 => "F12".into(),
        MobileKey::Hints => "Hints".into(),
        MobileKey::Zoom => "Zoom".into(),
        MobileKey::Broadcast => "Bcast".into(),
        MobileKey::ReadOnly => "RO".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_layout_is_single_page_without_insert() {
        let layout = KeybarLayout::default_layout();
        assert_eq!(layout.page_count(), 1);
        assert_eq!(layout.max_rows(), 2);
        assert_eq!(
            layout.pages[0][0],
            vec![
                MobileKey::Esc,
                MobileKey::Ctrl,
                MobileKey::Alt,
                MobileKey::Shift,
                MobileKey::Tab,
                MobileKey::Left,
                MobileKey::Up,
                MobileKey::Down,
                MobileKey::Right,
                MobileKey::Keyboard,
            ]
        );
        assert_eq!(
            layout.pages[0][1],
            vec![
                MobileKey::Home,
                MobileKey::End,
                MobileKey::PgUp,
                MobileKey::PgDn,
                MobileKey::Delete,
                MobileKey::Copy,
                MobileKey::Paste,
                MobileKey::More,
            ]
        );
        let keys: Vec<MobileKey> = layout
            .pages
            .iter()
            .flat_map(|page| page.iter())
            .flat_map(|row| row.iter().copied())
            .collect();
        assert!(!keys.contains(&MobileKey::Insert));
    }

    #[test]
    fn parses_termux_style_rows_and_symbols() {
        let layout = parse_keybar_properties(
            "# comment\nextra-keys = [['ESC','CTRL','SHIFT'], ['HOME','PGUP','F12','{','}',':','\\\\','|']]\n",
        )
        .expect("layout");
        assert_eq!(layout.pages.len(), 1);
        assert_eq!(
            layout.pages[0][0],
            vec![MobileKey::Esc, MobileKey::Ctrl, MobileKey::Shift]
        );
        assert_eq!(
            layout.pages[0][1],
            vec![
                MobileKey::Home,
                MobileKey::PgUp,
                MobileKey::F12,
                MobileKey::BraceOpen,
                MobileKey::BraceClose,
                MobileKey::Colon,
                MobileKey::Backslash,
                MobileKey::Pipe,
            ]
        );
    }

    #[test]
    fn parses_backslash_continued_lines() {
        let layout = parse_keybar_properties(
            "extra-keys = [['ESC','CTRL'], \\\n    ['HOME','END'], \\\n    ['COPY','PASTE']]\n",
        )
        .expect("layout");
        assert_eq!(layout.pages.len(), 1);
        assert_eq!(layout.pages[0][0], vec![MobileKey::Esc, MobileKey::Ctrl]);
        assert_eq!(layout.pages[0][1], vec![MobileKey::Home, MobileKey::End]);
        assert_eq!(layout.pages[0][2], vec![MobileKey::Copy, MobileKey::Paste]);
        // A comment ending in a backslash must not swallow the next line.
        let layout = parse_keybar_properties("# comment \\\nextra-keys = [['ESC'],['TAB']]\n")
            .expect("layout after comment");
        assert_eq!(layout.pages[0][1], vec![MobileKey::Tab]);
        // An escaped (doubled) trailing backslash is not a continuation.
        assert!(
            property_lines("extra-keys = ['\\\\']\nextra-keys = [['ESC']]")
                .iter()
                .any(|line| line.contains("['\\\\']"))
        );
    }

    #[test]
    fn parses_multiple_pages_for_swipe_navigation() {
        let layout = parse_keybar_properties(
            "extra-keys = [['ESC','CTRL']]\nextra-keys-2 = [['F1','F2']]\n",
        )
        .expect("two pages");
        assert_eq!(layout.page_count(), 2);
        assert_eq!(
            layout.rows_for_page(0)[0],
            vec![MobileKey::Esc, MobileKey::Ctrl]
        );
        assert_eq!(
            layout.rows_for_page(1)[0],
            vec![MobileKey::F1, MobileKey::F2]
        );
        assert_eq!(layout.page_index(2), 0);
    }

    #[test]
    fn malformed_properties_fall_back() {
        assert!(parse_keybar_properties("extra-keys = not-an-array").is_none());
        assert!(parse_keybar_properties("other = value").is_none());
        assert!(parse_keybar_properties("extra-keys = [['ESC'").is_none());
    }

    #[test]
    fn nested_brackets_do_not_loop() {
        assert!(parse_keybar_properties("extra-keys = [[foo[bar]]]").is_none());
        // Regression input from cargo-fuzz config_parsers (unterminated quote
        // with nested `[` previously spun forever inside a row).
        let raw: &[u8] = &[
            101, 120, 116, 114, 97, 45, 107, 101, 121, 115, 32, 61, 32, 91, 91, 61, 39, 91, 61,
            39, 69, 83, 67, 39, 44, 32, 0, 0, 0, 0, 0, 0, 0, 44, 67, 160, 82, 108, 255, 255,
            93, 93, 10,
        ];
        let input = String::from_utf8_lossy(raw);
        let _ = parse_keybar_properties(&input);
    }

    #[test]
    fn rdp_preset_row_and_combo_tokens_are_recognized() {
        let layout = KeybarLayout::rdp_preset();
        assert_eq!(layout.page_count(), 1);
        assert_eq!(layout.max_rows(), 1);
        assert_eq!(
            layout.rows_for_page(0),
            &[rdp_preset_row()],
            "RDP preset must expose one compact action row"
        );
        assert_eq!(
            rdp_preset_row(),
            vec![
                MobileKey::Esc,
                MobileKey::Ctrl,
                MobileKey::Alt,
                MobileKey::Super,
                MobileKey::Tab,
                MobileKey::AltTab,
                MobileKey::CtrlAltDel,
            ]
        );
        assert_eq!(token_to_key("ALT+TAB"), Some(MobileKey::AltTab));
        assert_eq!(token_to_key("CTRL+ALT+DEL"), Some(MobileKey::CtrlAltDel));
        assert_eq!(token_to_key("CAD"), Some(MobileKey::CtrlAltDel));
        assert_eq!(mobile_key_label(MobileKey::AltTab), "Alt+Tab");
        assert_eq!(mobile_key_label(MobileKey::CtrlAltDel), "Ctrl+Alt+Del");
        assert!(mobile_key_event(MobileKey::AltTab).is_none());
    }
}
