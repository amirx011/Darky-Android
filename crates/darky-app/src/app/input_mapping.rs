use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MouseReport {
    Press,
    Release,
    Motion,
}

pub(crate) fn mouse_button_code(button: Option<MouseButton>) -> Option<u8> {
    match button {
        Some(MouseButton::Left) => Some(0),
        Some(MouseButton::Middle) => Some(1),
        Some(MouseButton::Right) => Some(2),
        _ => None,
    }
}

/// Text selection and top-bar dragging are strictly left-button gestures;
/// right- and middle-clicks must never arm `selection_drag`.
pub(crate) fn gesture_starts_selection(button: Option<MouseButton>) -> bool {
    button == Some(MouseButton::Left)
}

pub(crate) fn mouse_button_from_code(code: u8) -> Option<MouseButton> {
    match code {
        0 => Some(MouseButton::Left),
        1 => Some(MouseButton::Middle),
        2 => Some(MouseButton::Right),
        _ => None,
    }
}

pub(crate) fn encode_mouse(
    term: &Terminal,
    button: u8,
    kind: MouseReport,
    col: usize,
    row: usize,
    mods: ModifiersState,
) -> Option<Vec<u8>> {
    let mut cb = button;
    let mut release_legacy = false;
    match kind {
        MouseReport::Motion => cb += 32,
        MouseReport::Release => {
            if !matches!(
                term.mouse_encoding,
                MouseEncoding::Sgr | MouseEncoding::SgrPixel
            ) {
                release_legacy = true;
            }
        }
        MouseReport::Press => {}
    }
    if release_legacy {
        cb = 3;
    }
    if mods.shift_key() {
        cb += 4;
    }
    if mods.alt_key() {
        cb += 8;
    }
    if mods.control_key() {
        cb += 16;
    }
    let limit = if term.mouse_encoding == MouseEncoding::SgrPixel {
        u16::MAX as usize
    } else {
        2047
    };
    let x = (col as u32 + 1).min(limit as u32) as usize;
    let y = (row as u32 + 1).min(limit as u32) as usize;
    match term.mouse_encoding {
        MouseEncoding::Sgr | MouseEncoding::SgrPixel => {
            let suffix = if kind == MouseReport::Release {
                'm'
            } else {
                'M'
            };
            Some(format!("\x1b[<{cb};{x};{y}{suffix}").into_bytes())
        }
        MouseEncoding::Urxvt => {
            let value = 32 + cb as u32;
            Some(format!("\x1b[{value};{x};{y}M").into_bytes())
        }
        MouseEncoding::X10 => {
            let mut out = vec![0x1b, b'[', b'M'];
            out.push(32u8.saturating_add(cb));
            out.push((32 + x).min(255) as u8);
            out.push((32 + y).min(255) as u8);
            Some(out)
        }
        MouseEncoding::Utf8 => {
            let mut out = vec![0x1b, b'[', b'M'];
            for value in [32 + cb as u32, 32 + x as u32, 32 + y as u32] {
                if let Some(ch) = char::from_u32(value.min(0x10FFFF)) {
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
            }
            Some(out)
        }
    }
}

pub(crate) fn wheel_lines(delta: MouseScrollDelta) -> f32 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => y,
        MouseScrollDelta::PixelDelta(pos) => {
            let y = pos.y as f32;
            if y.abs() < 1.0 {
                0.0
            } else {
                y / 48.0
            }
        }
        _ => 0.0,
    }
}

/// Rows per wheel notch, in the same sign convention as winit: positive
/// values mean the content moves down (revealing older scrollback).
pub(crate) const WHEEL_ROWS_PER_LINE: f32 = 3.0;

/// Convert a wheel/touchpad scroll delta into fractional scrollback rows.
pub(crate) fn wheel_scroll_rows(delta: MouseScrollDelta, cell_h: f32) -> f32 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => y * WHEEL_ROWS_PER_LINE,
        MouseScrollDelta::PixelDelta(pos) => {
            let h = if cell_h.is_finite() && cell_h > 0.0 {
                cell_h
            } else {
                16.0
            };
            pos.y as f32 / h
        }
        _ => 0.0,
    }
}

