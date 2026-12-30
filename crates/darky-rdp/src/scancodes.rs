//! Input translation from Linux evdev keycodes / Unicode text to RDP
//! fast-path input events.

use ironrdp_pdu::input::fast_path::{FastPathInputEvent, KeyboardFlags};
use ironrdp_pdu::input::mouse::PointerFlags;
use ironrdp_pdu::input::MousePdu;

/// PS/2 set 1 scancode, optionally in the extended (`0xE0`-prefixed) range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scancode {
    pub code: u8,
    pub extended: bool,
}

impl Scancode {
    pub const fn new(code: u8, extended: bool) -> Self {
        Self { code, extended }
    }

    /// Build the fast-path keyboard event for this scancode.
    pub fn event(self, pressed: bool) -> FastPathInputEvent {
        let mut flags = KeyboardFlags::empty();
        if !pressed {
            flags |= KeyboardFlags::RELEASE;
        }
        if self.extended {
            flags |= KeyboardFlags::EXTENDED;
        }
        FastPathInputEvent::KeyboardEvent(flags, self.code)
    }
}

/// Mouse button identifiers used by Darky's input layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

impl MouseButton {
    fn flag(self) -> PointerFlags {
        match self {
            Self::Left => PointerFlags::LEFT_BUTTON,
            Self::Right => PointerFlags::RIGHT_BUTTON,
            Self::Middle => PointerFlags::MIDDLE_BUTTON_OR_WHEEL,
        }
    }
}

/// Map a Linux evdev keycode (as produced by Darky's desktop/keybar maps)
/// to a PS/2 set 1 scancode.
pub fn evdev_to_scancode(evdev: u32) -> Option<Scancode> {
    let (code, extended) = map_scancode(evdev)?;
    Some(Scancode::new(code, extended))
}

fn map_scancode(evdev: u32) -> Option<(u8, bool)> {
    let mapped = match evdev {
        // Row 1 / top row
        1 => (0x01, false), // Esc
        2..=11 => (u8::try_from(evdev).ok()?, false), // 1..0 -> 0x02..0x0B
        12 => (0x0C, false), // minus
        13 => (0x0D, false), // equal
        14 => (0x0E, false), // backspace
        15 => (0x0F, false), // tab
        // QWERTY rows
        16..=25 => (u8::try_from(evdev).ok()?, false), // Q..P -> 0x10..0x19
        26 => (0x1A, false), // [
        27 => (0x1B, false), // ]
        28 => (0x1C, false), // enter
        29 => (0x1D, false), // left ctrl
        30..=38 => (u8::try_from(evdev).ok()?, false), // A..L -> 0x1E..0x26
        39 => (0x27, false), // ;
        40 => (0x28, false), // '
        41 => (0x29, false), // `
        42 => (0x2A, false), // left shift
        43 => (0x2B, false), // backslash
        44..=50 => (u8::try_from(evdev).ok()?, false), // Z..M -> 0x2C..0x32
        51 => (0x33, false), // ,
        52 => (0x34, false), // .
        53 => (0x35, false), // /
        54 => (0x36, false), // right shift
        55 => (0x37, false), // KP *
        56 => (0x38, false), // left alt
        57 => (0x39, false), // space
        58 => (0x3A, false), // caps lock
        59..=68 => (u8::try_from(evdev).ok()?, false), // F1..F10 -> 0x3B..0x44
        69 => (0x45, false), // num lock
        70 => (0x46, false), // scroll lock
        71 => (0x47, false), // KP 7
        72 => (0x48, false), // KP 8
        73 => (0x49, false), // KP 9
        74 => (0x4A, false), // KP -
        75 => (0x4B, false), // KP 4
        76 => (0x4C, false), // KP 5
        77 => (0x4D, false), // KP 6
        78 => (0x4E, false), // KP +
        79 => (0x4F, false), // KP 1
        80 => (0x50, false), // KP 2
        81 => (0x51, false), // KP 3
        82 => (0x52, false), // KP 0
        83 => (0x53, false), // KP .
        86 => (0x56, false), // 102nd
        87 => (0x57, false), // F11
        88 => (0x58, false), // F12
        89 => (0x73, false), // Ro / IntlRo
        92 => (0x79, false), // Convert
        96 => (0x1C, true),  // KP Enter
        97 => (0x1D, true),  // right ctrl
        98 => (0x35, true),  // KP /
        99 => (0x37, true),  // PrintScreen (simplified E0 37)
        100 => (0x38, true), // right alt
        102 => (0x47, true), // Home
        103 => (0x48, true), // Up
        104 => (0x49, true), // PageUp
        105 => (0x4B, true), // Left
        106 => (0x4D, true), // Right
        107 => (0x4F, true), // End
        108 => (0x50, true), // Down
        109 => (0x51, true), // PageDown
        110 => (0x52, true), // Insert
        111 => (0x53, true), // Delete
        117 => (0x59, false), // KP =
        124 => (0x7D, false), // IntlYen
        125 => (0x5B, true),  // left super
        126 => (0x5C, true),  // right super
        127 => (0x5D, true),  // context menu / compose
        _ => return None,
    };
    Some(mapped)
}

