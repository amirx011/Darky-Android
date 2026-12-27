use super::*;

impl Terminal {
    /// Encode a key event using the current Kitty keyboard protocol stack,
    /// falling back to legacy xterm escape sequences when flags are zero.
    pub fn encode_key(&self, input: &KeyInput) -> Vec<u8> {
        let flags = self.kitty_keyboard().flags;
        let special = is_special_key(input.code);
        let has_mods = input.mods != 0;
        if flags != 0
            && ((flags & KITTY_KB_ALL_KEYS) != 0
                || has_mods
                || special
                || input.event_type != KeyEventType::Press)
        {
            // Under disambiguate-only mode the plain Enter, Tab and
            // Backspace keys keep their legacy encoding; only modified
            // presses or the "report all keys" flag use CSI-u. This matters
            // for full-screen shells like fish that enable disambiguation.
            if (flags & KITTY_KB_ALL_KEYS) == 0
                && !has_mods
                && input.event_type == KeyEventType::Press
            {
                match input.code {
                    KITTY_KEY_ENTER => return b"\r".to_vec(),
                    KITTY_KEY_TAB => return b"\t".to_vec(),
                    KITTY_KEY_BACKSPACE => return vec![self.backspace_byte()],
                    _ => {}
                }
            }
            return encode_kitty_key(input, flags);
        }
        if self.modify_other_keys > 0 && has_mods {
            if let Some(seq) = encode_modify_other_keys(input) {
                return seq;
            }
        }

        let alt = input.mods & KITTY_MOD_ALT != 0;
        let ctrl = input.mods & KITTY_MOD_CTRL != 0;
        let meta = input.mods
            & (KITTY_MOD_SUPER | KITTY_MOD_META | KITTY_MOD_HYPER)
            != 0;
        let meta_escape = (alt && self.alt_sends_escape)
            || (meta && self.meta_sends_escape);

        // Legacy encoding.
        let code = input.code;
        if input.keypad || is_numpad_keycode(code) {
            if let Some(seq) = self.encode_keypad_legacy(input) {
                return seq;
            }
        }
        if code == KITTY_KEY_BACKSPACE && !ctrl {
            let mut out = Vec::new();
            if meta_escape {
                out.push(0x1b);
            }
            out.push(self.backspace_byte());
            return out;
        }
        if let Some(seq) = legacy_special(code, self.app_cursor_keys, input.mods) {
            return seq;
        }
        if let Some(text) = input.text.as_ref().filter(|text| !text.is_empty()) {
            if !ctrl {
                let mut out = Vec::new();
                if meta_escape {
                    out.push(0x1b);
                }
                out.extend_from_slice(text.as_bytes());
                return out;
            }
        }
        if let Some(ch) = input.text.as_ref().and_then(|t| t.chars().next()) {
            if ctrl {
                if let Some(byte) = ctrl_byte(ch) {
                    return if meta_escape {
                        vec![0x1b, byte]
                    } else {
                        vec![byte]
                    };
                }
            }
            let mut out = Vec::new();
            if meta_escape {
                out.push(0x1b);
            }
            let mut buf = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
            return out;
        }
        if code >= 32 && input.mods == 0 {
            if let Some(ch) = char::from_u32(code) {
                let mut buf = [0u8; 4];
                return ch.encode_utf8(&mut buf).as_bytes().to_vec();
            }
        }
        Vec::new()
    }

    fn backspace_byte(&self) -> u8 {
        if self.backarrow_bs { 0x08 } else { 0x7f }
    }

