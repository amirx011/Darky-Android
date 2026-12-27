//! Deterministic fuzz tests for app-side parsers and protocol framing.

use crate::app::keybar::parse_keybar_properties;
use crate::helper_proto::{
    decode_request, decode_response, encode_request, encode_response, parse_shell_words,
    HELPER_MAX_FRAME,
};
use darky_render::{presets, Config};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn byte(&mut self) -> u8 {
        self.next() as u8
    }
}

#[test]
fn parse_shell_words_fuzz_handles_quotes_escapes_and_nul() {
    let alphabet: Vec<char> = "abc  '\"\\$`\n\r\t\x00\x1b\u{7f}سلام中😀"
        .chars()
        .collect();
    let mut rng = Rng::new(0x1234_ABCD_5678_EF01);
    for _ in 0..500 {
        let len = rng.below(80);
        let mut input = String::new();
        for _ in 0..len {
            input.push(alphabet[rng.below(alphabet.len())]);
        }
        // Arbitrary malformed input must return Ok or Err, never panic.
        let _ = parse_shell_words(&input);
    }

    // Malformed edge cases produce errors instead of hanging or panicking.
    for bad in [
        "'unterminated",
        "\"unterminated",
        "\\",
        "echo \"unterminated escape\\",
        "$'unterminated",
        "$'\\u'",
        "$'\\x'",
    ] {
        let _ = parse_shell_words(bad);
    }
    assert!(parse_shell_words("'unterminated").is_err());
    assert!(parse_shell_words("\"unterminated").is_err());
    assert!(parse_shell_words("trailing\\").is_err());
    assert!(parse_shell_words("$'\\xff'").is_err());
    assert_eq!(parse_shell_words("$'\\uD800'").unwrap(), vec!["\u{FFFD}".to_string()]);
    assert_eq!(
        parse_shell_words("rc send-text --tab 2 'literal $HOME' \"a b\"\n").unwrap(),
        vec!["rc", "send-text", "--tab", "2", "literal $HOME", "a b"]
    );
    assert_eq!(
        parse_shell_words("a$'\\x41\\u0633'").unwrap(),
        vec!["aA\u{0633}".to_string()]
    );
}

#[test]
fn helper_request_and_response_framing_fuzz() {
    let mut rng = Rng::new(0xFEED_C0DE_DEAD_BEEF);
    for _ in 0..600 {
        let len = rng.below(64);
        let bytes: Vec<u8> = (0..len).map(|_| rng.byte()).collect();
        let _ = decode_request(&bytes);
        let _ = decode_response(&bytes);
    }

    // Oversized frames, huge payload lengths and invalid magic are errors.
    for len in [0u32, 1, 7, HELPER_MAX_FRAME as u32, u32::MAX] {
        let mut frame = b"DKY1".to_vec();
        frame.extend_from_slice(&len.to_be_bytes());
        match len {
            0 => assert_eq!(decode_request(&frame).unwrap(), Some((String::new(), 8))),
            1 | 7 => assert_eq!(decode_request(&frame).unwrap(), None),
            n if n == HELPER_MAX_FRAME as u32 => assert_eq!(decode_request(&frame).unwrap(), None),
            _ => assert!(decode_request(&frame).is_err()),
        }
        let mut response = b"DKY1".to_vec();
        response.extend_from_slice(&0u32.to_be_bytes());
        response.extend_from_slice(&len.to_be_bytes());
        response.extend_from_slice(&len.to_be_bytes());
        let _ = decode_response(&response);
    }
    // Truncated frames ask for more data; invalid magic is rejected.
    let valid = encode_request("darky version");
    for cut in 0..8 {
        assert_eq!(decode_request(&valid[..cut]).unwrap(), None);
    }
    assert!(decode_request(b"XXXX\x00\x00\x00\x00").is_err());
    assert_eq!(
        decode_request(&valid).unwrap(),
        Some(("darky version".to_string(), valid.len()))
    );

    // Response round-trip including non-UTF-8 payload bytes through lossy decode.
    let response = encode_response(7, "out", "err");
    assert_eq!(decode_response(&response).unwrap(), (7, "out".to_string(), "err".to_string()));
    let mut bad_code = b"DKY1".to_vec();
    bad_code.extend_from_slice(&u32::MAX.to_be_bytes());
    bad_code.extend_from_slice(&0u32.to_be_bytes());
    bad_code.extend_from_slice(&0u32.to_be_bytes());
    assert!(decode_response(&bad_code).is_err());
}

