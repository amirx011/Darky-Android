use super::*;
use super::protocol::*;

pub(super) enum TextEvent {
    Commit(String),
    Preedit {
        text: String,
        cursor_begin: i32,
        cursor_end: i32,
    },
    Delete {
        before: u32,
        after: u32,
    },
}

impl ServerState {
    pub(super) fn text_input_event(&mut self, event: TextEvent) {
        let Some(surface_id) = self.focused_surface else {
            return;
        };
        let Some(owner) = self.surfaces.get(&surface_id).map(|s| s.owner_client) else {
            return;
        };
        let surface_obj = self
            .surfaces
            .get(&surface_id)
            .map(|s| s.object_id)
            .unwrap_or(0);
        let targets: Vec<(u64, u32)> = self
            .clients
            .get(&owner)
            .map(|client| {
                client
                    .objects
                    .iter()
                    .filter_map(|(&obj_id, obj)| match obj {
                        Object::TextInput {
                            enabled: true,
                            surface_obj: Some(obj),
                            ..
                        } if *obj == surface_obj => Some((owner, obj_id)),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        if targets.is_empty() {
            self.text_input_key_fallback(event);
            return;
        }
        // A client with an active text-input-v3 object renders its own
        // preedit; drop any keyboard-synthesized composing text tracked for a
        // previous fallback client.
        self.fallback_preedit.clear();
        let serial = self.next_serial();
        for (cid, obj) in targets {
            match &event {
                TextEvent::Commit(text) => {
                    let mut w = ArgWriter::new();
                    w.string("").i32(0).i32(0);
                    self.client_send(cid, obj, 2, w);
                    let mut w = ArgWriter::new();
                    w.string(text);
                    self.client_send(cid, obj, 3, w);
                }
                TextEvent::Preedit {
                    text,
                    cursor_begin,
                    cursor_end,
                } => {
                    let mut w = ArgWriter::new();
                    w.string(text).i32(*cursor_begin).i32(*cursor_end);
                    self.client_send(cid, obj, 2, w);
                }
                TextEvent::Delete { before, after } => {
                    let mut w = ArgWriter::new();
                    w.u32(*before).u32(*after);
                    self.client_send(cid, obj, 4, w);
                }
            }
            let mut w = ArgWriter::new();
            w.u32(serial);
            self.client_send(cid, obj, 5, w);
        }
    }

    /// Clients without an enabled `zwp_text_input_v3` (kitty/GLFW, X11 apps,
    /// weston-terminal) expect IME text through `wl_keyboard` key events.
    /// Synthesize US-layout key taps when no text-input target owns focus.
    ///
    /// Composing (preedit) text is mirrored live so the user sees what they
    /// type before committing; each update patches the previously synthesized
    /// text with backspaces and new key taps, and commit only types the
    /// difference instead of duplicating the composing text.
    fn text_input_key_fallback(&mut self, event: TextEvent) {
        match event {
            TextEvent::Commit(text) => {
                let desired = keyboard_fallback_text(&text);
                let current = std::mem::take(&mut self.fallback_preedit);
                self.replace_fallback_text(&current, &desired);
                self.fallback_preedit.clear();
            }
            TextEvent::Delete { before, after } => {
                // A deletion cancels any composing text tracked in the fallback.
                let current = std::mem::take(&mut self.fallback_preedit);
                self.replace_fallback_text(&current, "");
                for _ in 0..before.min(128) {
                    self.synthesize_key_tap(14, false);
                }
                for _ in 0..after.min(128) {
                    self.synthesize_key_tap(111, false);
                }
            }
            TextEvent::Preedit { text, .. } => {
                let desired = keyboard_fallback_text(&text);
                let current = std::mem::take(&mut self.fallback_preedit);
                self.replace_fallback_text(&current, &desired);
                self.fallback_preedit = desired;
            }
        }
    }

    /// Patch the synthesized composing text from `current` to `desired` using
    /// Backspace for the changed suffix and US-layout taps for the new suffix.
    fn replace_fallback_text(&mut self, current: &str, desired: &str) {
        let common = current
            .chars()
            .zip(desired.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let remove = current.chars().count().saturating_sub(common);
        for _ in 0..remove {
            self.synthesize_key_tap(14, false);
        }
        for ch in desired.chars().skip(common) {
            if let Some((keycode, shift)) = ascii_text_key(ch) {
                self.synthesize_key_tap(keycode, shift);
            }
        }
    }

    /// Drop keyboard-synthesized preedit when focus moves to another surface.
    pub(super) fn clear_fallback_preedit(&mut self) {
        let current = std::mem::take(&mut self.fallback_preedit);
        if !current.is_empty() {
            self.replace_fallback_text(&current, "");
        }
    }

    fn synthesize_key_tap(&mut self, keycode: u32, shift: bool) {
        let saved = self.modifiers;
        if shift {
            self.modifiers.0 |= 1;
            self.send_focused_modifiers();
            self.key_event(42, true);
        }
        self.key_event(keycode, true);
        self.key_event(keycode, false);
        if shift {
            self.key_event(42, false);
            self.modifiers = saved;
            self.send_focused_modifiers();
        }
    }

    fn send_focused_modifiers(&mut self) {
        let serial = self.next_serial();
        let targets = self.focused_keyboards();
        for (cid, obj) in targets {
            self.send_keyboard_modifiers_to(cid, obj, serial);
        }
    }
}

/// Keep only characters representable through synthesized US-layout keys.
fn keyboard_fallback_text(text: &str) -> String {
    text.chars()
        .filter(|ch| ascii_text_key(*ch).is_some())
        .collect()
}

/// Resolve a committed character to a US-layout evdev keycode and whether
/// Shift is required to produce it.
fn ascii_text_key(ch: char) -> Option<(u32, bool)> {
    let (keycode, shift) = match ch {
        'a'..='z' => (letter_evdev(ch), false),
        'A'..='Z' => (letter_evdev(ch.to_ascii_lowercase()), true),
        '1'..='9' => (ch as u32 - '1' as u32 + 2, false),
        '0' => (11, false),
        '!' => (2, true),
        '@' => (3, true),
        '#' => (4, true),
        '$' => (5, true),
        '%' => (6, true),
        '^' => (7, true),
        '&' => (8, true),
        '*' => (9, true),
        '(' => (10, true),
        ')' => (11, true),
        '-' => (12, false),
        '_' => (12, true),
        '=' => (13, false),
        '+' => (13, true),
        '[' => (26, false),
        '{' => (26, true),
        ']' => (27, false),
        '}' => (27, true),
        ';' => (39, false),
        ':' => (39, true),
        '\'' => (40, false),
        '"' => (40, true),
        '`' => (41, false),
        '~' => (41, true),
        '\\' => (43, false),
        '|' => (43, true),
        ',' => (51, false),
        '<' => (51, true),
        '.' => (52, false),
        '>' => (52, true),
        '/' => (53, false),
        '?' => (53, true),
        ' ' => (57, false),
        '\t' => (15, false),
        '\n' | '\r' => (28, false),
        '\x08' | '\x7f' => (14, false),
        '\x1b' => (1, false),
        _ => return None,
    };
    Some((keycode, shift))
}

fn letter_evdev(ch: char) -> u32 {
    match ch {
        'a' => 30,
        'b' => 48,
        'c' => 46,
        'd' => 32,
        'e' => 18,
        'f' => 33,
        'g' => 34,
        'h' => 35,
        'i' => 23,
        'j' => 36,
        'k' => 37,
        'l' => 38,
        'm' => 50,
        'n' => 49,
        'o' => 24,
        'p' => 25,
        'q' => 16,
        'r' => 19,
        's' => 31,
        't' => 20,
        'u' => 22,
        'v' => 47,
        'w' => 17,
        'x' => 45,
        'y' => 21,
        'z' => 44,
        _ => unreachable!("letter_evdev is only called with a-z"),
    }
}