    /// Encode a numpad key in legacy/DEC keypad mode. Returns `None` when the
    /// key is not identifiable as a keypad key or needs normal encoding.
    fn encode_keypad_legacy(&self, input: &KeyInput) -> Option<Vec<u8>> {
        let key = keypad_key(input)?;
        if self.app_keypad {
            let final_byte = match key {
                KeypadKey::Digit(0) => b'p',
                KeypadKey::Digit(1) => b'q',
                KeypadKey::Digit(2) => b'r',
                KeypadKey::Digit(3) => b's',
                KeypadKey::Digit(4) => b't',
                KeypadKey::Digit(5) => b'u',
                KeypadKey::Digit(6) => b'v',
                KeypadKey::Digit(7) => b'w',
                KeypadKey::Digit(8) => b'x',
                KeypadKey::Digit(9) => b'y',
                KeypadKey::Decimal => b'n',
                KeypadKey::Divide => b'o',
                KeypadKey::Multiply => b'j',
                KeypadKey::Subtract => b'm',
                KeypadKey::Add => b'k',
                KeypadKey::Enter => b'M',
                KeypadKey::Equal => b'X',
                KeypadKey::Comma => b'l',
                KeypadKey::Digit(_) => unreachable!(),
            };
            if input.mods & (KITTY_MOD_CTRL | KITTY_MOD_ALT | KITTY_MOD_SUPER | KITTY_MOD_META) == 0 {
                return Some(vec![0x1b, b'O', final_byte]);
            }
        }
        if input.text.is_some() {
            return None;
        }
        let text: Option<&[u8]> = match key {
            KeypadKey::Digit(0) => Some(b"0"),
            KeypadKey::Digit(1) => Some(b"1"),
            KeypadKey::Digit(2) => Some(b"2"),
            KeypadKey::Digit(3) => Some(b"3"),
            KeypadKey::Digit(4) => Some(b"4"),
            KeypadKey::Digit(5) => Some(b"5"),
            KeypadKey::Digit(6) => Some(b"6"),
            KeypadKey::Digit(7) => Some(b"7"),
            KeypadKey::Digit(8) => Some(b"8"),
            KeypadKey::Digit(9) => Some(b"9"),
            KeypadKey::Decimal => Some(b"."),
            KeypadKey::Divide => Some(b"/"),
            KeypadKey::Multiply => Some(b"*"),
            KeypadKey::Subtract => Some(b"-"),
            KeypadKey::Add => Some(b"+"),
            KeypadKey::Enter => Some(b"\r"),
            KeypadKey::Equal => Some(b"="),
            KeypadKey::Comma => Some(b","),
            KeypadKey::Digit(_) => None,
        };
        let bytes = text?;
        let mut out = Vec::new();
        let alt = input.mods & KITTY_MOD_ALT != 0;
        let meta = input.mods
            & (KITTY_MOD_SUPER | KITTY_MOD_META | KITTY_MOD_HYPER)
            != 0;
        if (alt && self.alt_sends_escape) || (meta && self.meta_sends_escape) {
            out.push(0x1b);
        }
        out.extend_from_slice(bytes);
        Some(out)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeypadKey {
    Digit(u8),
    Decimal,
    Divide,
    Multiply,
    Subtract,
    Add,
    Enter,
    Equal,
    Comma,
}

fn is_numpad_keycode(code: u32) -> bool {
    (57399..=57416).contains(&code)
}

fn keypad_key(input: &KeyInput) -> Option<KeypadKey> {
    let code = input.code;
    let from_code = match code {
        57399 => Some(KeypadKey::Digit(0)),
        57400 => Some(KeypadKey::Digit(1)),
        57401 => Some(KeypadKey::Digit(2)),
        57402 => Some(KeypadKey::Digit(3)),
        57403 => Some(KeypadKey::Digit(4)),
        57404 => Some(KeypadKey::Digit(5)),
        57405 => Some(KeypadKey::Digit(6)),
        57406 => Some(KeypadKey::Digit(7)),
        57407 => Some(KeypadKey::Digit(8)),
        57408 => Some(KeypadKey::Digit(9)),
        57409 => Some(KeypadKey::Decimal),
        57410 => Some(KeypadKey::Divide),
        57411 => Some(KeypadKey::Multiply),
        57412 => Some(KeypadKey::Subtract),
        57413 => Some(KeypadKey::Add),
        57414 => Some(KeypadKey::Enter),
        57415 => Some(KeypadKey::Equal),
        57416 => Some(KeypadKey::Comma),
        48..=57 if input.keypad => Some(KeypadKey::Digit((code - 48) as u8)),
        46 if input.keypad => Some(KeypadKey::Decimal),
        47 if input.keypad => Some(KeypadKey::Divide),
        42 if input.keypad => Some(KeypadKey::Multiply),
        45 if input.keypad => Some(KeypadKey::Subtract),
        43 if input.keypad => Some(KeypadKey::Add),
        KITTY_KEY_ENTER if input.keypad => Some(KeypadKey::Enter),
        61 if input.keypad => Some(KeypadKey::Equal),
        44 if input.keypad => Some(KeypadKey::Comma),
        _ => None,
    };
    if from_code.is_some() {
        return from_code;
    }
    let ch = input
        .text
        .as_ref()
        .and_then(|text| text.chars().next())?;
    match ch {
        '0'..='9' => Some(KeypadKey::Digit((ch as u32 - '0' as u32) as u8)),
        '.' => Some(KeypadKey::Decimal),
        '/' => Some(KeypadKey::Divide),
        '*' => Some(KeypadKey::Multiply),
        '-' => Some(KeypadKey::Subtract),
        '+' => Some(KeypadKey::Add),
        '\r' | '\n' => Some(KeypadKey::Enter),
        '=' => Some(KeypadKey::Equal),
        ',' => Some(KeypadKey::Comma),
        _ => None,
    }
}

pub(crate) fn is_special_key(code: u32) -> bool {
    matches!(
        code,
        KITTY_KEY_ESCAPE
            | KITTY_KEY_ENTER
            | KITTY_KEY_TAB
            | KITTY_KEY_BACKSPACE
            | KITTY_KEY_INSERT
            | KITTY_KEY_DELETE
            | KITTY_KEY_LEFT
            | KITTY_KEY_RIGHT
            | KITTY_KEY_UP
            | KITTY_KEY_DOWN
            | KITTY_KEY_PAGE_UP
            | KITTY_KEY_PAGE_DOWN
            | KITTY_KEY_HOME
            | KITTY_KEY_END
    ) || (57358..=57453).contains(&code)
}

pub(crate) enum KittyFunctional {
    Final(u8, u16),
    Tilde(u16),
}

pub(crate) fn kitty_functional_key(code: u32) -> Option<KittyFunctional> {
    use KittyFunctional::{Final, Tilde};
    const TILDE_F5_F12: [u16; 8] = [15, 17, 18, 19, 20, 21, 23, 24];
    Some(match code {
        KITTY_KEY_UP => Final(b'A', 1),
        KITTY_KEY_DOWN => Final(b'B', 1),
        KITTY_KEY_RIGHT => Final(b'C', 1),
        KITTY_KEY_LEFT => Final(b'D', 1),
        KITTY_KEY_HOME => Final(b'H', 1),
        KITTY_KEY_END => Final(b'F', 1),
        KITTY_KEY_F1 => Final(b'P', 1),
        KITTY_KEY_F2 => Final(b'Q', 1),
        KITTY_KEY_F3 => Tilde(13),
        KITTY_KEY_F4 => Final(b'S', 1),
        KITTY_KEY_INSERT => Tilde(2),
        KITTY_KEY_DELETE => Tilde(3),
        KITTY_KEY_PAGE_UP => Tilde(5),
        KITTY_KEY_PAGE_DOWN => Tilde(6),
        code if (KITTY_KEY_F1 + 4..=KITTY_KEY_F1 + 11).contains(&code) => {
            Tilde(TILDE_F5_F12[(code - (KITTY_KEY_F1 + 4)) as usize])
        }
        _ => return None,
    })
}

pub(crate) fn encode_kitty_key(input: &KeyInput, flags: u8) -> Vec<u8> {
    let event_num = match input.event_type {
        KeyEventType::Press => 1,
        KeyEventType::Repeat => 2,
        KeyEventType::Release => 3,
    };
    let report_events = flags & KITTY_KB_REPORT_EVENTS != 0;
    let needs_mods = input.mods != 0 || input.event_type != KeyEventType::Press || report_events;
    let modifier_field = || -> String {
        if !needs_mods {
            return String::new();
        }
        let mut field = format!("{}", 1 + input.mods as u16);
        if report_events {
            field.push(':');
            field.push_str(&event_num.to_string());
        }
        field
    };

    if let Some(functional) = kitty_functional_key(input.code) {
        return match functional {
            KittyFunctional::Final(final_byte, number) => {
                if !needs_mods {
                    vec![0x1b, b'[', final_byte]
                } else {
                    let mut seq = format!("\x1b[{number};{}", modifier_field());
                    seq.push(final_byte as char);
                    seq.into_bytes()
                }
            }
            KittyFunctional::Tilde(number) => {
                if !needs_mods {
                    format!("\x1b[{number}~").into_bytes()
                } else {
                    format!("\x1b[{number};{}~", modifier_field()).into_bytes()
                }
            }
        };
    }

    let mut seq = String::from("\x1b[");
    seq.push_str(&input.code.to_string());
    if flags & KITTY_KB_ALTERNATE_KEYS != 0
        && (input.shifted.is_some() || input.base_layout.is_some())
    {
        seq.push(':');
        if let Some(shifted) = input.shifted {
            seq.push_str(&shifted.to_string());
        }
        if let Some(base) = input.base_layout {
            seq.push(':');
            seq.push_str(&base.to_string());
        }
    }
    let mut wrote_modifiers = false;
    if needs_mods {
        seq.push(';');
        seq.push_str(&modifier_field());
        wrote_modifiers = true;
    }
    if flags & KITTY_KB_ASSOCIATED_TEXT != 0 && input.event_type != KeyEventType::Release {
        if let Some(text) = &input.text {
            if !text.is_empty() {
                if !wrote_modifiers {
                    seq.push_str(if report_events { ";1:1" } else { ";1" });
                }
                seq.push(';');
                for (i, ch) in text.chars().enumerate() {
                    if i > 0 {
                        seq.push(':');
                    }
                    seq.push_str(&(ch as u32).to_string());
                }
            }
        }
    }
    seq.push('u');
    seq.into_bytes()
}

pub(crate) fn encode_modify_other_keys(input: &KeyInput) -> Option<Vec<u8>> {
    if input.event_type == KeyEventType::Release {
        return None;
    }
    let mods = input.mods;
    let mut bits = 0u8;
    if mods & KITTY_MOD_SHIFT != 0 {
        bits |= 1;
    }
    if mods & KITTY_MOD_ALT != 0 {
        bits |= 2;
    }
    if mods & KITTY_MOD_CTRL != 0 {
        bits |= 4;
    }
    if mods & (KITTY_MOD_SUPER | KITTY_MOD_META | KITTY_MOD_HYPER) != 0 {
        bits |= 8;
    }
    if bits == 0 {
        return None;
    }
    let basic_special = matches!(
        input.code,
        KITTY_KEY_ESCAPE | KITTY_KEY_ENTER | KITTY_KEY_TAB | KITTY_KEY_BACKSPACE
    );
    let text_char = input.text.as_ref().and_then(|t| t.chars().next());
    let non_plain_mod = mods & (KITTY_MOD_CTRL | KITTY_MOD_ALT | KITTY_MOD_SUPER | KITTY_MOD_META | KITTY_MOD_HYPER) != 0;
    let ambiguous_printable = text_char.is_some_and(|c| !c.is_control()) && non_plain_mod;
    if !basic_special && !ambiguous_printable {
        return None;
    }
    let key = if input.code != 0 {
        input.code
    } else {
        text_char? as u32
    };
    Some(format!("\x1b[27;{};{}~", 1 + bits, key).into_bytes())
}

pub(crate) fn ctrl_byte(ch: char) -> Option<u8> {
    match ch {
        'a'..='z' => Some(ch as u8 - b'a' + 1),
        'A'..='Z' => Some(ch as u8 - b'A' + 1),
        '@' | ' ' | '2' => Some(0x00),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '/' | '7' => Some(0x1f),
        '8' | '?' => Some(0x7f),
        _ => None,
    }
}

pub(crate) fn legacy_special(code: u32, app_cursor: bool, mods: u8) -> Option<Vec<u8>> {
    let modifier = 1 + mods as u16;
    // Tilde-style keys (Insert/Delete/PageUp/PageDown/F5..F12).
    let tilde = match code {
        KITTY_KEY_INSERT => Some(2),
        KITTY_KEY_DELETE => Some(3),
        KITTY_KEY_PAGE_UP => Some(5),
        KITTY_KEY_PAGE_DOWN => Some(6),
        57368 => Some(15),
        57369 => Some(17),
        57370 => Some(18),
        57371 => Some(19),
        57372 => Some(20),
        57373 => Some(21),
        57374 => Some(23),
        57375 => Some(24),
        _ => None,
    };
    if let Some(number) = tilde {
        return Some(if mods == 0 {
            format!("\x1b[{number}~").into_bytes()
        } else {
            format!("\x1b[{number};{modifier}~").into_bytes()
        });
    }
    // F3 uses the tilde form so modified presses (e.g. Shift+F3) cannot
    // collide with a cursor position report (`CSI row ; col R`).
    if code == KITTY_KEY_F3 && mods != 0 {
        return Some(format!("\x1b[13;{modifier}~").into_bytes());
    }
    // SS3-style keys: F1..F4, cursor/home/end, and keypad commands.
    let final_byte = match code {
        57364 => b'P',
        57365 => b'Q',
        57366 => b'R',
        57367 => b'S',
        KITTY_KEY_UP => b'A',
        KITTY_KEY_DOWN => b'B',
        KITTY_KEY_RIGHT => b'C',
        KITTY_KEY_LEFT => b'D',
        KITTY_KEY_HOME => b'H',
        KITTY_KEY_END => b'F',
        _ => {
            if is_special_key(code)
                && !matches!(
                    code,
                    KITTY_KEY_ESCAPE | KITTY_KEY_ENTER | KITTY_KEY_TAB | KITTY_KEY_BACKSPACE
                )
            {
                // Functional keys such as locks, media keys, F13-F35 and
                // standalone modifiers have no legacy escape sequence; never
                // fall through to char::from_u32() and emit raw PUA bytes.
                return Some(Vec::new());
            }
            return None;
        }
    };
    let is_function_key = (57364..=57367).contains(&code);
    if mods != 0 {
        let mut out = format!("\x1b[1;{modifier}").into_bytes();
        out.push(final_byte);
        Some(out)
    } else if app_cursor || is_function_key {
        Some(vec![0x1b, b'O', final_byte])
    } else {
        Some(vec![0x1b, b'[', final_byte])
    }
}