/// Apply a fractional row delta to the integer scroll offset, carrying the
/// remainder into the next event so touchpad scrolling never gets rounded
/// away to zero.
pub(crate) fn apply_scroll_rows(
    current: usize,
    max: usize,
    remainder: f32,
    delta_rows: f32,
) -> (usize, f32) {
    if !delta_rows.is_finite() {
        return (current, 0.0);
    }
    let remainder = if remainder.is_finite() {
        remainder
    } else {
        0.0
    };
    let total = remainder + delta_rows;
    let whole = total.trunc();
    let target = current as f32 + whole;
    if target < 0.0 {
        (0, 0.0)
    } else if target > max as f32 {
        (max, 0.0)
    } else {
        (target as usize, total - whole)
    }
}

pub(crate) fn physical_base_char(code: KeyCode) -> Option<char> {
    use KeyCode::*;
    Some(match code {
        KeyA => 'a',
        KeyB => 'b',
        KeyC => 'c',
        KeyD => 'd',
        KeyE => 'e',
        KeyF => 'f',
        KeyG => 'g',
        KeyH => 'h',
        KeyI => 'i',
        KeyJ => 'j',
        KeyK => 'k',
        KeyL => 'l',
        KeyM => 'm',
        KeyN => 'n',
        KeyO => 'o',
        KeyP => 'p',
        KeyQ => 'q',
        KeyR => 'r',
        KeyS => 's',
        KeyT => 't',
        KeyU => 'u',
        KeyV => 'v',
        KeyW => 'w',
        KeyX => 'x',
        KeyY => 'y',
        KeyZ => 'z',
        Digit0 => '0',
        Digit1 => '1',
        Digit2 => '2',
        Digit3 => '3',
        Digit4 => '4',
        Digit5 => '5',
        Digit6 => '6',
        Digit7 => '7',
        Digit8 => '8',
        Digit9 => '9',
        Backquote => '`',
        Minus => '-',
        Equal => '=',
        BracketLeft => '[',
        BracketRight => ']',
        Backslash => '\\',
        Semicolon => ';',
        Quote => '\'',
        Comma => ',',
        Period => '.',
        Slash => '/',
        IntlBackslash => '\\',
        Space => ' ',
        _ => return None,
    })
}

pub(crate) fn numpad_kitty_code(code: KeyCode) -> Option<u32> {
    use KeyCode::*;
    Some(match code {
        Numpad0 => 57399,
        Numpad1 => 57400,
        Numpad2 => 57401,
        Numpad3 => 57402,
        Numpad4 => 57403,
        Numpad5 => 57404,
        Numpad6 => 57405,
        Numpad7 => 57406,
        Numpad8 => 57407,
        Numpad9 => 57408,
        NumpadDecimal => 57409,
        NumpadDivide => 57410,
        NumpadMultiply => 57411,
        NumpadSubtract => 57412,
        NumpadAdd => 57413,
        NumpadEnter => 57414,
        NumpadEqual => 57415,
        NumpadComma => 57416,
        _ => return None,
    })
}