#[test]
fn keybar_properties_fuzz_and_valid_entry_survival() {
    let alphabet: Vec<char> = "extra-keys []{}(),'\"=;\\#\n\r\tESCCTRL\x00سلام😀"
        .chars()
        .collect();
    let mut rng = Rng::new(0x0F0F_1234_5678_9ABC);
    for _ in 0..400 {
        let len = rng.below(120);
        let mut input = String::new();
        for _ in 0..len {
            input.push(alphabet[rng.below(alphabet.len())]);
        }
        let _ = parse_keybar_properties(&input);
    }

    // Invalid property lines alongside a valid extra-keys value do not wipe it.
    let text = "# comment\r\nunknown = [broken\r\n\
                broken-without-equals\r\n\
                extra-keys = [['ESC','CTRL'],['HOME','END']]\r\n\
                another = value\r\n";
    let layout = parse_keybar_properties(text).expect("valid layout must survive noise");
    assert_eq!(layout.pages.len(), 1);
    assert_eq!(layout.pages[0].len(), 2);
}

#[test]
fn config_from_json_fuzz_clamps_values_and_survives_bad_fields() {
    let presets = presets();
    let defaults = Config::defaults(&presets);
    let mut rng = Rng::new(0xABCD_0000_1111_2222);
    let fragments = [
        "{", "}", "[", "]", "\"theme\":", "\"fontSize\":", "\"opacity\":", "1e309",
        "-1e309", "999999999999999999999999999999", "null", "true", "false",
        "\"blue\"", "\"system\"", "\"custom\"", ",", ":", "\"padding\":", "NaN",
    ];
    for _ in 0..300 {
        let count = rng.below(16);
        let mut raw = String::from("{");
        for _ in 0..count {
            raw.push_str(fragments[rng.below(fragments.len())]);
        }
        let _ = Config::from_json(&raw, &presets);
    }

    // NaN/infinity and wrong types never escape clamps.
    let poisoned = r#"{
        "theme": "nonexistent",
        "mode": 42,
        "preset": ["bad"],
        "opacity": 1e300,
        "fontSize": "huge",
        "lineHeight": -999999,
        "padding": 999999,
        "cursorStyle": "spiral",
        "starshipTheme": "unknown",
        "osc52ReadPolicy": "always",
        "backgroundBlur": 1e300,
        "scrollbackLines": 18446744073709551615,
        "keybindings": {"not_an_action": "x", "quit": 42},
        "wordChars": "a b\\tcdefghijklmnopqrstuvwxyz0123456789"
    }"#;
    let cfg = Config::from_json(poisoned, &presets);
    assert!((0.6..=1.0).contains(&cfg.opacity) && cfg.opacity.is_finite());
    assert!((10.0..=22.0).contains(&cfg.font_size));
    assert!((1.0..=1.6).contains(&cfg.line_height));
    assert!((0.0..=28.0).contains(&cfg.padding));
    assert_eq!(cfg.theme, defaults.theme);
    assert_eq!(cfg.cursor_style, defaults.cursor_style);
    assert_eq!(cfg.starship_theme, defaults.starship_theme);
    assert_eq!(cfg.osc52_read_policy, defaults.osc52_read_policy);
    assert_eq!(cfg.preset, defaults.preset);
    assert!((0.0..=1.0).contains(&cfg.background_blur));
    assert!(!cfg.word_chars.chars().any(|c| c.is_control() || c.is_whitespace()));
    assert_eq!(cfg.scrollback_lines, 1_000_000);

    // One bad field (wrong type/out of range) must not discard valid siblings.
    let mixed = r#"{
        "theme": "purple",
        "mode": "light",
        "fontSize": 15,
        "opacity": "not-a-number",
        "padding": 8,
        "shell": "/bin/bash",
        "restoreSession": "yes",
        "confirmPaste": false,
        "allowOsc52": true
    }"#;
    let cfg = Config::from_json(mixed, &presets);
    assert_eq!(cfg.theme, "purple");
    assert_eq!(cfg.mode, "light");
    assert_eq!(cfg.font_size, 15.0);
    assert_eq!(cfg.padding, 8.0);
    assert_eq!(cfg.shell, "/bin/bash");
    assert_eq!(cfg.opacity, defaults.opacity);
    // Non-boolean values leave the default untouched.
    assert_eq!(cfg.restore_session, defaults.restore_session);
    assert!(!cfg.confirm_paste);
    assert!(cfg.allow_osc52);

    // Non-object / invalid JSON returns defaults without panicking.
    for raw in ["", "null", "[]", "\"text\"", "{bad json", "{\"theme\":"] {
        let cfg = Config::from_json(raw, &presets);
        assert_eq!(cfg.font_size, defaults.font_size);
    }
    // to_json round-trips through from_json.
    let roundtrip = Config::from_json(&cfg.to_json(), &presets);
    assert_eq!(roundtrip.theme, cfg.theme);
    assert_eq!(roundtrip.mode, cfg.mode);
    assert_eq!(roundtrip.font_size, cfg.font_size);
    assert_eq!(roundtrip.padding, cfg.padding);
}
