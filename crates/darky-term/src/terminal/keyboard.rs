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
                    KITTY_KEY_BACKSPACE => return vec![0x7f],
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
        if let Some(text) = &input.text {
            if !text.is_empty() && !(input.mods & (KITTY_MOD_CTRL | KITTY_MOD_ALT) != 0) {
                return text.as_bytes().to_vec();
            }
        }
        // Legacy encoding.
        let code = input.code;
        if let Some(seq) = legacy_special(code, self.app_cursor_keys, input.mods) {
            return seq;
        }
        if let Some(ch) = input.text.as_ref().and_then(|t| t.chars().next()) {
            if input.mods & KITTY_MOD_CTRL != 0 {
                if let Some(byte) = ctrl_byte(ch) {
                    return if input.mods & KITTY_MOD_ALT != 0 {
                        vec![0x1b, byte]
                    } else {
                        vec![byte]
                    };
                }
            }
            let mut out = Vec::new();
            if input.mods & KITTY_MOD_ALT != 0 {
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
        if input.mods & KITTY_MOD_ALT != 0 {
            vec![0x1b]
        } else {
            Vec::new()
        }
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
    ) || (57364..=57375).contains(&code)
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

    // F3 is special-cased so its unmodified press is not confused with a
    // cursor position report (`CSI row ; col R`).
    if input.code == KITTY_KEY_F3 {
        if !needs_mods {
            return b"\x1b[13~".to_vec();
        }
        let mut seq = String::from("\x1b[1");
        if needs_mods {
            seq.push(';');
            seq.push_str(&modifier_field());
        }
        seq.push('R');
        return seq.into_bytes();
    }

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
    // SS3-style keys: F1..F4 and cursor/home/end in application mode.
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
        _ => return None,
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