#[allow(deprecated)]
pub(crate) fn named_to_kitty(key: NamedKey, location: KeyLocation) -> Option<u32> {
    let right = location == KeyLocation::Right;
    Some(match key {
        NamedKey::Shift => {
            if right {
                KITTY_KEY_RIGHT_SHIFT
            } else {
                KITTY_KEY_LEFT_SHIFT
            }
        }
        NamedKey::Control => {
            if right {
                KITTY_KEY_RIGHT_CONTROL
            } else {
                KITTY_KEY_LEFT_CONTROL
            }
        }
        NamedKey::Alt => {
            if right {
                KITTY_KEY_RIGHT_ALT
            } else {
                KITTY_KEY_LEFT_ALT
            }
        }
        NamedKey::Meta => {
            if right {
                KITTY_KEY_RIGHT_META
            } else {
                KITTY_KEY_LEFT_META
            }
        }
        NamedKey::Super => {
            if right {
                KITTY_KEY_RIGHT_SUPER
            } else {
                KITTY_KEY_LEFT_SUPER
            }
        }
        NamedKey::Hyper => {
            if right {
                KITTY_KEY_RIGHT_HYPER
            } else {
                KITTY_KEY_LEFT_HYPER
            }
        }
        NamedKey::AltGraph => KITTY_KEY_ISO_LEVEL5_SHIFT,
        NamedKey::CapsLock => KITTY_KEY_CAPS_LOCK,
        NamedKey::ScrollLock => KITTY_KEY_SCROLL_LOCK,
        NamedKey::NumLock => KITTY_KEY_NUM_LOCK,
        NamedKey::PrintScreen => KITTY_KEY_PRINT_SCREEN,
        NamedKey::Pause => KITTY_KEY_PAUSE,
        NamedKey::ContextMenu => KITTY_KEY_MENU,
        NamedKey::MediaPlay => KITTY_KEY_MEDIA_PLAY,
        NamedKey::MediaPause => KITTY_KEY_MEDIA_PAUSE,
        NamedKey::MediaPlayPause => KITTY_KEY_MEDIA_PLAY_PAUSE,
        NamedKey::MediaRewind => KITTY_KEY_MEDIA_REWIND,
        NamedKey::MediaStop => KITTY_KEY_MEDIA_STOP,
        NamedKey::MediaFastForward => KITTY_KEY_MEDIA_FAST_FORWARD,
        NamedKey::MediaTrackNext => KITTY_KEY_MEDIA_TRACK_NEXT,
        NamedKey::MediaTrackPrevious => KITTY_KEY_MEDIA_TRACK_PREVIOUS,
        NamedKey::MediaRecord => KITTY_KEY_MEDIA_RECORD,
        NamedKey::Escape => KITTY_KEY_ESCAPE,
        NamedKey::Enter => KITTY_KEY_ENTER,
        NamedKey::Tab => KITTY_KEY_TAB,
        NamedKey::Backspace => KITTY_KEY_BACKSPACE,
        NamedKey::Insert => KITTY_KEY_INSERT,
        NamedKey::Delete => KITTY_KEY_DELETE,
        NamedKey::ArrowLeft => KITTY_KEY_LEFT,
        NamedKey::ArrowRight => KITTY_KEY_RIGHT,
        NamedKey::ArrowUp => KITTY_KEY_UP,
        NamedKey::ArrowDown => KITTY_KEY_DOWN,
        NamedKey::PageUp => KITTY_KEY_PAGE_UP,
        NamedKey::PageDown => KITTY_KEY_PAGE_DOWN,
        NamedKey::Home => KITTY_KEY_HOME,
        NamedKey::End => KITTY_KEY_END,
        NamedKey::F1 => KITTY_KEY_F1,
        NamedKey::F2 => KITTY_KEY_F1 + 1,
        NamedKey::F3 => KITTY_KEY_F1 + 2,
        NamedKey::F4 => KITTY_KEY_F1 + 3,
        NamedKey::F5 => KITTY_KEY_F1 + 4,
        NamedKey::F6 => KITTY_KEY_F1 + 5,
        NamedKey::F7 => KITTY_KEY_F1 + 6,
        NamedKey::F8 => KITTY_KEY_F1 + 7,
        NamedKey::F9 => KITTY_KEY_F1 + 8,
        NamedKey::F10 => KITTY_KEY_F1 + 9,
        NamedKey::F11 => KITTY_KEY_F1 + 10,
        NamedKey::F12 => KITTY_KEY_F1 + 11,
        NamedKey::F13 => KITTY_KEY_F1 + 12,
        NamedKey::F14 => KITTY_KEY_F1 + 13,
        NamedKey::F15 => KITTY_KEY_F1 + 14,
        NamedKey::F16 => KITTY_KEY_F1 + 15,
        NamedKey::F17 => KITTY_KEY_F1 + 16,
        NamedKey::F18 => KITTY_KEY_F1 + 17,
        NamedKey::F19 => KITTY_KEY_F1 + 18,
        NamedKey::F20 => KITTY_KEY_F1 + 19,
        NamedKey::F21 => KITTY_KEY_F1 + 20,
        NamedKey::F22 => KITTY_KEY_F1 + 21,
        NamedKey::F23 => KITTY_KEY_F1 + 22,
        NamedKey::F24 => KITTY_KEY_F1 + 23,
        NamedKey::F25 => KITTY_KEY_F1 + 24,
        NamedKey::F26 => KITTY_KEY_F1 + 25,
        NamedKey::F27 => KITTY_KEY_F1 + 26,
        NamedKey::F28 => KITTY_KEY_F1 + 27,
        NamedKey::F29 => KITTY_KEY_F1 + 28,
        NamedKey::F30 => KITTY_KEY_F1 + 29,
        NamedKey::F31 => KITTY_KEY_F1 + 30,
        NamedKey::F32 => KITTY_KEY_F1 + 31,
        NamedKey::F33 => KITTY_KEY_F1 + 32,
        NamedKey::F34 => KITTY_KEY_F1 + 33,
        NamedKey::F35 => KITTY_KEY_F1 + 34,
        _ => return None,
    })
}