/// Build a Unicode keyboard event pair for one UTF-16 code unit.
pub fn unicode_event_pair(code_unit: u16) -> [FastPathInputEvent; 2] {
    [
        FastPathInputEvent::UnicodeKeyboardEvent(KeyboardFlags::empty(), code_unit),
        FastPathInputEvent::UnicodeKeyboardEvent(KeyboardFlags::RELEASE, code_unit),
    ]
}

/// Translate IME/committed text into Unicode fast-path events.
pub fn unicode_events(text: &str) -> Vec<FastPathInputEvent> {
    let mut events = Vec::new();
    for unit in text.encode_utf16() {
        events.extend(unicode_event_pair(unit));
    }
    events
}

/// Build a mouse movement event.
pub fn mouse_move(x: u16, y: u16) -> FastPathInputEvent {
    FastPathInputEvent::MouseEvent(MousePdu {
        flags: PointerFlags::MOVE,
        number_of_wheel_rotation_units: 0,
        x_position: x,
        y_position: y,
    })
}

/// Build a mouse button event.
pub fn mouse_button(button: MouseButton, pressed: bool, x: u16, y: u16) -> FastPathInputEvent {
    let mut flags = PointerFlags::MOVE | button.flag();
    if pressed {
        flags |= PointerFlags::DOWN;
    }
    FastPathInputEvent::MouseEvent(MousePdu {
        flags,
        number_of_wheel_rotation_units: 0,
        x_position: x,
        y_position: y,
    })
}

