//! Minimal XKB keymap delivered to `wl_keyboard.keymap` clients through a
//! shared-memory fd.

/// Standard US layout keymap using the freedesktop xkb-data includes. The
/// `gui` guest pack installs `xkb-data` and `libxkbcommon0` so GUI toolkits
/// can compile this keymap without any C wrapper library in the APK.
pub const KEYMAP_RULES: &str = "evdev";
pub const KEYMAP_MODEL: &str = "pc105";
pub const KEYMAP_LAYOUT: &str = "us";

pub const KEYMAP: &str = "xkb_keymap {\n\
\txkb_keycodes  { include \"evdev+aliases(qwerty)\"\t};\n\
\txkb_types     { include \"complete\"\t};\n\
\txkb_compat    { include \"complete\"\t};\n\
\txkb_symbols   { include \"pc+us+inet(evdev)\"\t};\n\
};\n";

/// Keymap bytes including the terminating NUL byte required by
/// `wl_keyboard.keymap` (format 1 = XKB_V1).
pub fn keymap_bytes_with_nul() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(KEYMAP.len() + 1);
    bytes.extend_from_slice(KEYMAP.as_bytes());
    bytes.push(0);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keymap_is_nul_terminated_and_uses_us_layout() {
        let bytes = keymap_bytes_with_nul();
        assert_eq!(*bytes.last().unwrap(), 0);
        assert_eq!(bytes.len(), KEYMAP.len() + 1);
        let text = std::str::from_utf8(&bytes[..bytes.len() - 1]).unwrap();
        assert!(text.contains("xkb_keymap"));
        assert!(text.contains("pc+us"));
    }
}