pub(crate) fn build_key_input(
    event: &KeyEvent,
    mods: ModifiersState,
    kitty_active: bool,
) -> KeyInput {
    let shift = mods.shift_key();
    let ctrl = mods.control_key();
    let alt = mods.alt_key();
    let meta = mods.meta_key();
    let mut kitty_mods = 0u8;
    if shift {
        kitty_mods |= KITTY_MOD_SHIFT;
    }
    if alt {
        kitty_mods |= KITTY_MOD_ALT;
    }
    if ctrl {
        kitty_mods |= KITTY_MOD_CTRL;
    }
    if meta {
        kitty_mods |= KITTY_MOD_SUPER;
    }

    let pk = match event.physical_key {
        PhysicalKey::Code(code) => Some(code),
        PhysicalKey::Unidentified(_) => None,
    };
    let keypad = event.location == KeyLocation::Numpad;
    let unmod_char = match &event.key_without_modifiers {
        Key::Character(s) => s.chars().next(),
        _ => None,
    };
    let logical_named = match &event.logical_key {
        Key::Named(named) => Some(*named),
        // Android's KeyCharacterMap reports Enter/Tab/Escape/Backspace as
        // control characters, so winit surfaces them as `Character("\n")`
        // instead of named keys. Recover the named key from the physical code.
        Key::Character(s) if s.chars().all(|c| c.is_control()) => match pk {
            Some(KeyCode::Enter) | Some(KeyCode::NumpadEnter) => Some(NamedKey::Enter),
            Some(KeyCode::Tab) => Some(NamedKey::Tab),
            Some(KeyCode::Backspace) => Some(NamedKey::Backspace),
            Some(KeyCode::Escape) => Some(NamedKey::Escape),
            Some(KeyCode::Delete) => Some(NamedKey::Delete),
            _ => None,
        },
        _ => None,
    };
    let event_text = event.text.as_ref().map(|s| s.to_string());

    let mut code = None;
    let mut shifted = None;
    let mut base_layout = None;

    if kitty_active && keypad {
        if let Some(kp) = pk.and_then(numpad_kitty_code) {
            code = Some(kp);
        }
    }
    if code.is_none() {
        // Android reports Enter/Tab/Escape/Backspace as control characters
        // in key_without_modifiers; let the named-key recovery above win so
        // Kitty encoding uses the real functional key code (e.g. 13 for
        // Enter, not 10).
        if let Some(ch) = unmod_char.filter(|ch| !ch.is_control()) {
            let lower = ch.to_lowercase().next().unwrap_or(ch);
            code = Some(lower as u32);
            if shift {
                if let Some(text_char) = event_text.as_ref().and_then(|t| t.chars().next()) {
                    if text_char as u32 != lower as u32 && !text_char.is_control() {
                        shifted = Some(text_char as u32);
                    }
                }
            }
            if let Some(base_char) = pk.and_then(physical_base_char) {
                if base_char as u32 != lower as u32 {
                    base_layout = Some(base_char as u32);
                }
            }
        } else if let Some(named_code) =
            logical_named.and_then(|named| named_to_kitty(named, event.location))
        {
            code = Some(named_code);
        } else if let Some(ch) = event_text.as_ref().and_then(|t| t.chars().next()) {
            if !ch.is_control() {
                code = Some(ch as u32);
            }
        }
    }
    let code = code.unwrap_or(0);

    let text = if kitty_active {
        if !ctrl
            && !meta
            && !matches!(
                logical_named,
                Some(NamedKey::Enter)
                    | Some(NamedKey::Tab)
                    | Some(NamedKey::Escape)
                    | Some(NamedKey::Backspace)
            )
        {
            let printable = event_text
                .as_ref()
                .map(|t| t.chars().filter(|c| !c.is_control()).collect::<String>())
                .filter(|t| !t.is_empty())
                .or_else(|| {
                    unmod_char
                        .filter(|ch| !ch.is_control())
                        .map(|ch| ch.to_string())
                });
            printable
        } else {
            None
        }
    } else {
        let mut legacy_text: Option<String> = None;
        match logical_named {
            Some(NamedKey::Escape) => legacy_text = Some("\x1b".to_string()),
            Some(NamedKey::Enter) => legacy_text = Some("\r".to_string()),
            Some(NamedKey::Tab) => legacy_text = Some("\t".to_string()),
            Some(NamedKey::Backspace) => legacy_text = Some("\x7f".to_string()),
            _ => {}
        }
        if legacy_text.is_none() {
            legacy_text = event_text
                .as_ref()
                .map(|t| t.chars().filter(|c| !c.is_control()).collect::<String>())
                .filter(|t| !t.is_empty());
        }
        if legacy_text.is_none() {
            if let Some(ch) = unmod_char {
                if !ch.is_control() {
                    legacy_text = Some(ch.to_string());
                }
            }
        }
        if ctrl {
            if let Some(ch) = unmod_char {
                if ch.is_ascii_alphabetic() {
                    legacy_text = Some(ch.to_ascii_lowercase().to_string());
                }
            }
        }
        legacy_text
    };

    let event_type = if event.state == ElementState::Released {
        KeyEventType::Release
    } else if event.repeat {
        KeyEventType::Repeat
    } else {
        KeyEventType::Press
    };

    KeyInput {
        code,
        shifted,
        base_layout,
        text,
        mods: kitty_mods,
        event_type,
        keypad,
    }
}