/// Build a vertical mouse wheel event. `units` is the number of wheel
/// rotation units (one notch is typically 1) and is clamped to the wire range.
pub fn mouse_wheel(units: i16, x: u16, y: u16) -> FastPathInputEvent {
    let units = units.clamp(-255, 255);
    let mut flags = PointerFlags::VERTICAL_WHEEL;
    if units < 0 {
        flags |= PointerFlags::WHEEL_NEGATIVE;
    }
    FastPathInputEvent::MouseEvent(MousePdu {
        flags,
        number_of_wheel_rotation_units: units,
        x_position: x,
        y_position: y,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evdev_scancodes_cover_letters_digits_function_and_navigation_keys() {
        let esc = evdev_to_scancode(1).unwrap();
        assert_eq!(esc, Scancode::new(0x01, false));
        assert_eq!(evdev_to_scancode(2).unwrap().code, 0x02); // 1
        assert_eq!(evdev_to_scancode(11).unwrap().code, 0x0B); // 0
        assert_eq!(evdev_to_scancode(16).unwrap().code, 0x10); // Q
        assert_eq!(evdev_to_scancode(30).unwrap().code, 0x1E); // A
        assert_eq!(evdev_to_scancode(44).unwrap().code, 0x2C); // Z
        assert_eq!(evdev_to_scancode(50).unwrap().code, 0x32); // M
        assert_eq!(evdev_to_scancode(57).unwrap().code, 0x39); // Space
        assert_eq!(evdev_to_scancode(28).unwrap().code, 0x1C); // Enter
        assert_eq!(evdev_to_scancode(59).unwrap().code, 0x3B); // F1
        assert_eq!(evdev_to_scancode(68).unwrap().code, 0x44); // F10
        assert_eq!(evdev_to_scancode(87).unwrap().code, 0x57); // F11
        assert_eq!(evdev_to_scancode(88).unwrap().code, 0x58); // F12
        assert_eq!(evdev_to_scancode(69).unwrap().code, 0x45); // NumLock
        assert_eq!(evdev_to_scancode(71).unwrap().code, 0x47); // KP7
        assert_eq!(evdev_to_scancode(83).unwrap().code, 0x53); // KP.
        assert_eq!(evdev_to_scancode(999), None);
    }

    #[test]
    fn extended_navigation_modifiers_and_keypad_enter_flag_extended() {
        assert_eq!(evdev_to_scancode(103).unwrap(), Scancode::new(0x48, true)); // Up
        assert_eq!(evdev_to_scancode(105).unwrap(), Scancode::new(0x4B, true)); // Left
        assert_eq!(evdev_to_scancode(111).unwrap(), Scancode::new(0x53, true)); // Delete
        assert_eq!(evdev_to_scancode(96).unwrap(), Scancode::new(0x1C, true)); // KP Enter
        assert_eq!(evdev_to_scancode(97).unwrap(), Scancode::new(0x1D, true)); // right Ctrl
        assert_eq!(evdev_to_scancode(100).unwrap(), Scancode::new(0x38, true)); // right Alt
        assert_eq!(evdev_to_scancode(125).unwrap(), Scancode::new(0x5B, true)); // Super
        assert_eq!(evdev_to_scancode(126).unwrap(), Scancode::new(0x5C, true));
        assert_eq!(evdev_to_scancode(127).unwrap(), Scancode::new(0x5D, true));
    }

    #[test]
    fn keyboard_event_flags_encode_press_release_and_extended() {
        match Scancode::new(0x48, true).event(false) {
            FastPathInputEvent::KeyboardEvent(flags, code) => {
                assert_eq!(code, 0x48);
                assert!(flags.contains(KeyboardFlags::RELEASE));
                assert!(flags.contains(KeyboardFlags::EXTENDED));
            }
            other => panic!("unexpected event: {other:?}"),
        }
        match Scancode::new(0x1E, false).event(true) {
            FastPathInputEvent::KeyboardEvent(flags, code) => {
                assert_eq!(code, 0x1E);
                assert!(!flags.contains(KeyboardFlags::RELEASE));
                assert!(!flags.contains(KeyboardFlags::EXTENDED));
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn unicode_events_emit_press_release_per_utf16_unit() {
        let events = unicode_events("a\u{1F600}");
        // 'a' is one UTF-16 unit, the emoji is a surrogate pair (two units).
        assert_eq!(events.len(), 6);
        assert!(matches!(
            events[0],
            FastPathInputEvent::UnicodeKeyboardEvent(flags, 0x0061) if flags.is_empty()
        ));
        assert!(matches!(
            events[1],
            FastPathInputEvent::UnicodeKeyboardEvent(flags, 0x0061) if flags.contains(KeyboardFlags::RELEASE)
        ));
    }

    #[test]
    fn mouse_helpers_set_expected_pointer_flags() {
        match mouse_move(10, 20) {
            FastPathInputEvent::MouseEvent(mouse) => {
                assert_eq!(mouse.flags, PointerFlags::MOVE);
                assert_eq!((mouse.x_position, mouse.y_position), (10, 20));
            }
            other => panic!("unexpected event: {other:?}"),
        }
        match mouse_button(MouseButton::Right, true, 1, 2) {
            FastPathInputEvent::MouseEvent(mouse) => {
                assert!(mouse.flags.contains(PointerFlags::RIGHT_BUTTON));
                assert!(mouse.flags.contains(PointerFlags::DOWN));
            }
            other => panic!("unexpected event: {other:?}"),
        }
        match mouse_button(MouseButton::Left, false, 1, 2) {
            FastPathInputEvent::MouseEvent(mouse) => {
                assert!(mouse.flags.contains(PointerFlags::LEFT_BUTTON));
                assert!(!mouse.flags.contains(PointerFlags::DOWN));
            }
            other => panic!("unexpected event: {other:?}"),
        }
        match mouse_wheel(-1, 3, 4) {
            FastPathInputEvent::MouseEvent(mouse) => {
                assert!(mouse.flags.contains(PointerFlags::VERTICAL_WHEEL));
                assert!(mouse.flags.contains(PointerFlags::WHEEL_NEGATIVE));
                assert_eq!(mouse.number_of_wheel_rotation_units, -1);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
}
