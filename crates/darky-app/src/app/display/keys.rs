use super::*;

impl App {
    pub(crate) fn display_key_event(&mut self, event: &KeyEvent) -> bool {
        if !self.display_active() {
            return false;
        }
        if self.active_is_rdp() {
            let pressed = event.state.is_pressed();
            if let PhysicalKey::Code(code) = event.physical_key {
                if let Some(evdev) = evdev_keycode(code) {
                    if let Some(tab) = self.tabs.get(self.active) {
                        if let Some(session) = tab.rdp.session.as_ref() {
                            session.key(evdev, pressed);
                        }
                    }
                    self.request_redraw();
                    return true;
                }
            }
            if pressed {
                if let Key::Character(text) = &event.logical_key {
                    if !text.is_empty()
                        && !self.modifiers.control_key()
                        && !self.modifiers.alt_key()
                    {
                        if let Some(tab) = self.tabs.get(self.active) {
                            if let Some(session) = tab.rdp.session.as_ref() {
                                session.text(text.to_string());
                            }
                        }
                        self.request_redraw();
                        return true;
                    }
                }
            }
            return false;
        }
        self.sync_display_modifiers();
        let Some(runtime) = crate::display::current() else {
            return false;
        };
        let pressed = event.state.is_pressed();
        if let PhysicalKey::Code(code) = event.physical_key {
            if let Some(evdev) = evdev_keycode(code) {
                runtime.handle().key(evdev, pressed);
                self.request_redraw();
                return true;
            }
        }
        if pressed {
            if let Key::Character(text) = &event.logical_key {
                if !text.is_empty()
                    && !self.modifiers.control_key()
                    && !self.modifiers.alt_key()
                {
                    runtime.handle().text_commit(text.to_string());
                    self.request_redraw();
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn display_mobile_key(
        &mut self,
        code: u32,
        text: Option<String>,
        extra_mods: u8,
    ) -> bool {
        if !self.display_active() {
            return false;
        }
        let key_evdev = kitty_evdev_key(code);
        self.display_mobile_evdev_key(key_evdev, text, extra_mods)
    }

    pub(crate) fn display_mobile_ascii_key(&mut self, ch: char) -> bool {
        let Some(evdev) = ascii_evdev_key(ch) else {
            return false;
        };
        self.display_mobile_evdev_key(Some(evdev), Some(ch.to_string()), 0)
    }

    pub(crate) fn display_mobile_evdev_key(
        &mut self,
        key_evdev: Option<u32>,
        text: Option<String>,
        extra_mods: u8,
    ) -> bool {
        if !self.display_active() {
            return false;
        }
        let extra_mods =
            extra_mods & (KITTY_MOD_SHIFT | KITTY_MOD_ALT | KITTY_MOD_CTRL | KITTY_MOD_SUPER);
        if self.active_is_rdp() {
            let Some(tab) = self.tabs.get(self.active) else {
                return false;
            };
            let Some(session) = tab.rdp.session.as_ref() else {
                return false;
            };
            if let Some(evdev) = key_evdev {
                let sequence = rdp_mobile_key_sequence(
                    evdev,
                    self.ui.mobile_ctrl,
                    self.ui.mobile_alt,
                    self.ui.mobile_shift,
                    self.ui.mobile_super,
                    extra_mods,
                );
                for (evdev, pressed) in sequence {
                    session.key(evdev, pressed);
                }
            } else {
                let mods = self.rdp_mobile_modifier_evdevs(extra_mods);
                for evdev in &mods {
                    session.key(*evdev, true);
                }
                if let Some(text) = text {
                    if !text.is_empty() {
                        session.text(text);
                    }
                }
                for evdev in mods.iter().rev() {
                    session.key(*evdev, false);
                }
            }
            self.request_redraw();
            return true;
        }
        self.sync_display_modifiers();
        let Some(runtime) = crate::display::current() else {
            return false;
        };
        if extra_mods != 0 {
            let depressed = self.display_depressed_mods(extra_mods);
            runtime.handle().modifiers(depressed, 0, 0, 0);
        }
        if let Some(evdev) = key_evdev {
            runtime.handle().key(evdev, true);
            runtime.handle().key(evdev, false);
        } else if let Some(text) = text {
            if !text.is_empty() {
                runtime.handle().text_commit(text);
            }
        }
        if extra_mods != 0 {
            self.sync_display_modifiers();
        }
        self.request_redraw();
        true
    }

    /// Send a fixed keybar combo (Alt+Tab, Ctrl+Alt+Del) to the active
    /// display surface without disturbing latched modifiers.
    pub(crate) fn display_mobile_combo(&mut self, combo: MobileKey) -> bool {
        if !self.display_active() {
            return false;
        }
        let Some(sequence) = mobile_combo_sequence(combo) else {
            return false;
        };
        if self.active_is_rdp() {
            let Some(tab) = self.tabs.get(self.active) else {
                return false;
            };
            let Some(session) = tab.rdp.session.as_ref() else {
                return false;
            };
            for (evdev, pressed) in sequence {
                session.key(*evdev, *pressed);
            }
            self.request_redraw();
            return true;
        }
        self.sync_display_modifiers();
        let Some(runtime) = crate::display::current() else {
            return false;
        };
        for (evdev, pressed) in sequence {
            runtime.handle().key(*evdev, *pressed);
        }
        self.request_redraw();
        true
    }

    pub(crate) fn display_ime_commit(&mut self, text: &str) -> bool {
        if !self.display_active() {
            return false;
        }
        if self.active_is_rdp() {
            let Some(tab) = self.tabs.get(self.active) else {
                return false;
            };
            let Some(session) = tab.rdp.session.as_ref() else {
                return false;
            };
            session.text(text.to_string());
            self.request_redraw();
            return true;
        }
        if let Some(runtime) = crate::display::current() {
            runtime.handle().text_commit(text.to_string());
            self.request_redraw();
            return true;
        }
        false
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn display_ime_preedit(&mut self, text: &str) -> bool {
        if !self.display_active() {
            return false;
        }
        if self.active_is_rdp() {
            return self.tabs.get(self.active).is_some_and(|tab| tab.rdp.session.is_some());
        }
        if let Some(runtime) = crate::display::current() {
            let count = text.chars().count() as i32;
            runtime
                .handle()
                .text_preedit(text.to_string(), count, count);
            self.request_redraw();
            return true;
        }
        false
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn display_ime_delete(&mut self, before: i32, after: i32) -> bool {
        if !self.display_active() {
            return false;
        }
        if self.active_is_rdp() {
            let Some(tab) = self.tabs.get(self.active) else {
                return false;
            };
            let Some(session) = tab.rdp.session.as_ref() else {
                return false;
            };
            let before = before.clamp(0, 128);
            let after = after.clamp(0, 128);
            for _ in 0..before {
                session.key(14, true);
                session.key(14, false);
            }
            for _ in 0..after {
                session.key(111, true);
                session.key(111, false);
            }
            self.request_redraw();
            return true;
        }
        if let Some(runtime) = crate::display::current() {
            runtime
                .handle()
                .text_delete_surrounding(before.clamp(0, 128) as u32, after.clamp(0, 128) as u32);
            self.request_redraw();
            return true;
        }
        false
    }

    pub(super) fn rdp_mobile_modifier_evdevs(&self, extra_mods: u8) -> Vec<u32> {
        let mut mods = Vec::new();
        if self.ui.mobile_ctrl || extra_mods & KITTY_MOD_CTRL != 0 {
            mods.push(29);
        }
        if self.ui.mobile_alt || extra_mods & KITTY_MOD_ALT != 0 {
            mods.push(56);
        }
        if self.ui.mobile_shift || extra_mods & KITTY_MOD_SHIFT != 0 {
            mods.push(42);
        }
        if self.ui.mobile_super || extra_mods & KITTY_MOD_SUPER != 0 {
            mods.push(125);
        }
        mods
    }

    pub(super) fn display_depressed_mods(&self, extra_mods: u8) -> u32 {
        let mods = self.modifiers;
        let mut depressed = 0u32;
        if mods.shift_key() || self.ui.mobile_shift || extra_mods & KITTY_MOD_SHIFT != 0 {
            depressed |= 1;
        }
        if mods.control_key() || self.ui.mobile_ctrl || extra_mods & KITTY_MOD_CTRL != 0 {
            depressed |= 4;
        }
        if mods.alt_key() || self.ui.mobile_alt || extra_mods & KITTY_MOD_ALT != 0 {
            depressed |= 8;
        }
        if mods.meta_key() || self.ui.mobile_super || extra_mods & KITTY_MOD_SUPER != 0 {
            depressed |= 64;
        }
        depressed
    }

    pub(super) fn rdp_send_pointer_at_current(&self, button: RdpMouseButton, pressed: bool) -> bool {
        let Some(tab) = self.tabs.get(self.active) else {
            return false;
        };
        let Some(session) = tab.rdp.session.as_ref() else {
            return false;
        };
        let frame = session.frame_store().snapshot();
        let px = rdp_pixel_coord(tab.display.pointer[0], frame.width);
        let py = rdp_pixel_coord(tab.display.pointer[1], frame.height);
        session.mouse_button(button, pressed, px, py);
        true
    }

    pub(super) fn rdp_send_wheel_at_current(&self, units: i16) -> bool {
        let Some(tab) = self.tabs.get(self.active) else {
            return false;
        };
        let Some(session) = tab.rdp.session.as_ref() else {
            return false;
        };
        let frame = session.frame_store().snapshot();
        let px = rdp_pixel_coord(tab.display.pointer[0], frame.width);
        let py = rdp_pixel_coord(tab.display.pointer[1], frame.height);
        session.mouse_wheel(units, px, py);
        true
    }
}


/// Evdev codes for kitty modifier bits, in a stable press order.
pub(super) fn kitty_modifier_evdevs(mods: u8) -> Vec<u32> {
    let mut evdevs = Vec::new();
    if mods & KITTY_MOD_CTRL != 0 {
        evdevs.push(29);
    }
    if mods & KITTY_MOD_ALT != 0 {
        evdevs.push(56);
    }
    if mods & KITTY_MOD_SHIFT != 0 {
        evdevs.push(42);
    }
    if mods & KITTY_MOD_SUPER != 0 {
        evdevs.push(125);
    }
    evdevs
}

/// Resolve a single committed ASCII character to an evdev keycode.
pub(super) fn ascii_evdev_key(ch: char) -> Option<u32> {
    if !ch.is_ascii() {
        return None;
    }
    let lower = ch.to_ascii_lowercase();
    Some(match lower {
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
        '1' => 2,
        '2' => 3,
        '3' => 4,
        '4' => 5,
        '5' => 6,
        '6' => 7,
        '7' => 8,
        '8' => 9,
        '9' => 10,
        '0' => 11,
        '-' => 12,
        '=' => 13,
        '[' => 26,
        ']' => 27,
        ';' => 39,
        '\'' => 40,
        '`' => 41,
        '\\' => 43,
        ',' => 51,
        '.' => 52,
        '/' => 53,
        ' ' => 57,
        '\t' => 15,
        _ => return None,
    })
}

/// Build a deterministic modifier + key press/release evdev sequence for RDP.
pub(super) fn rdp_mobile_key_sequence(
    key_evdev: u32,
    latched_ctrl: bool,
    latched_alt: bool,
    latched_shift: bool,
    latched_super: bool,
    extra_mods: u8,
) -> Vec<(u32, bool)> {
    let mut mask = extra_mods & (KITTY_MOD_CTRL | KITTY_MOD_ALT | KITTY_MOD_SHIFT | KITTY_MOD_SUPER);
    if latched_ctrl {
        mask |= KITTY_MOD_CTRL;
    }
    if latched_alt {
        mask |= KITTY_MOD_ALT;
    }
    if latched_shift {
        mask |= KITTY_MOD_SHIFT;
    }
    if latched_super {
        mask |= KITTY_MOD_SUPER;
    }
    let mods = kitty_modifier_evdevs(mask);
    let mut sequence = Vec::with_capacity(mods.len() * 2 + 2);
    for evdev in &mods {
        sequence.push((*evdev, true));
    }
    sequence.push((key_evdev, true));
    sequence.push((key_evdev, false));
    for evdev in mods.iter().rev() {
        sequence.push((*evdev, false));
    }
    sequence
}

/// Evdev press/release sequence for keybar combo actions.
pub(super) fn mobile_combo_sequence(combo: MobileKey) -> Option<&'static [(u32, bool)]> {
    match combo {
        MobileKey::AltTab => Some(&[(56, true), (15, true), (15, false), (56, false)]),
        MobileKey::CtrlAltDel => Some(&[
            (29, true),
            (56, true),
            (111, true),
            (111, false),
            (56, false),
            (29, false),
        ]),
        _ => None,
    }
}

pub(super) fn evdev_keycode(code: KeyCode) -> Option<u32> {
    use KeyCode::*;
    Some(match code {
        Escape => 1,
        Digit1 => 2,
        Digit2 => 3,
        Digit3 => 4,
        Digit4 => 5,
        Digit5 => 6,
        Digit6 => 7,
        Digit7 => 8,
        Digit8 => 9,
        Digit9 => 10,
        Digit0 => 11,
        Minus => 12,
        Equal => 13,
        Backspace => 14,
        Tab => 15,
        KeyQ => 16,
        KeyW => 17,
        KeyE => 18,
        KeyR => 19,
        KeyT => 20,
        KeyY => 21,
        KeyU => 22,
        KeyI => 23,
        KeyO => 24,
        KeyP => 25,
        BracketLeft => 26,
        BracketRight => 27,
        Enter => 28,
        ControlLeft => 29,
        KeyA => 30,
        KeyS => 31,
        KeyD => 32,
        KeyF => 33,
        KeyG => 34,
        KeyH => 35,
        KeyJ => 36,
        KeyK => 37,
        KeyL => 38,
        Semicolon => 39,
        Quote => 40,
        Backquote => 41,
        ShiftLeft => 42,
        Backslash => 43,
        KeyZ => 44,
        KeyX => 45,
        KeyC => 46,
        KeyV => 47,
        KeyB => 48,
        KeyN => 49,
        KeyM => 50,
        Comma => 51,
        Period => 52,
        Slash => 53,
        ShiftRight => 54,
        NumpadMultiply => 55,
        AltLeft => 56,
        Space => 57,
        CapsLock => 58,
        F1 => 59,
        F2 => 60,
        F3 => 61,
        F4 => 62,
        F5 => 63,
        F6 => 64,
        F7 => 65,
        F8 => 66,
        F9 => 67,
        F10 => 68,
        NumLock => 69,
        ScrollLock => 70,
        Numpad7 => 71,
        Numpad8 => 72,
        Numpad9 => 73,
        NumpadSubtract => 74,
        Numpad4 => 75,
        Numpad5 => 76,
        Numpad6 => 77,
        NumpadAdd => 78,
        Numpad1 => 79,
        Numpad2 => 80,
        Numpad3 => 81,
        Numpad0 => 82,
        NumpadDecimal => 83,
        IntlBackslash => 86,
        F11 => 87,
        F12 => 88,
        IntlRo => 89,
        Convert => 92,
        NumpadEnter => 96,
        ControlRight => 97,
        NumpadDivide => 98,
        PrintScreen => 99,
        AltRight => 100,
        Home => 102,
        ArrowUp => 103,
        PageUp => 104,
        ArrowLeft => 105,
        ArrowRight => 106,
        End => 107,
        ArrowDown => 108,
        PageDown => 109,
        Insert => 110,
        Delete => 111,
        AudioVolumeMute => 113,
        AudioVolumeDown => 114,
        AudioVolumeUp => 115,
        NumpadEqual => 117,
        Pause => 119,
        NumpadComma => 121,
        IntlYen => 124,
        MetaLeft => 125,
        MetaRight => 126,
        ContextMenu => 127,
        _ => return None,
    })
}

pub(super) fn kitty_evdev_key(code: u32) -> Option<u32> {
    use darky_term::terminal::*;
    Some(match code {
        KITTY_KEY_ESCAPE => 1,
        KITTY_KEY_TAB => 15,
        KITTY_KEY_ENTER => 28,
        // Kitty encodes Backspace as 127 (and Delete as 57349).
        KITTY_KEY_BACKSPACE => 14,
        KITTY_KEY_INSERT => 110,
        KITTY_KEY_DELETE => 111,
        KITTY_KEY_LEFT => 105,
        KITTY_KEY_RIGHT => 106,
        KITTY_KEY_UP => 103,
        KITTY_KEY_DOWN => 108,
        KITTY_KEY_PAGE_UP => 104,
        KITTY_KEY_PAGE_DOWN => 109,
        KITTY_KEY_HOME => 102,
        KITTY_KEY_END => 107,
        KITTY_KEY_F1 => 59,
        KITTY_KEY_F2 => 60,
        KITTY_KEY_F3 => 61,
        KITTY_KEY_F4 => 62,
        // Kitty F5..F12 constants are not exported by darky-term yet; the
        // keybar uses kitty numeric values 57368..57375 for them.
        57368 => 63,
        57369 => 64,
        57370 => 65,
        57371 => 66,
        57372 => 67,
        57373 => 68,
        57374 => 87,
        57375 => 88,
        KITTY_KEY_LEFT_SHIFT => 42,
        KITTY_KEY_RIGHT_SHIFT => 54,
        KITTY_KEY_LEFT_CONTROL => 29,
        KITTY_KEY_RIGHT_CONTROL => 97,
        KITTY_KEY_LEFT_ALT => 56,
        KITTY_KEY_RIGHT_ALT => 100,
        KITTY_KEY_LEFT_SUPER => 125,
        KITTY_KEY_RIGHT_SUPER => 126,
        _ => return None,
    })
}