pub(crate) fn normalize_shortcut(raw: &str) -> String {
    let replaced = raw.trim().replace("++", "+plus");
    let mut modifiers: Vec<&str> = Vec::new();
    let mut key = String::new();
    for part in replaced.split('+') {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers.push("ctrl"),
            "alt" | "option" => modifiers.push("alt"),
            "shift" => modifiers.push("shift"),
            "super" | "meta" | "win" | "cmd" => modifiers.push("super"),
            _ => {
                key = match token.to_ascii_lowercase().as_str() {
                    "plus" => "=".to_string(),
                    "minus" => "-".to_string(),
                    "esc" => "escape".to_string(),
                    "return" => "enter".to_string(),
                    "del" => "delete".to_string(),
                    "spacebar" => "space".to_string(),
                    other => other.to_string(),
                };
            }
        }
    }
    modifiers.sort_by_key(|m| match *m {
        "ctrl" => 0,
        "alt" => 1,
        "shift" => 2,
        _ => 3,
    });
    modifiers.dedup();
    if key.is_empty() {
        return String::new();
    }
    if modifiers.is_empty() {
        key
    } else {
        format!("{}+{}", modifiers.join("+"), key)
    }
}

pub(crate) fn event_key_label(event: &KeyEvent) -> String {
    match event.physical_key {
        PhysicalKey::Code(code) => {
            let label = match code {
                KeyCode::KeyA => "a",
                KeyCode::KeyB => "b",
                KeyCode::KeyC => "c",
                KeyCode::KeyD => "d",
                KeyCode::KeyE => "e",
                KeyCode::KeyF => "f",
                KeyCode::KeyG => "g",
                KeyCode::KeyH => "h",
                KeyCode::KeyI => "i",
                KeyCode::KeyJ => "j",
                KeyCode::KeyK => "k",
                KeyCode::KeyL => "l",
                KeyCode::KeyM => "m",
                KeyCode::KeyN => "n",
                KeyCode::KeyO => "o",
                KeyCode::KeyP => "p",
                KeyCode::KeyQ => "q",
                KeyCode::KeyR => "r",
                KeyCode::KeyS => "s",
                KeyCode::KeyT => "t",
                KeyCode::KeyU => "u",
                KeyCode::KeyV => "v",
                KeyCode::KeyW => "w",
                KeyCode::KeyX => "x",
                KeyCode::KeyY => "y",
                KeyCode::KeyZ => "z",
                KeyCode::Digit0 => "0",
                KeyCode::Digit1 => "1",
                KeyCode::Digit2 => "2",
                KeyCode::Digit3 => "3",
                KeyCode::Digit4 => "4",
                KeyCode::Digit5 => "5",
                KeyCode::Digit6 => "6",
                KeyCode::Digit7 => "7",
                KeyCode::Digit8 => "8",
                KeyCode::Digit9 => "9",
                KeyCode::Comma => ",",
                KeyCode::Period => ".",
                KeyCode::Minus => "-",
                KeyCode::Equal => "=",
                KeyCode::Slash => "/",
                KeyCode::Backslash => "\\",
                KeyCode::Space => "space",
                KeyCode::Tab => "tab",
                KeyCode::Enter => "enter",
                KeyCode::Escape => "escape",
                KeyCode::ArrowLeft => "left",
                KeyCode::ArrowRight => "right",
                KeyCode::ArrowUp => "up",
                KeyCode::ArrowDown => "down",
                KeyCode::PageUp => "pageup",
                KeyCode::PageDown => "pagedown",
                KeyCode::Home => "home",
                KeyCode::End => "end",
                KeyCode::Delete => "delete",
                KeyCode::Backspace => "backspace",
                KeyCode::NumpadAdd => "=",
                KeyCode::NumpadSubtract => "-",
                KeyCode::Numpad0 => "0",
                other => return format!("{other:?}").to_ascii_lowercase(),
            };
            label.to_string()
        }
        PhysicalKey::Unidentified(_) => String::new(),
    }
}

pub(crate) fn is_modifier_key(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            NamedKey::Alt
                | NamedKey::AltGraph
                | NamedKey::Control
                | NamedKey::Meta
                | NamedKey::Shift
        )
    )
}

pub(crate) fn shortcut_name(event: &KeyEvent, mods: ModifiersState) -> String {
    let key = event_key_label(event);
    if key.is_empty() {
        return String::new();
    }
    let mut parts: Vec<&str> = Vec::new();
    if mods.control_key() {
        parts.push("ctrl");
    }
    if mods.alt_key() {
        parts.push("alt");
    }
    if mods.shift_key() {
        parts.push("shift");
    }
    if mods.meta_key() {
        parts.push("super");
    }
    if parts.is_empty() {
        key
    } else {
        format!("{}+{}", parts.join("+"), key)
    }
}

#[cfg_attr(target_os = "android", allow(dead_code))]
pub(crate) fn pointer_hidden(
    pointer_shape: PointerShape,
    over_link: bool,
    over_handle: Option<bool>,
    resizing: bool,
) -> bool {
    !over_link && over_handle.is_none() && !resizing && pointer_shape == PointerShape::Hidden
}

#[cfg_attr(target_os = "android", allow(dead_code))]
pub(crate) fn cursor_icon_for_pointer_shape(shape: PointerShape) -> CursorIcon {
    match shape {
        PointerShape::Default | PointerShape::Hidden => CursorIcon::Default,
        PointerShape::Pointer => CursorIcon::Pointer,
        PointerShape::Text => CursorIcon::Text,
        PointerShape::Crosshair => CursorIcon::Crosshair,
        PointerShape::Wait => CursorIcon::Wait,
        PointerShape::NotAllowed => CursorIcon::NotAllowed,
        PointerShape::Grab => CursorIcon::Grab,
        PointerShape::ResizeHorizontal => CursorIcon::EwResize,
        PointerShape::ResizeVertical => CursorIcon::NsResize,
    }
}

/// Encode committed IME text with Kitty modifier latches applied to every
/// character in the commit. Multi-character commits (gesture typing,
/// clipboard suggestions) must not drop latched modifiers after the first
/// character.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn encode_ime_commit(terminal: &Terminal, text: &str, mods: u8) -> Vec<u8> {
    let alt = (mods & KITTY_MOD_ALT) != 0;
    let mut bytes = Vec::new();
    for ch in text.chars() {
        let lower = ch.to_lowercase().next().unwrap_or(ch);
        let shift_only = (mods & KITTY_MOD_SHIFT) != 0
            && (mods & (KITTY_MOD_CTRL | KITTY_MOD_ALT | KITTY_MOD_SUPER)) == 0;
        let shifted_char = if (mods & KITTY_MOD_SHIFT) != 0 {
            ch.to_uppercase().next().filter(|&up| up != lower)
        } else {
            None
        };
        let emitted_text = if shift_only {
            ch.to_uppercase().to_string()
        } else {
            ch.to_string()
        };
        let input = KeyInput {
            code: lower as u32,
            shifted: shifted_char.map(|ch| ch as u32),
            base_layout: None,
            text: Some(emitted_text),
            mods,
            event_type: KeyEventType::Press,
            keypad: false,
        };
        let encoded = terminal.encode_key(&input);
        if !encoded.is_empty() {
            bytes.extend_from_slice(&encoded);
        } else {
            if alt {
                bytes.push(0x1b);
            }
            let mut buf = [0u8; 4];
            bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        }
    }
    bytes
}

/// Map Android `KeyEvent` metaState bits onto Kitty modifier bits.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn ime_meta_mods(meta_state: i32) -> u8 {
    let mut mods = 0;
    if meta_state & (0x1 | 0x40 | 0x80) != 0 {
        mods |= KITTY_MOD_SHIFT;
    }
    if meta_state & (0x2 | 0x10 | 0x20) != 0 {
        mods |= KITTY_MOD_ALT;
    }
    if meta_state & (0x1000 | 0x2000 | 0x4000) != 0 {
        mods |= KITTY_MOD_CTRL;
    }
    if meta_state & (0x10000 | 0x20000 | 0x40000) != 0 {
        mods |= KITTY_MOD_SUPER;
    }
    mods
}

/// Convert Android `KeyEvent` metaState bits into winit's modifier state.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn hardware_meta_mods(meta_state: i32) -> ModifiersState {
    let kitty = ime_meta_mods(meta_state);
    let mut mods = ModifiersState::empty();
    if kitty & KITTY_MOD_SHIFT != 0 {
        mods |= ModifiersState::SHIFT;
    }
    if kitty & KITTY_MOD_ALT != 0 {
        mods |= ModifiersState::ALT;
    }
    if kitty & KITTY_MOD_CTRL != 0 {
        mods |= ModifiersState::CONTROL;
    }
    if kitty & KITTY_MOD_SUPER != 0 {
        mods |= ModifiersState::META;
    }
    mods
}

/// Merge winit-reported modifiers with Android hardware `KeyEvent` modifiers.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn merge_hardware_mods(base: ModifiersState, meta_state: i32) -> ModifiersState {
    base | hardware_meta_mods(meta_state)
}

/// Translate an Android `KeyEvent` keyCode/metaState sent through the IME's
/// `InputConnection.sendKeyEvent` into a Kitty key code, legacy text and mods.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn ime_key_event(key_code: i32, meta_state: i32) -> Option<(u32, Option<String>, u8)> {
    let (code, text): (u32, Option<&str>) = match key_code {
        66 | 160 => (KITTY_KEY_ENTER, Some("\r")),
        67 => (KITTY_KEY_BACKSPACE, Some("\x7f")),
        112 => (KITTY_KEY_DELETE, None),
        111 => (KITTY_KEY_ESCAPE, Some("\x1b")),
        61 => (KITTY_KEY_TAB, Some("\t")),
        21 => (KITTY_KEY_LEFT, None),
        22 => (KITTY_KEY_RIGHT, None),
        19 => (KITTY_KEY_UP, None),
        20 => (KITTY_KEY_DOWN, None),
        122 => (KITTY_KEY_HOME, None),
        123 => (KITTY_KEY_END, None),
        92 => (KITTY_KEY_PAGE_UP, None),
        93 => (KITTY_KEY_PAGE_DOWN, None),
        124 => (KITTY_KEY_INSERT, None),
        131..=142 => (KITTY_KEY_F1 + (key_code - 131) as u32, None),
        // Printable keys delivered through sendKeyEvent with Ctrl/Alt/Meta
        // (for example Hacker's Keyboard or Unexpected Keyboard).
        62 => (' ' as u32, Some(" ")),
        55 => (',' as u32, Some(",")),
        56 => ('.' as u32, Some(".")),
        68 => ('`' as u32, Some("`")),
        69 => ('-' as u32, Some("-")),
        70 => ('=' as u32, Some("=")),
        71 => ('[' as u32, Some("[")),
        72 => (']' as u32, Some("]")),
        73 => ('\\' as u32, Some("\\")),
        74 => (';' as u32, Some(";")),
        75 => ('\'' as u32, Some("'")),
        76 => ('/' as u32, Some("/")),
        77 => ('@' as u32, Some("@")),
        29..=54 => {
            let ch = (b'a' + (key_code - 29) as u8) as char;
            return Some((ch as u32, Some(ch.to_string()), ime_meta_mods(meta_state)));
        }
        7..=16 => {
            let ch = (b'0' + (key_code - 7) as u8) as char;
            return Some((ch as u32, Some(ch.to_string()), ime_meta_mods(meta_state)));
        }
        _ => return None,
    };
    Some((code, text.map(str::to_string), ime_meta_mods(meta_state)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_event(
        physical: KeyCode,
        logical: &str,
        text: Option<&str>,
        state: ElementState,
    ) -> KeyEvent {
        KeyEvent {
            physical_key: PhysicalKey::Code(physical),
            logical_key: Key::Character(logical.into()),
            text: text.map(Into::into),
            text_with_all_modifiers: text.map(Into::into),
            key_without_modifiers: Key::Character(logical.into()),
            location: KeyLocation::Standard,
            state,
            repeat: false,
        }
    }

    #[test]
    fn hardware_meta_state_maps_to_winit_modifiers() {
        assert_eq!(
            hardware_meta_mods(0x1 | 0x2 | 0x1000 | 0x10000),
            ModifiersState::SHIFT
                | ModifiersState::ALT
                | ModifiersState::CONTROL
                | ModifiersState::META
        );
        assert_eq!(
            hardware_meta_mods(0x40 | 0x20 | 0x2000 | 0x20000),
            ModifiersState::SHIFT
                | ModifiersState::ALT
                | ModifiersState::CONTROL
                | ModifiersState::META
        );
        assert_eq!(hardware_meta_mods(0), ModifiersState::empty());
        assert_eq!(
            merge_hardware_mods(ModifiersState::SHIFT, 0x2000),
            ModifiersState::SHIFT | ModifiersState::CONTROL
        );
    }

    #[test]
    fn hardware_modifiers_drive_shortcuts_and_control_bytes() {
        let ctrl_a = key_event(KeyCode::KeyA, "a", Some("a"), ElementState::Pressed);
        let ctrl_shift_p = key_event(KeyCode::KeyP, "p", Some("p"), ElementState::Pressed);
        let shift_f3 = key_event(KeyCode::F3, "f3", None, ElementState::Pressed);

        let ctrl_mods = merge_hardware_mods(ModifiersState::empty(), 0x1000);
        assert_eq!(shortcut_name(&ctrl_a, ctrl_mods), "ctrl+a");
        let ctrl_shift_mods = merge_hardware_mods(ModifiersState::empty(), 0x1000 | 0x1);
        assert_eq!(
            shortcut_name(&ctrl_shift_p, ctrl_shift_mods),
            "ctrl+shift+p"
        );
        let shift_mods = merge_hardware_mods(ModifiersState::empty(), 0x80);
        assert_eq!(shortcut_name(&shift_f3, shift_mods), "shift+f3");

        let term = Terminal::new(10, 2, 10);
        let input = build_key_input(&ctrl_a, ctrl_mods, false);
        assert_eq!(term.encode_key(&input), vec![0x01]);

        let f3_input = build_key_input(&shift_f3, shift_mods, false);
        assert_eq!(f3_input.mods & KITTY_MOD_SHIFT, KITTY_MOD_SHIFT);
    }
}
