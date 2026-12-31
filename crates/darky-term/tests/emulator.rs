use darky_term::terminal::{
    KITTY_KB_DISAMBIGUATE, KITTY_KEY_BACKSPACE, KITTY_KEY_ENTER, KITTY_KEY_ESCAPE, KITTY_KEY_LEFT,
    KITTY_KEY_TAB, KITTY_KEY_UP, KITTY_MOD_ALT, KITTY_MOD_CTRL, KITTY_MOD_SHIFT,
};
use darky_term::{
    ClipboardRequest, Color, CursorShape, KeyEventType, KeyInput, MimeClipboardRequest,
    MouseEncoding, MouseMode, Notification, NotificationAction, NotificationEvent,
    NotificationOccasion, PointerShape, Terminal, UnderlineStyle,
};

fn row_text(term: &Terminal, row: usize) -> String {
    term.lines()[row]
        .cells
        .iter()
        .map(|c| c.text())
        .collect::<String>()
        .trim_end()
        .to_string()
}

fn view_text(term: &Terminal, row: usize, offset: usize) -> String {
    term.view_line(row, offset)
        .map(|l| {
            l.cells
                .iter()
                .map(|c| c.text())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .unwrap_or_default()
}

fn key(code: u32, mods: u8, text: Option<&str>) -> KeyInput {
    KeyInput {
        code,
        text: text.map(str::to_string),
        mods,
        ..Default::default()
    }
}

#[test]
fn cursor_move_outside_scroll_region_keeps_clamped_step() {
    let mut t = Terminal::new(80, 20, 10);
    t.feed(b"\x1b[6;11r");
    t.feed(b"\x1b[3;1H\x1b[A");
    assert_eq!(t.cursor_position(), (0, 1));
    t.feed(b"\x1b[15;1H\x1b[B");
    assert_eq!(t.cursor_position(), (0, 15));
}

#[test]
fn prints_ascii_wide_and_combining_cells() {
    let mut t = Terminal::new(8, 2, 10);
    t.feed("a中b".as_bytes());
    assert_eq!(row_text(&t, 0), "a中b");
    assert_eq!(t.lines()[0].cells[1].width, 2);
    assert!(t.lines()[0].cells[2].is_spacer());
    assert_eq!(t.lines()[0].cells[3].ch, 'b');
    t.feed("\r\ne\u{301}".as_bytes());
    assert_eq!(row_text(&t, 1), "e\u{301}");
    assert_eq!(t.lines()[1].cells[0].text(), "e\u{301}");
    assert_eq!(row_text(&t, 0), "a中b");
    assert_eq!(t.cursor_position(), (1, 1));
    t.feed(b"\x1b[D");
    assert_eq!(t.cursor_position(), (0, 1));
    t.feed(b"\x1b[C");
    assert_eq!(t.cursor_position(), (1, 1));
}

#[test]
fn wraps_on_margin_and_handles_controls() {
    let mut t = Terminal::new(4, 3, 10);
    t.feed(b"abcdef");
    assert_eq!(row_text(&t, 0), "abcd");
    assert_eq!(row_text(&t, 1), "ef");
    assert!(t.lines()[0].wrapped);
    assert_eq!(t.cursor_position(), (2, 1));
    t.feed(b"\r\nX");
    assert_eq!(row_text(&t, 2), "X");
    // Backspace moves the cursor without erasing; the next char overwrites.
    t.feed(b"\x08Y");
    assert_eq!(row_text(&t, 2), "Y");
    t.feed(b"\tZ");
    assert_eq!(row_text(&t, 2), "Y  Z");
    // Reverse index at the top of the screen cannot scroll the first row off.
    t.feed(b"\x1b[H\x1bM");
    assert_eq!(row_text(&t, 0), "");
    assert_eq!(row_text(&t, 1), "abcd");
}

#[test]
fn scrollback_retains_history_and_offset_views() {
    let mut t = Terminal::new(6, 2, 3);
    t.feed(b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
    assert_eq!(t.rows, 2);
    assert_eq!(t.scrollback_len(), 3);
    assert_eq!(row_text(&t, 0), "four");
    assert_eq!(row_text(&t, 1), "five");
    let max = t.max_scroll_offset();
    assert_eq!(max, 3);
    assert_eq!(view_text(&t, 0, 0), "four");
    assert_eq!(view_text(&t, 0, max), "one");
    assert_eq!(view_text(&t, 1, max), "two");
    assert_eq!(view_text(&t, 0, max - 1), "two");
    assert_eq!(view_text(&t, 1, max - 1), "three");
    t.feed(b"\x1b[3J");
    // ED 3 clears scrollback but leaves the screen intact.
    assert_eq!(t.scrollback_len(), 0);
    assert_eq!(row_text(&t, 0), "four");
    assert_eq!(t.max_scroll_offset(), 0);
}

#[test]
fn sgr_attributes_and_extended_colors() {
    let mut t = Terminal::new(20, 2, 10);
    t.feed(b"\x1b[1;2;3;4;9;53;31;44mA\x1b[0m");
    t.feed(b"\x1b[38;2;1;2;3;48;5;200mB\x1b[0m");
    t.feed(b"\x1b[38:5:196;48:2::10:20:30mC\x1b[0m");
    t.feed(b"\x1b[4:2;58:5:33mD\x1b[0m");
    t.feed(b"\x1b[4:3mE\x1b[24mF\x1b[7;8;9mG\x1b[27;28;29mH");
    let cells = &t.lines()[0].cells;
    assert_eq!(cells[0].ch, 'A');
    let a = &cells[0];
    assert!(a.attrs.bold && a.attrs.dim && a.attrs.italic && a.attrs.strike && a.attrs.overline);
    assert_eq!(a.attrs.underline, UnderlineStyle::Single);
    assert_eq!(a.fg, Color::Indexed(1));
    assert_eq!(a.bg, Color::Indexed(4));
    let b = &cells[1];
    assert_eq!(b.fg, Color::Rgb(1, 2, 3));
    assert_eq!(b.bg, Color::Indexed(200));
    let c = &cells[2];
    assert_eq!(c.fg, Color::Indexed(196));
    assert_eq!(c.bg, Color::Rgb(10, 20, 30));
    let d = &cells[3];
    assert_eq!(d.attrs.underline, UnderlineStyle::Double);
    assert_eq!(d.underline_color, Color::Indexed(33));
    assert_eq!(cells[4].attrs.underline, UnderlineStyle::Curly);
    assert_eq!(cells[5].attrs.underline, UnderlineStyle::None);
    assert!(cells[6].attrs.reverse && cells[6].attrs.hidden && cells[6].attrs.strike);
    assert!(!cells[7].attrs.reverse && !cells[7].attrs.hidden && !cells[7].attrs.strike);
    // Default vs indexed vs RGB resolution against a custom theme.
    t.set_theme_colors(
        [250, 250, 250],
        [10, 20, 30],
        [255, 0, 0],
        [[0u8; 3]; 16],
        false,
    );
    assert_eq!(t.rgb_for(Color::Default), [250, 250, 250]);
    assert_eq!(t.bg_rgb_for(Color::Default), [10, 20, 30]);
    assert_eq!(t.rgb_for(Color::Rgb(1, 2, 3)), [1, 2, 3]);
    assert_eq!(t.rgb_for(Color::Indexed(1)), t.palette_color(1));
    assert_eq!(t.theme_cursor(), [255, 0, 0]);
}

#[test]
fn cursor_erase_and_edit_operations() {
    let mut t = Terminal::new(8, 4, 10);
    t.feed(b"abcdefgh\r\n12345678\r\nABCDEFGH\r\n");
    t.feed(b"\x1b[2;3H");
    assert_eq!(t.cursor_position(), (2, 1));
    t.feed(b"\x1b[2K");
    assert_eq!(row_text(&t, 1), "");
    t.feed(b"\x1b[2;1HABCDEFGH\x1b[2;4H\x1b[1K");
    assert_eq!(row_text(&t, 1), "    EFGH");
    t.feed(b"\x1b[2;1H\x1b[K");
    assert_eq!(row_text(&t, 1), "");
    t.feed(b"\x1b[1;1HX\x1b[1@Y\x1b[P");
    assert_eq!(row_text(&t, 0), "XYcdefg");
    t.feed(b"\x1b[2;1H\x1b[2L");
    assert_eq!(row_text(&t, 1), "");
    assert_eq!(row_text(&t, 2), "");
    t.feed(b"\x1b[1;1H\x1b[2M");
    assert_eq!(row_text(&t, 0), "");
    // Save/restore cursor and DECSCUSR.
    t.feed(b"\x1b[3;4H\x1b7\x1b[1;1H\x1b8");
    assert_eq!(t.cursor_position(), (3, 2));
    t.feed(b"\x1b[5 q");
    assert_eq!(t.cursor_shape, CursorShape::Bar);
    assert!(t.cursor_blink);
    t.feed(b"\x1b[2 q");
    assert_eq!(t.cursor_shape, CursorShape::Block);
    assert!(!t.cursor_blink);
    t.feed(b"\x1b[?25l");
    assert!(!t.cursor_visible);
    t.feed(b"\x1b[?25h");
    assert!(t.cursor_visible);
    // If/Else style cursor clamp on resize.
    t.resize(4, 2);
    assert!(t.cursor_position().0 < 4 && t.cursor_position().1 < 2);
}

#[test]
fn alt_screen_preserves_primary_and_restores_cursor() {
    let mut t = Terminal::new(10, 3, 10);
    t.feed(b"primary\x1b[2;3H");
    let saved_cursor = t.cursor_position();
    t.feed(b"\x1b[?1049h");
    assert!(t.alt_active());
    assert_eq!(row_text(&t, 0), "");
    t.feed(b"alt text\x1b[?1049l");
    assert!(!t.alt_active());
    assert_eq!(row_text(&t, 0), "primary");
    assert_eq!(t.cursor_position(), saved_cursor);
    // Mode 47 flips screens without touching the primary grid.
    t.feed(b"\x1b[?47halt\x1b[?47l");
    assert!(!t.alt_active());
    assert_eq!(row_text(&t, 0), "primary");
}

#[test]
fn horizontal_cursor_move_preserves_cursor_outside_scroll_region() {
    let mut t = Terminal::new(10, 5, 10);
    t.feed(b"\x1b[2;3r\x1b[5;1H\x1b[3C");
    assert_eq!(t.cursor_position(), (3, 4));
    // Moving down below the region stays on the last row.
    t.feed(b"\x1b[1B");
    assert_eq!(t.cursor_position(), (3, 4));
    // Moving up from below the region is clamped to the region top.
    t.feed(b"\x1b[9A");
    assert_eq!(t.cursor_position(), (3, 1));
    // A cursor above the region clamps at row 0 when moving up.
    t.feed(b"\x1b[1;1H\x1b[A");
    assert_eq!(t.cursor_position(), (0, 0));
}

#[test]
fn scroll_region_scrolls_only_between_margins() {
    let mut t = Terminal::new(4, 4, 10);
    t.feed(b"1111\r\n2222\r\n3333\r\n4444");
    t.feed(b"\x1b[2;3r\x1b[3;1H\n");
    assert_eq!(row_text(&t, 0), "1111");
    assert_eq!(row_text(&t, 1), "3333");
    assert_eq!(row_text(&t, 2), "");
    assert_eq!(row_text(&t, 3), "4444");
    t.feed(b"\x1b[r");
    t.feed(b"\x1b[4;1H\nnew");
    assert_eq!(row_text(&t, 0), "3333");
    assert_eq!(row_text(&t, 3), "new");
}

#[test]
fn osc_title_cwd_hyperlinks_clipboard_and_shell_markers() {
    let mut t = Terminal::new(20, 3, 10);
    t.feed(b"\x1b]2;hello title\x07");
    assert_eq!(t.title, "hello title");
    t.feed(b"\x1b]7;file://host/tmp/some%20dir\x1b\\");
    assert_eq!(t.cwd.as_deref(), Some("/tmp/some dir"));
    t.feed(b"\x1b]8;id=7;https://example.com\x1b\\link\x1b]8;;\x1b\\ tail");
    assert_eq!(row_text(&t, 0), "link tail");
    let cell = &t.lines()[0].cells[0];
    let link_id = cell.hyperlink.expect("hyperlink id");
    assert_eq!(
        t.hyperlinks.get(&link_id).map(String::as_str),
        Some("https://example.com")
    );
    assert_eq!(t.lines()[0].cells[5].hyperlink, None);
    t.feed(b"\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(
        t.take_clipboard_requests(),
        vec![ClipboardRequest::Write {
            targets: "c".to_string(),
            data: b"hello".to_vec(),
        }]
    );
    assert!(t.take_clipboard_requests().is_empty());
    t.feed(b"\x1b]133;A\x07$ \x1b]133;B\x07echo hi\x1b]133;D;0\x07");
    assert!(!t.prompt_markers.is_empty());
    t.feed(b"\x07");
    assert!(t.take_bell());
    assert!(!t.take_bell());
    // Incomplete sequences do not leak into the grid.
    t.feed(b"\x1b]0;unterminated\x1b[31mred\x1b[0m");
    assert_eq!(t.title, "hello title");
    let grid: String = (0..t.rows).map(|r| row_text(&t, r)).collect();
    assert!(grid.contains("red"), "{grid:?}");
}

#[test]
fn osc_notifications_cover_9_99_and_777() {
    let mut t = Terminal::new(20, 3, 10);
    t.feed(b"\x1b]9;Build finished\x07");
    assert_eq!(
        t.take_notifications(),
        vec![Notification {
            title: String::new(),
            body: "Build finished".into(),
        }]
    );
    t.feed(b"\x1b]777;notify;Deploy;Staging is live\x1b\\");
    assert_eq!(
        t.take_notifications(),
        vec![Notification {
            title: "Deploy".into(),
            body: "Staging is live".into(),
        }]
    );
    // OSC 99 chunks with d=0 accumulate until d=1 (or omitted).
    t.feed(b"\x1b]99;i=job1:d=0:p=title;Nightly\x1b\\");
    t.feed(b"\x1b]99;i=job1:d=0:p=body;step \x1b\\");
    assert!(t.take_notifications().is_empty());
    t.feed(b"\x1b]99;i=job1:p=body;done\x1b\\");
    assert_eq!(
        t.take_notifications(),
        vec![Notification {
            title: "Nightly".into(),
            body: "step done".into(),
        }]
    );
    // Control characters are stripped from untrusted payloads.
    t.feed(b"\x1b]9;hello\x01world\x1b\\");
    assert_eq!(
        t.take_notifications(),
        vec![Notification {
            title: String::new(),
            body: "helloworld".into(),
        }]
    );
    // Unrelated OSC 777 commands are ignored.
    t.feed(b"\x1b]777;notify-only;foo\x1b\\");
    assert!(t.take_notifications().is_empty());
}

#[test]
fn private_modes_and_terminal_state() {
    let mut t = Terminal::new(10, 2, 10);
    t.feed(b"\x1b[?2004h\x1b[?1h\x1b[?1000h\x1b[?1006h\x1b[?1004h\x1b[?12l");
    assert!(t.bracketed_paste);
    assert!(t.app_cursor_keys);
    assert_eq!(t.mouse_mode, MouseMode::Click);
    assert_eq!(t.mouse_encoding, MouseEncoding::Sgr);
    assert!(t.focus_reporting);
    assert!(!t.cursor_blink);
    t.feed(b"\x1b[?1003h\x1b[?1015h");
    assert_eq!(t.mouse_mode, MouseMode::Move);
    assert_eq!(t.mouse_encoding, MouseEncoding::Urxvt);
    t.feed(b"\x1b[?1005h");
    assert_eq!(t.mouse_encoding, MouseEncoding::Utf8);
    t.feed(b"\x1b[?1000l\x1b[?1006h");
    // Disabling 1000 leaves 1003 (move tracking) active.
    assert_eq!(t.mouse_mode, MouseMode::Move);
    t.feed(b"\x1b[?1003l");
    assert_eq!(t.mouse_mode, MouseMode::Off);
    t.feed(b"\x1b[?2026h");
    assert!(t.synchronized_output);
    t.feed(b"\x1b[?2026l");
    assert!(!t.synchronized_output);
    t.feed(b"\x1b[?7l");
    assert!(!t.auto_wrap);
    t.feed(b"\x1b[20h");
    assert!(t.newline_mode);
    t.feed(b"\x1b[4h");
    assert!(t.insert_mode);
    let fg = t.theme_default_fg();
    let bg = t.theme_default_bg();
    t.feed(b"\x1b[?5h");
    assert_eq!(t.default_fg, bg);
    assert_eq!(t.default_bg, fg);
    t.feed(b"\x1b[?5l");
    assert_eq!(t.default_fg, fg);
    assert_eq!(t.default_bg, bg);
}

#[test]
fn parser_handles_utf8_and_invalid_bytes() {
    let mut t = Terminal::new(12, 2, 10);
    t.feed("سلام".as_bytes());
    assert_eq!(row_text(&t, 0), "سلام");
    t.feed(b"\xffA");
    assert_eq!(t.row_text_for_test(), "سلام\u{fffd}A");
    // Split UTF-8 sequence across feeds.
    t.feed(&"€".as_bytes()[..2]);
    t.feed(&"€".as_bytes()[2..]);
    assert_eq!(t.lines()[0].cells[6].ch, '€');
}

trait RowTextExt {
    fn row_text_for_test(&self) -> String;
}
impl RowTextExt for Terminal {
    fn row_text_for_test(&self) -> String {
        row_text(self, 0)
    }
}

#[test]
fn kitty_keyboard_stack_and_legacy_encoding() {
    let mut t = Terminal::new(10, 2, 10);
    // Legacy defaults.
    assert_eq!(t.encode_key(&key(KITTY_KEY_UP, 0, None)), b"\x1b[A");
    assert_eq!(
        t.encode_key(&key(KITTY_KEY_UP, KITTY_MOD_CTRL, None)),
        b"\x1b[1;5A"
    );
    assert_eq!(t.encode_key(&key('a' as u32, 0, Some("a"))), b"a");
    assert_eq!(
        t.encode_key(&key('a' as u32, KITTY_MOD_CTRL, Some("a"))),
        vec![1]
    );
    assert_eq!(
        t.encode_key(&key('b' as u32, KITTY_MOD_ALT, Some("b"))),
        b"\x1bb"
    );
    t.feed(b"\x1b[?1h");
    assert_eq!(t.encode_key(&key(KITTY_KEY_UP, 0, None)), b"\x1bOA");
    assert_eq!(
        t.encode_key(&key(KITTY_KEY_LEFT, KITTY_MOD_CTRL, None)),
        b"\x1b[1;5D"
    );

    // Query and push/pop.
    t.feed(b"\x1b[?u");
    assert_eq!(t.take_responses(), b"\x1b[?0u");
    t.feed(b"\x1b[>1u");
    assert_eq!(t.kitty_keyboard_flags(), KITTY_KB_DISAMBIGUATE);
    // Disambiguate-only keeps plain Enter/Tab/Backspace legacy while still
    // reporting Escape and modified keys through CSI-u.
    assert_eq!(t.encode_key(&key(KITTY_KEY_ENTER, 0, None)), b"\r");
    assert_eq!(t.encode_key(&key(KITTY_KEY_TAB, 0, None)), b"\t");
    assert_eq!(t.encode_key(&key(KITTY_KEY_BACKSPACE, 0, None)), vec![0x7f]);
    assert_eq!(t.encode_key(&key(KITTY_KEY_ESCAPE, 0, None)), b"\x1b[27u");
    t.feed(b"\x1b[?u");
    assert_eq!(t.take_responses(), b"\x1b[?1u");
    t.feed(b"\x1b[>5u");
    assert_eq!(t.kitty_keyboard_flags(), 5);
    t.feed(b"\x1b[<u");
    assert_eq!(t.kitty_keyboard_flags(), 1);
    t.feed(b"\x1b[=13;2u");
    assert_eq!(t.kitty_keyboard_flags(), 1 | 13);
    t.feed(b"\x1b[=4;3u");
    assert_eq!(t.kitty_keyboard_flags(), 9);

    // Encoding under disambiguate + all keys + report events + alternate keys + associated text.
    t.feed(b"\x1b[=31;1u");
    assert_eq!(t.kitty_keyboard_flags(), 31);
    assert_eq!(
        t.encode_key(&key(KITTY_KEY_ESCAPE, 0, None)),
        b"\x1b[27;1:1u"
    );
    assert_eq!(
        t.encode_key(&key(KITTY_KEY_ENTER, 0, None)),
        b"\x1b[13;1:1u"
    );
    assert_eq!(
        t.encode_key(&KeyInput {
            code: 'a' as u32,
            text: Some("a".into()),
            ..Default::default()
        }),
        b"\x1b[97;1:1;97u"
    );
    assert_eq!(
        t.encode_key(&KeyInput {
            code: 'b' as u32,
            shifted: Some('B' as u32),
            base_layout: Some('b' as u32),
            text: Some("B".into()),
            mods: KITTY_MOD_SHIFT,
            ..Default::default()
        }),
        b"\x1b[98:66:98;2:1;66u"
    );
    assert_eq!(
        t.encode_key(&KeyInput {
            code: KITTY_KEY_BACKSPACE,
            event_type: KeyEventType::Release,
            ..Default::default()
        }),
        b"\x1b[127;1:3u"
    );
    // The stack only contains the earlier pushed values (0 then 1).
    t.feed(b"\x1b[<u");
    assert_eq!(t.kitty_keyboard_flags(), 0);
    t.feed(b"\x1b[<u");
    assert_eq!(t.kitty_keyboard_flags(), 0);
    t.feed(b"\x1b[<u");
    assert_eq!(t.kitty_keyboard_flags(), 0);
}

#[test]
fn responses_queries_and_dcs() {
    let mut t = Terminal::new(10, 3, 10);
    t.feed(b"\x1b[c");
    assert_eq!(t.take_responses(), b"\x1b[?62;c");
    t.feed(b"\x1b[>c");
    assert_eq!(t.take_responses(), b"\x1b[>0;2;0c");
    t.feed(b"\x1b[6n");
    assert_eq!(t.take_responses(), b"\x1b[1;1R");
    t.feed(b"\x1b[2;3H\x1b[?6n");
    assert_eq!(t.take_responses(), b"\x1b[?2;3R");
    t.feed(b"\x1b]10;?\x07");
    assert!(t.take_responses().starts_with(b"\x1b]10;rgb:"));
    t.feed(b"\x1b]11;#010203\x07\x1b]11;?\x07");
    let response = t.take_responses();
    assert!(
        response.starts_with(b"\x1b]11;rgb:0101/0202/0303\x1b\\"),
        "{response:?}"
    );
    t.feed(b"\x1bP+q544e\x1b\\");
    assert_eq!(t.take_responses(), b"\x1bP1+r544E=6461726B79\x1b\\");
    t.feed(b"\x1bP+q524742;5463;544e\x1b\\");
    let response = t.take_responses();
    // RGB -> 8/8/8, Tc is a boolean, unknown/other? Tn resolves too.
    let text = String::from_utf8_lossy(&response).into_owned();
    assert!(text.contains("\x1bP1+r524742=382F382F38\x1b\\"), "{text:?}");
    assert!(text.contains("\x1bP1+r5463\x1b\\"), "{text:?}");
    t.feed(b"\x1bP+q58595a\x1b\\");
    assert_eq!(t.take_responses(), b"\x1bP0+r58595A\x1b\\");
    t.set_theme_colors([1, 2, 3], [4, 5, 6], [7, 8, 9], [[0u8; 3]; 16], true);
    t.feed(b"\x1b[?996n");
    assert_eq!(t.take_responses(), b"\x1b[?997;2n");
}

#[test]
fn kitty_graphics_transfer_placement_and_delete() {
    let mut t = Terminal::new(10, 4, 10);
    t.feed(b"\x1b[2;2H");
    // Raw RGB 2x1 pixels: (255,0,0), (0,255,0).
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1;/wAAAP8A\x1b\\");
    assert_eq!(t.graphics.images.len(), 1);
    let image = t.graphics.images.values().next().unwrap();
    assert_eq!((image.width, image.height), (2, 1));
    assert_eq!(image.pixels, vec![255, 0, 0, 255, 0, 255, 0, 255]);
    assert_eq!(t.graphics.placements.len(), 1);
    let placement = &t.graphics.placements[0];
    assert_eq!((placement.cell_x, placement.cell_y), (1, 1));
    // The assigned image id is reported back so `a=p` can reference it later.
    let reply = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(reply.contains("i=1") && reply.contains("OK"), "{reply:?}");

    // PNG transfer with explicit placement and chunked payload.
    let png = b"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGPgEpH7DwABpAE8k4sOtwAAAABJRU5ErkJggg==";
    let (a, b) = png.split_at(20);
    let mut seq = b"\x1b_Ga=t,f=100,i=42,m=1;".to_vec();
    seq.extend_from_slice(a);
    seq.extend_from_slice(b"\x1b\\\x1b_Gm=0;");
    seq.extend_from_slice(b);
    seq.extend_from_slice(b"\x1b\\");
    t.feed(&seq);
    let img = t.graphics.images.get(&42).expect("png image stored");
    assert_eq!((img.width, img.height), (1, 1));
    assert_eq!(img.pixels, vec![10, 20, 30, 255]);
    t.feed(b"\x1b_Ga=p,i=42,c=2,r=1,X=1,Y=2,z=-1;\x1b\\");
    assert_eq!(t.graphics.placements.len(), 2);
    let p = t.graphics.placements.last().unwrap();
    assert_eq!(p.image_id, 42);
    assert_eq!(
        (p.cols, p.rows, p.x_offset, p.y_offset, p.z_index),
        (2, 1, 1, 2, -1)
    );
    // Delete placements for image 42, keep image 1 + its placement.
    t.feed(b"\x1b_Ga=d,d=p,i=42\x1b\\");
    assert_eq!(t.graphics.placements.len(), 1);
    assert!(t.graphics.images.contains_key(&42));
    // `d=i` removes placements only; `d=I` frees the image data too.
    t.feed(b"\x1b_Ga=d,d=i,i=1\x1b\\");
    assert_eq!(t.graphics.images.len(), 2);
    assert!(t.graphics.placements.is_empty());
    t.feed(b"\x1b_Ga=d,d=I,i=1\x1b\\");
    assert_eq!(t.graphics.images.len(), 1);
    assert!(t.graphics.images.contains_key(&42));
    t.feed(b"\x1b_Ga=d,d=I,i=42\x1b\\");
    assert!(t.graphics.images.is_empty());
    // Quiet mode suppresses successful replies.
    let _ = t.take_responses();
    t.feed(b"\x1b_Ga=q,i=9,q=1;\x1b\\");
    assert!(t.take_responses().is_empty());
    // Errors produce a response with an error code.
    t.feed(b"\x1b_Ga=t,f=24;i***\x1b\\");
    let response = t.take_responses();
    assert!(
        String::from_utf8_lossy(&response).contains("EBADB64"),
        "{response:?}"
    );
}

#[test]
fn resize_preserves_content_and_tracks_dirty_state() {
    let mut t = Terminal::new(10, 2, 10);
    t.feed(b"hello\r\nwor");
    assert!(t.dirty);
    t.clear_dirty();
    assert!(!t.dirty);
    t.feed(b"!");
    assert!(t.dirty);
    t.clear_dirty();
    t.resize(4, 3);
    assert_eq!(t.cols, 4);
    assert_eq!(t.rows, 3);
    assert!(t.dirty);
    // Width changes reflow soft lines (and overlong hard lines) instead of
    // truncating them.
    assert_eq!(row_text(&t, 0), "hell");
    assert_eq!(row_text(&t, 1), "o");
    assert_eq!(row_text(&t, 2), "wor!");
    assert!(t.lines()[0].wrapped);
    assert!(!t.lines()[1].wrapped);
    t.resize(2, 2);
    assert_eq!(t.cols, 2);
    assert_eq!(t.rows, 2);
    assert_eq!(row_text(&t, 0), "wo");
    assert_eq!(row_text(&t, 1), "r!");
    // Alternate character set maps ASCII to DEC line-drawing glyphs.
    t.feed(b"\x1b[1;1H\x1b(0q\x1b(Bq");
    assert_eq!(t.lines()[0].cells[0].ch, '─');
    assert_eq!(t.lines()[0].cells[1].ch, 'q');
}

#[test]
fn cursor_queries_origin_mode_and_tab_stops() {
    let mut t = Terminal::new(20, 5, 10);
    t.feed(b"\x1b[2;10r\x1b[?6h");
    // Origin mode homes the cursor at the scroll top (row 2, 1-based).
    assert_eq!(t.cursor_position(), (0, 1));
    t.feed(b"\x1b[2;3H");
    assert_eq!(t.cursor_position(), (2, 2));
    // Cursor position report in origin mode is relative to the margin.
    t.feed(b"\x1b[6n");
    assert!(String::from_utf8_lossy(&t.take_responses()).contains("2;3"));
    t.feed(b"\x1b[?6l\x1b[4;1H");
    assert_eq!(t.cursor_position(), (0, 3));
    t.feed(b"\x1b[3g");
    t.feed(b"\t");
    assert_eq!(t.cursor_position(), (19, 3));
}

#[test]
fn hostile_osc_strings_do_not_panic() {
    let mut t = Terminal::new(80, 24, 100);
    // Multibyte UTF-8 must never be split inside percent or hex decoding.
    t.feed("\x1b]7;file:///tmp/%aé\x07".as_bytes());
    assert!(t.cwd.is_none());
    t.feed("\x1b]7;file:///tmp/%C3%A9\x07".as_bytes());
    assert_eq!(t.cwd.as_deref(), Some("/tmp/é"));
    t.feed("\x1b]11;#aébcd\x07".as_bytes());
    t.feed("\x1b]4;1;#ééé\x07".as_bytes());
    t.feed("\x1b]10;rgb:é/12/34\x07".as_bytes());
    t.feed(b"\x1b]52;c;not-base64!\x07");
    assert!(t.default_bg == [0x15, 0x1c, 0x24] || t.default_bg != [0, 0, 0]);
}

#[test]
fn kitty_graphics_rejects_oversized_images() {
    let mut t = Terminal::new(80, 24, 100);
    // 60000×60000 RGBA PNG header: valid signature/IHDR, but far beyond the cap.
    t.feed(b"\x1b_Ga=t,f=100;");
    t.feed(b"iVBORw0KGgoAAAANSUhEUgAA6mAAAOpgCAYAAACA0nVCAAAAAElFTkSuQmCC");
    t.feed(b"\x1b\\");
    assert!(t.graphics.images.is_empty());
    // Raw RGBA with an enormous declared size is rejected before allocating.
    t.feed(b"\x1b_Ga=t,f=32,s=20000,v=20000;AAAA\x1b\\");
    assert!(t.graphics.images.is_empty());
}

#[test]
fn kitty_placement_reply_does_not_duplicate_image_id() {
    let mut t = Terminal::new(10, 4, 10);
    t.feed(b"\x1b_Ga=t,f=24,s=2,v=1,i=1;/wAAAP8A\x1b\\");
    let _ = t.take_responses();
    t.feed(b"\x1b_Ga=p,i=1,p=2;\x1b\\");
    assert_eq!(t.take_responses(), b"\x1b_Gi=1,p=2;OK\x1b\\");
}

#[test]
fn ctrl_symbol_keys_map_to_control_bytes() {
    let t = Terminal::new(10, 2, 10);
    // Legacy encoding of Ctrl+<symbol> follows the C0 mapping, not xterm's
    // `1;<mod><char>` fallback.
    for (ch, byte) in [
        (' ', 0x00u8),
        ('/', 0x1f),
        ('[', 0x1b),
        ('\\', 0x1c),
        (']', 0x1d),
        ('^', 0x1e),
        ('_', 0x1f),
        ('@', 0x00),
        ('?', 0x7f),
        ('2', 0x00),
        ('6', 0x1e),
    ] {
        let encoded = t.encode_key(&key(ch as u32, KITTY_MOD_CTRL, Some(&ch.to_string())));
        assert_eq!(encoded, vec![byte], "Ctrl+{ch:?}");
    }
}

#[test]
fn window_pixel_queries_report_cell_and_screen_size() {
    let mut t = Terminal::new(80, 24, 10);
    t.cell_px = (9, 19);
    t.screen_px = (720, 456);
    t.feed(b"\x1b[14t");
    assert_eq!(t.take_responses(), b"\x1b[4;456;720t");
    t.feed(b"\x1b[16t");
    assert_eq!(t.take_responses(), b"\x1b[6;19;9t");
}

#[test]
fn kitty_placement_is_pinned_to_its_absolute_line() {
    let mut t = Terminal::new(10, 3, 10);
    t.feed(b"\x1b[3;1H");
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1;/wAAAP8A\x1b\\");
    assert_eq!(t.graphics.placements.len(), 1);
    let placed = t.graphics.placements[0].abs_row;
    assert_eq!(placed, 2);
    // Printing at the bottom pushes a line into the scrollback: the placement's
    // absolute line stays valid while the viewport start moves.
    t.feed(b"\x1b[3;1H\r\n\r\n");
    assert_eq!(t.scrolled_lines, 2);
    assert_eq!(t.graphics.placements[0].abs_row, placed);
    // C=1 keeps the cursor in place; the default (C=0) advances past it.
    t.feed(b"\x1b[1;1H");
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,C=1,c=4;/wAAAP8A\x1b\\");
    assert_eq!(t.cursor_position(), (0, 0));
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,c=4;/wAAAP8A\x1b\\");
    assert_eq!(t.cursor_position(), (4, 0));
}

#[test]
fn hyperlinks_are_dropped_when_their_cells_are_gone() {
    let mut t = Terminal::new(20, 2, 2);
    for id in 0..4200u32 {
        t.feed(format!("\x1b]8;id={id};https://example.com/{id}\x1b\\x\x1b]8;;\x1b\\").as_bytes());
    }
    assert!(
        t.hyperlinks.len() < 4200,
        "stale hyperlink targets were kept: {}",
        t.hyperlinks.len()
    );
}

fn assert_wide_consistent(t: &Terminal) {
    for line in t.lines() {
        let len = line.cells.len();
        for (i, cell) in line.cells.iter().enumerate() {
            if cell.width == 2 {
                assert!(
                    i + 1 < len && line.cells[i + 1].is_spacer(),
                    "orphan wide head at {i}"
                );
            } else if cell.width == 0 {
                assert!(
                    i > 0 && line.cells[i - 1].width == 2,
                    "orphan spacer at {i}"
                );
            }
        }
    }
}

#[test]
fn kitty_cursor_advance_natural_size_and_scroll() {
    let mut t = Terminal::new(10, 3, 10);
    t.cell_px = (10, 20);
    // 20x40 raw RGBA is 2 cells wide and 2 rows tall.
    let raw = [255u8, 0, 0, 255].repeat(20 * 40);
    let payload = {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(raw)
    };
    t.feed(format!("\x1b_Ga=T,f=32,s=20,v=40,i=9;{payload}\x1b\\").as_bytes());
    assert_eq!(t.cursor_position(), (2, 1));
    // At the bottom row the advance scrolls instead of clamping.
    t.feed(b"\x1b[3;9H");
    t.feed(format!("\x1b_Ga=T,f=32,s=20,v=40,i=9,C=1;{payload}\x1b\\").as_bytes());
    assert_eq!(t.cursor_position(), (8, 2));
    t.feed(format!("\x1b_Ga=T,f=32,s=20,v=40,i=9;{payload}\x1b\\").as_bytes());
    assert_eq!(t.cursor_position(), (0, 2));
    assert!(!t.dirty_rows.is_empty());
}

#[test]
fn kitty_non_display_commands_do_not_advance_cursor() {
    let mut t = Terminal::new(10, 3, 10);
    t.cell_px = (10, 20);
    t.feed(b"\x1b[2;3H");
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=5,c=1,r=1;/wAAAP8A\x1b\\");
    let after_place = t.cursor_position();
    assert_eq!(after_place, (3, 1));
    let _ = t.take_responses();
    // Query, transmit without display and delete do not move the cursor.
    t.feed(b"\x1b_Ga=q,i=5;\x1b\\");
    t.feed(b"\x1b_Ga=t,f=24,s=2,v=1,i=6,c=1,r=1;/wAAAP8A\x1b\\");
    t.feed(b"\x1b_Ga=d,d=p,i=5;\x1b\\");
    assert_eq!(t.cursor_position(), after_place);
}

#[test]
fn kitty_abandoned_chunk_does_not_pollute_next_command() {
    let mut t = Terminal::new(10, 3, 10);
    t.feed(b"\x1b_Ga=t,f=24,s=2,v=1,i=5,m=1;AAAA\x1b\\");
    assert!(t.graphics.images.is_empty());
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=6,q=1,c=1,r=1;/wAAAP8A\x1b\\");
    assert!(t.graphics.images.contains_key(&6));
    assert!(!t.graphics.images.contains_key(&5));
    assert_eq!(t.graphics.placements.len(), 1);
    assert!(t.take_responses().is_empty());
}

#[test]
fn kitty_plot_requires_image_id() {
    let mut t = Terminal::new(10, 3, 10);
    let _ = t.take_responses();
    t.feed(b"\x1b_Ga=p,i=0;\x1b\\");
    let reply = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(reply.contains("EINVAL"), "{reply:?}");
    assert!(t.graphics.images.is_empty());
    assert!(t.graphics.placements.is_empty());
}

#[test]
fn kitty_delete_cursor_uses_absolute_line() {
    let mut t = Terminal::new(10, 4, 10);
    t.feed(b"\x1b[2;1H");
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=1,C=1,c=1,r=1;/wAAAP8A\x1b\\");
    assert_eq!(t.graphics.placements[0].abs_row, 1);
    // Scroll two lines: the image stays on absolute line 1 (now scrollback).
    t.feed(b"\x1b[4;1H\r\n\r\n");
    assert_eq!(t.scrolled_lines, 2);
    // Same viewport cell as the old buggy compare, but a different abs line.
    t.feed(b"\x1b[2;1H\x1b_Ga=d,d=c;\x1b\\");
    assert_eq!(t.graphics.placements.len(), 1);
    // A placement on the current absolute line is removed as expected.
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=1,C=1,c=1,r=1;/wAAAP8A\x1b\\");
    assert_eq!(t.graphics.placements.len(), 2);
    t.feed(b"\x1b_Ga=d,d=c;\x1b\\");
    assert_eq!(t.graphics.placements.len(), 1);
}

#[test]
fn resize_pulls_history_back_without_drifting_absolute_lines() {
    let mut t = Terminal::new(10, 3, 10);
    t.feed(b"1\r\n2\r\n3\r\n4");
    assert_eq!(t.scrolled_lines, 1);
    t.resize(10, 4);
    assert_eq!(t.scrolled_lines, 0);
    assert_eq!(t.scrollback_len(), 0);
    assert_eq!(row_text(&t, 0), "1");
    t.resize(10, 5);
    assert_eq!(t.scrolled_lines, 0);
    assert_eq!(row_text(&t, 0), "1");
}

#[test]
fn erase_saved_lines_keeps_visible_placements() {
    let mut t = Terminal::new(10, 3, 10);
    t.feed(b"1\r\n2\r\n3\r\n4\r\n5");
    assert!(t.scrolled_lines >= 2);
    let before = t.scrolled_lines;
    t.feed(b"\x1b[1;1H\x1b_Ga=T,f=24,s=2,v=1,i=1,C=1,c=1,r=1;/wAAAP8A\x1b\\");
    let abs = t.graphics.placements[0].abs_row;
    assert_eq!(abs, before);
    // Fake a placement living in the scrollback.
    let mut old = t.graphics.placements[0].clone();
    old.abs_row = 0;
    t.graphics.placements.push(old);
    t.feed(b"\x1b[3J");
    assert_eq!(t.scrolled_lines, 0);
    assert_eq!(t.scrollback_len(), 0);
    assert_eq!(t.graphics.placements.len(), 1);
    assert_eq!(t.graphics.placements[0].abs_row, 0);
    assert_eq!(row_text(&t, 0), "3");
    assert_eq!(row_text(&t, 1), "4");
    assert_eq!(row_text(&t, 2), "5");
}

#[test]
fn osc8_client_ids_are_strings_and_isolated() {
    let mut t = Terminal::new(20, 2, 10);
    t.feed(b"\x1b]8;id=client-1;https://a\x1b\\A\x1b]8;;\x1b\\");
    t.feed(b"\x1b]8;;https://internal\x1b\\B\x1b]8;;\x1b\\");
    t.feed(b"\x1b]8;id=client-1;https://a2\x1b\\C\x1b]8;;\x1b\\");
    t.feed(b"\x1b]8;id=1;https://numeric\x1b\\D\x1b]8;;\x1b\\");
    let cells = &t.lines()[0].cells;
    let a = cells[0].hyperlink.unwrap();
    let b = cells[1].hyperlink.unwrap();
    let c = cells[2].hyperlink.unwrap();
    let d = cells[3].hyperlink.unwrap();
    assert_eq!(a, c);
    assert_ne!(a, b);
    assert_ne!(a, d);
    assert_ne!(b, d);
    assert_eq!(t.hyperlinks[&a], "https://a2");
    assert_eq!(t.hyperlinks[&b], "https://internal");
    assert_eq!(t.hyperlinks[&d], "https://numeric");
}

#[test]
fn prompt_markers_are_absolute_lines() {
    let mut t = Terminal::new(10, 3, 10);
    t.feed(b"1\r\n2\r\n3\r\n4");
    assert_eq!(t.scrolled_lines, 1);
    t.feed(b"\x1b[2;1H\x1b]133;A\x07");
    let marker = *t.prompt_markers.last().unwrap();
    assert_eq!(marker, t.scrolled_lines + 1);
    t.feed(b"\x1b[3;1H\r\n\r\n");
    assert!(t.scrolled_lines > 1);
    assert_eq!(*t.prompt_markers.last().unwrap(), marker);
}

#[test]
fn shell_integration_marks_track_prompt_command_and_output() {
    let mut t = Terminal::new(20, 4, 10);
    t.feed(b"\x1b]133;A\x07$ \x1b]133;B\x07echo hi\r\n\x1b]133;C\x07hi\r\n\x1b]133;D;0\x07");
    let kinds: Vec<char> = t.shell_marks().iter().map(|m| m.kind).collect();
    assert_eq!(kinds, vec!['A', 'B', 'C', 'D']);
    let c_line = t
        .shell_marks()
        .iter()
        .find(|m| m.kind == 'C')
        .unwrap()
        .abs_row;
    let d_mark = t.shell_marks().iter().find(|m| m.kind == 'D').unwrap();
    let d_line = d_mark.abs_row;
    assert!(d_line > c_line);
    assert_eq!(d_mark.exit_code, Some(0));
    assert!(!t.prompt_markers.contains(&c_line));
    assert!(t.prompt_markers.contains(&0));
    // Only prompt start marks are tracked for prompt navigation (not D/B/C).
    assert_eq!(t.prompt_markers, vec![0]);
}

#[test]
fn erase_display_drops_visible_prompt_marks_but_keeps_scrollback() {
    let mut t = Terminal::new(20, 3, 10);
    t.feed(b"\x1b]133;A\x07$ a\r\n\x1b]133;B\x07a\r\n\x1b]133;C\x07o\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ");
    let scrolled = t.scrolled_lines;
    let scrollback_marks = t
        .shell_marks()
        .iter()
        .filter(|mark| mark.abs_row < scrolled)
        .count();
    assert!(scrollback_marks >= 1);
    assert!(t.shell_marks().iter().any(|mark| mark.abs_row >= scrolled));
    assert!(t.prompt_markers.iter().any(|&row| row >= scrolled));

    t.feed(b"\x1b[2J");

    assert!(t.shell_marks().iter().all(|mark| mark.abs_row < scrolled));
    assert_eq!(t.shell_marks().len(), scrollback_marks);
    assert!(t.prompt_markers.iter().all(|&row| row < scrolled));
}

#[test]
fn erase_display_in_alt_screen_keeps_main_screen_prompt_marks() {
    let mut t = Terminal::new(20, 3, 10);
    t.feed(b"\x1b]133;A\x07$ ");
    let marks_before = t.shell_marks().len();
    assert_eq!(marks_before, 1);
    t.feed(b"\x1b[?1049h\x1b[2J");
    assert_eq!(t.shell_marks().len(), marks_before);
    assert_eq!(t.prompt_markers, vec![0]);
}

#[test]
fn shell_integration_keeps_nonzero_exit_code() {
    let mut t = Terminal::new(20, 4, 10);
    t.feed(b"\x1b]133;A\x07$ \x1b]133;B\x07false\r\n\x1b]133;C\x07\x1b]133;D;127\x07");
    let d = t
        .shell_marks()
        .iter()
        .rev()
        .find(|m| m.kind == 'D')
        .unwrap();
    assert_eq!(d.exit_code, Some(127));
    // Legacy `D` with no parameter keeps the mark with no exit code.
    t.feed(b"\x1b]133;D\x07");
    let last = t.shell_marks().last().unwrap();
    assert_eq!(last.kind, 'D');
    assert_eq!(last.exit_code, None);
    // Extra parameters after the exit code are tolerated.
    t.feed(b"\x1b]133;D;2;aid=42\x07");
    assert_eq!(t.shell_marks().last().unwrap().exit_code, Some(2));
}

#[test]
fn wide_cells_never_leave_orphans_after_edits() {
    let mut t = Terminal::new(8, 2, 10);
    t.feed("a中b".as_bytes());
    assert_wide_consistent(&t);
    // Delete the spacer half of the wide cell.
    t.feed(b"\x1b[1;3H\x1b[P");
    assert_wide_consistent(&t);
    assert_eq!(t.lines()[0].cells[1].ch, ' ');
    t.feed("中中".as_bytes());
    assert_wide_consistent(&t);
    // Insert in the middle of a wide glyph.
    t.feed(b"\x1b[1;1H\x1b[2@");
    assert_wide_consistent(&t);
    t.feed("中".as_bytes());
    assert_wide_consistent(&t);
    // Erase only the head half with ECH.
    t.feed(b"\x1b[1;2H\x1b[X");
    assert_wide_consistent(&t);
    // Erase range cutting a wide glyph from EL.
    t.feed("z中".as_bytes());
    t.feed(b"\x1b[1;2H\x1b[K");
    assert_wide_consistent(&t);
}

#[test]
fn xtgettcap_reports_implemented_capabilities() {
    let mut t = Terminal::new(10, 3, 10);
    t.feed(b"\x1bP+q536D756C78\x1b\\");
    let response = String::from_utf8_lossy(&t.take_responses()).into_owned();
    // Smulx (wavy underline) exposes a value.
    assert!(response.starts_with("\x1bP1+r536D756C78="), "{response:?}");
    t.feed(b"\x1bP+q544e\x1b\\");
    assert_eq!(t.take_responses(), b"\x1bP1+r544E=6461726B79\x1b\\");
}

#[test]
fn xtgettcap_names_are_case_sensitive_and_cover_kitty_caps() {
    let mut t = Terminal::new(10, 3, 10);
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02X}")).collect::<String>();
    let query = |t: &mut Terminal, name: &[u8]| {
        let encoded = hex(name);
        t.feed(format!("\x1bP+q{encoded}\x1b\\").as_bytes());
        String::from_utf8_lossy(&t.take_responses()).into_owned()
    };
    for name in [b"Tc".as_slice(), b"Su".as_slice()] {
        assert_eq!(query(&mut t, name), format!("\x1bP1+r{}\x1b\\", hex(name)));
    }
    for (name, value) in [
        (b"TN".as_slice(), b"darky".as_slice()),
        (b"RGB".as_slice(), b"8/8/8".as_slice()),
        (b"Co".as_slice(), b"256".as_slice()),
        (b"Ms".as_slice(), b"\x1b]52;%p1%s;%p2%s\x1b\\".as_slice()),
        (b"Ss".as_slice(), b"\x1b[%p1%d q".as_slice()),
        (b"Se".as_slice(), b"\x1b[0 q".as_slice()),
        (b"Smulx".as_slice(), b"\x1b[4:%p1%dm".as_slice()),
        (
            b"Setulc".as_slice(),
            b"\x1b[58:2:%p1%{65536}%/%d:%p1%{256}%/%{255}%&%d:%p1%{255}%&%d%;m".as_slice(),
        ),
        (b"Sync".as_slice(), b"\x1bP=%p1%ds\x1b\\".as_slice()),
    ] {
        assert_eq!(
            query(&mut t, name),
            format!("\x1bP1+r{}={}\x1b\\", hex(name), hex(value)),
            "{}",
            String::from_utf8_lossy(name)
        );
    }
    for name in [b"CY".as_slice(), b"tn".as_slice(), b"sync".as_slice()] {
        assert_eq!(
            query(&mut t, name),
            format!("\x1bP0+r{}\x1b\\", hex(name)),
            "{}",
            String::from_utf8_lossy(name)
        );
    }
}

#[test]
fn dcs_sync_toggles_synchronized_output() {
    let mut t = Terminal::new(10, 3, 10);
    t.feed(b"\x1bP=1s\x1b\\");
    assert!(t.synchronized_output);
    t.feed(b"\x1bP=0s\x1b\\");
    assert!(!t.synchronized_output);
}

#[test]
fn decslrm_margins_bound_editing_and_cursor() {
    let mut t = Terminal::new(10, 2, 10);
    t.feed(b"\x1b[1;1H0123456789");
    t.feed(b"\x1b[?69h\x1b[3;7s");
    assert_eq!(t.cursor_position(), (2, 0));
    t.feed(b"\x1b[?69$p");
    let response = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert_eq!(response, "\x1b[?69;1$y");
    // ICH inside the margins shifts only columns 3..7.
    t.feed(b"\x1b[2@");
    assert_eq!(row_text(&t, 0), "01  234789");
    // EL 2 clears only the margins, keeping columns outside them.
    t.feed(b"\x1b[1;1H\x1b[2K");
    assert_eq!(row_text(&t, 0), "01     789");
    // Cursor left/right clamp to the margins while active.
    t.feed(b"\x1b[1;1H\x1b[C\x1b[D\x1b[D");
    assert_eq!(t.cursor_position(), (2, 0));
    t.feed(b"\x1b[C\x1b[C\x1b[C\x1b[C\x1b[C\x1b[C");
    assert_eq!(t.cursor_position(), (6, 0));
    // CR returns to the left margin.
    t.feed(b"\r");
    assert_eq!(t.cursor_position(), (2, 0));
    // Disabling ?69 restores the full width.
    t.feed(b"\x1b[?69l\x1b[1;1H\x1b[2K");
    assert_eq!(row_text(&t, 0), "");
}

#[test]
fn decslrm_rejects_invalid_or_disabled_margins() {
    let mut t = Terminal::new(10, 2, 10);
    // Without ?69 the CSI s is treated as save-cursor, margins stay full.
    t.feed(b"\x1b[1;1H\x1b[3;7sX");
    assert_eq!(row_text(&t, 0), "X");
    // Inverted margins are ignored.
    t.feed(b"\x1b[?69h\x1b[7;3sY");
    assert_eq!(row_text(&t, 0), "XY");
    // Resize resets margins.
    t.feed(b"\x1b[3;7s");
    t.resize(10, 3);
    t.feed(b"\x1b[1;1H\x1b[2K");
    assert_eq!(row_text(&t, 0), "");
}

#[test]
fn random_input_never_panics() {
    // Deterministic pseudo-random stream: a cheap stand-in for a fuzzer that
    // runs in normal CI. Everything except panic-freedom is undefined here.
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut t = Terminal::new(40, 10, 200);
    let mut scratch = Vec::new();
    for round in 0..400 {
        let len = (next() % 2048) as usize;
        scratch.clear();
        for _ in 0..len {
            scratch.push((next() & 0xff) as u8);
        }
        // Sprinkle in real escape-sequence heads so more of the parser is hit.
        if round % 3 == 0 {
            scratch.extend_from_slice(b"\x1b]8;id=1;https://x\x1b\\");
        }
        if round % 5 == 0 {
            scratch.extend_from_slice(b"\x1b_Ga=t,f=32,s=2,v=2;AAAA\x1b\\");
        }
        if round % 7 == 0 {
            scratch.extend_from_slice(b"\x1b[?1049h\x1b[2J\x1b[3;4r\x1b[1;31m");
        }
        t.feed(&scratch);
        if round % 11 == 0 {
            t.resize(1 + (next() % 120) as usize, 1 + (next() % 40) as usize);
        }
        if round % 13 == 0 {
            t.feed(b"\x1b[S\x1b[T\n\x1bM");
        }
        t.take_responses();
    }
}

#[test]
fn decslrm_scrolls_only_inside_margins() {
    let initial = b"0123456789\r\nabcdefghij\r\nABCDEFGHIJ\r\nklmnopqrst";
    let mut t = Terminal::new(10, 4, 10);
    t.feed(initial);
    t.feed(b"\x1b[?69h\x1b[3;7s\x1b[S");
    assert_eq!(row_text(&t, 0), "01cdefg789");
    assert_eq!(row_text(&t, 1), "abCDEFGhij");
    assert_eq!(row_text(&t, 2), "ABmnopqHIJ");
    assert_eq!(row_text(&t, 3), "kl     rst");

    let mut t = Terminal::new(10, 4, 10);
    t.feed(initial);
    t.feed(b"\x1b[?69h\x1b[3;7s\x1b[T");
    assert_eq!(row_text(&t, 0), "01     789");
    assert_eq!(row_text(&t, 1), "ab23456hij");
    assert_eq!(row_text(&t, 2), "ABcdefgHIJ");
    assert_eq!(row_text(&t, 3), "klCDEFGrst");

    let mut t = Terminal::new(10, 4, 10);
    t.feed(initial);
    t.feed(b"\x1b[?69h\x1b[3;7s\x1b[2;1H\x1b[L");
    assert_eq!(row_text(&t, 0), "0123456789");
    assert_eq!(row_text(&t, 1), "ab     hij");
    assert_eq!(row_text(&t, 2), "ABcdefgHIJ");
    assert_eq!(row_text(&t, 3), "klCDEFGrst");
    assert_eq!(t.cursor_position(), (2, 1));

    let mut t = Terminal::new(10, 4, 10);
    t.feed(initial);
    t.feed(b"\x1b[?69h\x1b[3;7s\x1b[2;1H\x1b[M");
    assert_eq!(row_text(&t, 0), "0123456789");
    assert_eq!(row_text(&t, 1), "abCDEFGhij");
    assert_eq!(row_text(&t, 2), "ABmnopqHIJ");
    assert_eq!(row_text(&t, 3), "kl     rst");
    assert_eq!(t.cursor_position(), (2, 1));
}

#[test]
fn decslrm_origin_cursor_and_backspace_respect_left_margin() {
    let mut t = Terminal::new(10, 4, 10);
    t.feed(b"\x1b[?69h\x1b[3;7s");
    t.feed(b"\x1b[?6h");
    t.feed(b"\x1b[1;1H");
    assert_eq!(t.cursor_position(), (2, 0));
    t.feed(b"\x1b[1;4H");
    assert_eq!(t.cursor_position(), (5, 0));
    t.feed(b"\x1b[1;99H");
    assert_eq!(t.cursor_position(), (6, 0));
    // Vertical origin is relative to the scroll region.
    t.feed(b"\x1b[2;3r\x1b[1;1H");
    assert_eq!(t.cursor_position(), (2, 1));
    t.feed(b"\x1b[2;1H");
    assert_eq!(t.cursor_position(), (2, 2));
    // Backspace stops at the left margin.
    t.feed(b"\x08\x08\x08X");
    assert_eq!(t.cursor_position(), (3, 2));
    assert_eq!(row_text(&t, 2), "  X");
    // Disabling origin and margins restores column zero.
    t.feed(b"\x1b[?6l\x1b[?69l\x1b[1;1H\x08Y");
    assert_eq!(t.cursor_position(), (1, 0));
    assert_eq!(row_text(&t, 0), "Y");
}

#[test]
fn erase_saved_lines_resets_scroll_offset() {
    let mut t = Terminal::new(10, 2, 10);
    t.feed(b"one\r\ntwo\r\nthree\r\nfour");
    assert!(t.scrolled_lines >= 2);
    t.scroll_offset = 1;
    t.feed(b"\x1b[3J");
    assert_eq!(t.scrolled_lines, 0);
    assert_eq!(t.scroll_offset, 0);
    assert_eq!(t.scrollback_len(), 0);
}

#[test]
fn kitty_placements_are_capped_oldest_first() {
    let mut t = Terminal::new(10, 4, 10);
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=1;/wAAAP8A\x1b\\");
    assert_eq!(t.graphics.placements.len(), 1);
    let original_y = t.graphics.placements[0].cell_y;
    t.feed(b"\x1b[4;1H");
    for _ in 0..1025 {
        t.feed(b"\x1b_Ga=p,i=1,c=1,r=1\x1b\\");
    }
    assert_eq!(t.graphics.placements.len(), 1024);
    assert!(t.graphics.placements.iter().all(|p| p.cell_y != original_y));
}

#[test]
fn parser_rejects_overlong_utf8_and_flushes_on_esc() {
    let mut t = Terminal::new(20, 3, 10);
    for bytes in [
        &[0xc0u8, 0xaf][..],
        &[0xe0, 0x80, 0xaf][..],
        &[0xf0, 0x80, 0x80, 0xaf][..],
        &[0xf5, 0x80, 0x80, 0x80][..],
    ] {
        t.feed(bytes);
    }
    // Truncated sequence followed by ESC must flush a replacement and still
    // process the escape sequence.
    t.feed(b"\x1b[31m");
    t.feed(b"\xe2\x82");
    t.feed(b"\x1b[0mA");
    assert!(row_text(&t, 0).ends_with('A'));
    assert!(row_text(&t, 0).contains('\u{fffd}'));
}

#[test]
fn parser_bounds_escape_intermediates_and_overflow_strings() {
    let mut t = Terminal::new(20, 3, 10);
    // Huge escape intermediate run must stay bounded and still dispatch.
    let mut seq = Vec::from(b"\x1b".as_slice());
    seq.extend(std::iter::repeat_n(b' ', 100_000));
    seq.push(b'A');
    t.feed(&seq);
    // Oversized OSC/APC/DCS payloads are discarded instead of dispatched.
    let mut osc = Vec::from(b"\x1b]0;".as_slice());
    osc.extend(std::iter::repeat_n(b'x', 6 * 1024 * 1024 + 16));
    osc.extend_from_slice(b"\x07");
    t.feed(&osc);
    assert!(t.title.is_empty());
    let mut dcs = Vec::from(b"\x1bP+q".as_slice());
    dcs.extend(std::iter::repeat_n(b'A', 64 * 1024 + 16));
    dcs.extend_from_slice(b"\x1b\\");
    t.feed(&dcs);
    let mut apc = Vec::from(b"\x1b_Ga=t,f=24,s=2,v=1,i=1;".as_slice());
    apc.extend(std::iter::repeat_n(b'A', 8 * 1024 * 1024 + 16));
    apc.extend_from_slice(b"\x1b\\");
    t.feed(&apc);
    assert!(t.graphics.images.is_empty());
    assert_eq!(row_text(&t, 0), "");
}

#[test]
fn parser_csi_private_marker_in_params_ignored() {
    let mut t = Terminal::new(10, 2, 10);
    t.feed(b"a\x1b[1?2hb");
    assert_eq!(row_text(&t, 0), "ab");
}

#[test]
fn cell_combining_marks_capped() {
    let mut t = Terminal::new(10, 2, 10);
    t.feed(b"a");
    for _ in 0..10_000 {
        t.feed("\u{0301}".as_bytes());
    }
    let extra = t.lines()[0].cells[0].extra.as_deref().unwrap_or("");
    assert!(extra.len() <= 64, "extra was {} bytes", extra.len());
}

#[test]
fn osc_color_rejects_oversized_or_signed_hex() {
    let mut t = Terminal::new(10, 2, 10);
    let before = t.default_fg;
    t.feed(b"\x1b]10;rgb:ffffffff/0/0\x1b\\");
    t.feed(b"\x1b]10;rgb:+f/0/0\x1b\\");
    assert_eq!(t.default_fg, before);
}

#[test]
fn kitty_huge_rows_advance_clamped() {
    let mut t = Terminal::new(5, 3, 10);
    t.feed(b"\x1b_Ga=T,f=32,s=1,v=1,i=7,r=4294967295;/wAAAQ==\x1b\\");
    let (x, y) = t.cursor_position();
    assert!(x < t.cols && y < t.rows);
    assert!(t.scrolled_lines <= 3);
}

#[test]
fn kitty_png_grayscale_quota_enforced() {
    let mut t = Terminal::new(10, 3, 10);
    // Valid PNG header: 20000x20000 grayscale, RGBA expansion is 1.6 GB.
    t.feed(b"\x1b_Ga=t,f=100;iVBORw0KGgoAAAANSUhEUgAATiAAAE4gCAAAAADGGxnl\x1b\\");
    assert!(t.graphics.images.is_empty());
    let reply = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(reply.contains("EDECODE"), "{reply:?}");
}

#[test]
fn kitty_quiet_mode_2_and_delete_variants() {
    let mut t = Terminal::new(10, 4, 10);
    // q=2 suppresses both success and error replies.
    t.feed(b"\x1b_Ga=t,f=24,q=2;***\x1b\\");
    assert!(t.take_responses().is_empty());
    t.feed(b"\x1b_Ga=q,i=1,q=2\x1b\\");
    assert!(t.take_responses().is_empty());
    // Two images with explicit placement ids.
    t.feed(b"\x1b_Ga=t,f=24,s=2,v=1,i=10;/wAAAP8A\x1b\\");
    t.feed(b"\x1b_Ga=t,f=24,s=2,v=1,i=20;/wAAAP8A\x1b\\");
    let _ = t.take_responses();
    t.feed(b"\x1b_Ga=p,i=10,p=5,c=2,r=1\x1b\\");
    t.feed(b"\x1b_Ga=p,i=10,p=5,c=2,r=1\x1b\\");
    assert_eq!(t.graphics.placements.len(), 1);
    t.feed(b"\x1b_Ga=p,i=20,p=5,c=2,r=1\x1b\\");
    assert_eq!(t.graphics.placements.len(), 2);
    // d=p with both image and placement id only removes the matching pair.
    t.feed(b"\x1b_Ga=d,d=p,i=10,p=5\x1b\\");
    assert_eq!(t.graphics.placements.len(), 1);
    assert_eq!(t.graphics.placements[0].image_id, 20);
    // src_w/src_h clamp to the remaining image.
    t.feed(b"\x1b_Ga=p,i=20,p=6,x=1,y=0,w=99,h=99,c=1,r=1\x1b\\");
    let p = t.graphics.placements.last().unwrap();
    assert_eq!((p.src_w, p.src_h), (1, 1));
    // d=I frees image data and its placements.
    t.feed(b"\x1b_Ga=d,d=I,i=20\x1b\\");
    assert!(!t.graphics.images.contains_key(&20));
    assert!(t.graphics.placements.iter().all(|p| p.image_id != 20));
}

#[test]
fn kitty_keyboard_stack_bounded() {
    let mut t = Terminal::new(10, 2, 10);
    for i in 1..=200u8 {
        t.feed(format!("\x1b[>{}u", i % 32).as_bytes());
    }
    for _ in 0..64 {
        t.feed(b"\x1b[<u");
    }
    assert_eq!(t.kitty_keyboard_flags(), 200 % 32);
    t.feed(b"\x1b[<u");
    assert_eq!(t.kitty_keyboard_flags(), 0);
}

#[test]
fn wide_char_overwriting_spacer_cleans_head() {
    let mut t = Terminal::new(4, 1, 10);
    t.feed("中".as_bytes());
    assert_eq!(t.lines()[0].cells[0].width, 2);
    assert!(t.lines()[0].cells[1].is_spacer());
    t.feed(b"\x1b[1G\x1b[1C");
    t.feed("文".as_bytes());
    assert_eq!(row_text(&t, 0), " 文");
    assert_eq!(t.lines()[0].cells[0].width, 1);
    assert_eq!(t.lines()[0].cells[1].width, 2);
    assert!(t.lines()[0].cells[2].is_spacer());
    assert_wide_consistent(&t);

    // One column cannot hold a two-cell glyph.
    let mut narrow = Terminal::new(1, 1, 10);
    narrow.feed("中".as_bytes());
    assert_eq!(narrow.lines()[0].cells[0].width, 1);
    assert_wide_consistent(&narrow);
}

#[test]
fn combining_mark_at_last_column_wrap_next() {
    let mut t = Terminal::new(4, 1, 10);
    t.feed("abce".as_bytes());
    t.feed("\u{0301}".as_bytes());
    assert_eq!(t.lines()[0].cells[3].text(), "e\u{0301}");
    assert_eq!(t.lines()[0].cells[2].text(), "c");
}

#[test]
fn unicode_core_joins_grapheme_clusters_and_ignores_leading_combining() {
    let mut t = Terminal::new(14, 2, 10);
    // A combining mark at column 0 has no base cell and must not modify it.
    t.feed("\u{0301}".as_bytes());
    assert_eq!(row_text(&t, 0), "");
    assert_eq!(t.cursor_position(), (0, 0));

    t.feed(b"\x1b[?2027h");
    t.feed("👨‍👩‍👧‍👦".as_bytes());
    assert_eq!(t.lines()[0].cells[0].text(), "👨‍👩‍👧‍👦");
    assert_eq!(t.lines()[0].cells[0].width, 2);
    assert!(t.lines()[0].cells[1].is_spacer());
    assert_eq!(t.cursor_position(), (2, 0));

    // Regional indicator pairs form a single two-cell flag.
    t.feed("🇮🇷".as_bytes());
    assert_eq!(t.lines()[0].cells[2].text(), "🇮🇷");
    assert_eq!(t.lines()[0].cells[2].width, 2);
    assert!(t.lines()[0].cells[3].is_spacer());
    assert_eq!(t.cursor_position(), (4, 0));

    // Skin tone modifiers stay attached to the preceding emoji cell.
    t.feed("👍🏽".as_bytes());
    assert_eq!(t.lines()[0].cells[4].text(), "👍🏽");
    assert_eq!(t.lines()[0].cells[4].width, 2);
    assert!(t.lines()[0].cells[5].is_spacer());
    assert_eq!(t.cursor_position(), (6, 0));

    // Variation selectors still attach to their base without advancing.
    t.feed("e\u{0301}x".as_bytes());
    assert_eq!(t.lines()[0].cells[6].text(), "e\u{0301}");
    assert_eq!(t.lines()[0].cells[7].text(), "x");

    // With the mode off, the emoji codepoints retain per-codepoint cells.
    t.feed(b"\x1b[?2027l");
    t.feed(b"\x1b[1;1H");
    t.feed("🇮🇷".as_bytes());
    assert_eq!(t.lines()[0].cells[0].text(), "🇮");
    assert_eq!(t.lines()[0].cells[1].text(), "🇷");
}

#[test]
fn screen_resize_clamps_saved_cursor() {
    let mut t = Terminal::new(5, 3, 10);
    t.feed(b"\x1b[3;5H\x1b7");
    t.resize(2, 2);
    t.feed(b"\x1b8");
    let (x, y) = t.cursor_position();
    assert!(x < 2 && y < 2, "cursor out of bounds: {x},{y}");
}

#[test]
fn decslrm_insert_mode_and_cnl_cpl_respect_margins() {
    let mut t = Terminal::new(10, 3, 10);
    t.feed(b"\x1b[?69h\x1b[3;7s\x1b[?6h");
    // CNL/CPL/NEL return to the left margin.
    t.feed(b"\x1b[1;1H\x1b[2E");
    assert_eq!(t.cursor_position(), (2, 2));
    t.feed(b"\x1b[1F");
    assert_eq!(t.cursor_position(), (2, 1));
    t.feed(b"\x1bE");
    assert_eq!(t.cursor_position(), (2, 2));
    // DSR 6n subtracts the left margin under origin mode.
    t.feed(b"\x1b[6n");
    let reply = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(reply.starts_with("\x1b[3;1R"), "{reply:?}");
    // IRM shifts only within the horizontal margins.
    t.feed(b"\x1b[1;1H1234567890");
    t.feed(b"\x1b[1;1H\x1b[4hX");
    // Only columns inside the margins shift; columns 0..1 are untouched.
    assert_eq!(row_text(&t, 0), "  X1234");
    assert_eq!(row_text(&t, 1), "  67890");
    t.feed(b"\x1b[4l");
}

#[test]
fn ed2_preserves_scrollback_kitty_placements() {
    let mut t = Terminal::new(10, 3, 10);
    t.feed(b"1\r\n2\r\n3\r\n4\r\n5");
    t.feed(b"\x1b[3;1H\x1b_Ga=T,f=24,s=2,v=1,i=1,C=1,c=1,r=1;/wAAAP8A\x1b\\");
    let abs = t.graphics.placements[0].abs_row;
    t.feed(b"\x1b[3;1H\r\n\r\n\r\n");
    let scrolled = t.scrolled_lines;
    assert!(
        abs < scrolled,
        "placement {abs} not in scrollback {scrolled}"
    );
    t.feed(b"\x1b[2J");
    assert!(t.graphics.placements.iter().any(|p| p.abs_row == abs));
}

#[test]
fn kitty_delete_uppercase_p_frees_unused_image() {
    let mut t = Terminal::new(10, 3, 10);
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=1,p=1;/wAAAP8A\x1b\\");
    assert!(t.graphics.images.contains_key(&1));
    assert_eq!(t.graphics.placements.len(), 1);
    t.feed(b"\x1b_Ga=d,d=P,i=1,p=1\x1b\\");
    assert!(t.graphics.placements.is_empty());
    assert!(!t.graphics.images.contains_key(&1));
}

#[test]
fn kitty_abandoned_implicit_chunk_cleared_by_delete() {
    let mut t = Terminal::new(10, 3, 10);
    let _ = t.take_responses();
    t.feed(b"\x1b_Gf=32,s=1,v=1,m=1;AAAA\x1b\\");
    t.feed(b"\x1b_Ga=d,d=a\x1b\\");
    let reply = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(reply.contains("OK"), "{reply:?}");
    assert!(t.graphics.images.is_empty());
    assert!(t.graphics.placements.is_empty());
    // The next transfer must start cleanly instead of inheriting stale chunk state.
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=9,q=2;/wAAAP8A\x1b\\");
    assert!(t.graphics.images.contains_key(&9));
}

#[test]
fn decaln_fills_screen_and_resets_margins() {
    let mut t = Terminal::new(6, 3, 10);
    t.feed(b"abc\r\n\x1b[2;3r\x1b[?6h\x1b[?69h\x1b[2;5s\x1b[3;2H");
    t.feed(b"\x1b#8");
    for row in 0..3 {
        assert_eq!(row_text(&t, row), "EEEEEE");
    }
    assert_eq!(t.cursor_position(), (0, 0));
    // Origin mode and vertical margins are reset, so a line feed scrolls full screen.
    t.feed(b"\x1b[3;1H\nX");
    assert_eq!(row_text(&t, 0), "EEEEEE");
    assert_eq!(row_text(&t, 1), "EEEEEE");
    assert_eq!(row_text(&t, 2), "X");
    // Horizontal margins are reset, so output can reach the final column.
    t.feed(b"\x1b[1;1H123456");
    assert_eq!(row_text(&t, 0), "123456");
}

#[test]
fn insert_delete_lines_with_oversized_count_clear_instead_of_panicking() {
    let mut t = Terminal::new(5, 3, 10);
    t.feed(b"aaaaa\r\nbbbbb\r\nccccc");
    t.feed(b"\x1b[1;1H\x1b[999L");
    for row in 0..3 {
        assert_eq!(row_text(&t, row), "", "IL row {row}");
    }
    t.feed(b"ddddd\r\neeeee\r\nfffff\x1b[1;1H\x1b[999M");
    for row in 0..3 {
        assert_eq!(row_text(&t, row), "", "DL row {row}");
    }
}

#[test]
fn insert_delete_lines_with_oversized_count_respect_horizontal_margins() {
    let mut t = Terminal::new(6, 3, 10);
    t.feed(b"abcdef\r\nghijkl\r\nmnopqr");
    t.feed(b"\x1b[?69h\x1b[2;5s");
    t.feed(b"\x1b[1;1H\x1b[999L");
    assert_eq!(row_text(&t, 0), "a    f");
    assert_eq!(row_text(&t, 1), "g    l");
    assert_eq!(row_text(&t, 2), "m    r");
    let mut t = Terminal::new(6, 3, 10);
    t.feed(b"abcdef\r\nghijkl\r\nmnopqr");
    t.feed(b"\x1b[?69h\x1b[2;5s");
    t.feed(b"\x1b[2;2H\x1b[999M");
    assert_eq!(row_text(&t, 0), "abcdef");
    assert_eq!(row_text(&t, 1), "g    l");
    assert_eq!(row_text(&t, 2), "m    r");
}

#[test]
fn color_scheme_query_and_updates() {
    let mut t = Terminal::new(10, 2, 10);
    t.feed(b"\x1b[?996n");
    assert_eq!(t.take_responses(), b"\x1b[?997;1n");
    // 2031 off by default: theme changes do not emit update reports.
    t.set_theme_colors([1, 2, 3], [4, 5, 6], [7, 8, 9], [[0u8; 3]; 16], true);
    assert!(t.take_responses().is_empty());
    t.feed(b"\x1b[?2031h\x1b[?2031$p");
    assert_eq!(t.take_responses(), b"\x1b[?2031;1$y");
    t.set_theme_colors([1, 2, 3], [4, 5, 6], [7, 8, 9], [[0u8; 3]; 16], true);
    assert!(t.take_responses().is_empty(), "no report when unchanged");
    t.set_theme_colors([1, 2, 3], [4, 5, 6], [7, 8, 9], [[0u8; 3]; 16], false);
    assert_eq!(t.take_responses(), b"\x1b[?997;1n");
    t.feed(b"\x1b[?2031l\x1b[?2031$p");
    assert_eq!(t.take_responses(), b"\x1b[?2031;2$y");
}

#[test]
fn kitty_keyboard_stacks_are_per_screen() {
    let mut t = Terminal::new(10, 2, 10);
    t.feed(b"\x1b[>1u");
    assert_eq!(t.kitty_keyboard_flags(), 1);
    t.feed(b"\x1b[?1049h");
    assert_eq!(t.kitty_keyboard_flags(), 0);
    t.feed(b"\x1b[>5u");
    assert_eq!(t.kitty_keyboard_flags(), 5);
    t.feed(b"\x1b[?1049l");
    assert_eq!(t.kitty_keyboard_flags(), 1);
    t.feed(b"\x1b[?1049h");
    assert_eq!(t.kitty_keyboard_flags(), 5);
    t.feed(b"\x1b[<u");
    assert_eq!(t.kitty_keyboard_flags(), 0);
    t.feed(b"\x1b[?1049l");
    assert_eq!(t.kitty_keyboard_flags(), 1);
}

#[test]
fn mouse_modes_and_decrqm_coverage() {
    let mut t = Terminal::new(10, 2, 10);
    t.feed(b"\x1b[?1000h\x1b[?1002h\x1b[?1003h");
    assert_eq!(t.mouse_mode, MouseMode::Move);
    t.feed(b"\x1b[?1003l");
    assert_eq!(t.mouse_mode, MouseMode::Drag);
    t.feed(b"\x1b[?1002l");
    assert_eq!(t.mouse_mode, MouseMode::Click);
    t.feed(b"\x1b[?1000l");
    assert_eq!(t.mouse_mode, MouseMode::Off);
    t.feed(b"\x1b[?1005h\x1b[?1006h\x1b[?1015h\x1b[?2027h\x1b[?2031h\x1b[?8452h");
    for (mode, expected) in [
        (1000, 2),
        (1002, 2),
        (1003, 2),
        (1005, 2),
        (1006, 2),
        (1015, 1),
        (2027, 1),
        (2031, 1),
        (8452, 1),
    ] {
        t.feed(format!("\x1b[?{mode}$p").as_bytes());
        assert_eq!(
            t.take_responses(),
            format!("\x1b[?{mode};{expected}$y").as_bytes(),
            "mode {mode}"
        );
    }
}

#[test]
fn kitty_placements_are_scoped_to_alt_screen() {
    let mut t = Terminal::new(10, 3, 10);
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=1,C=1,c=1,r=1;/wAAAP8A\x1b\\");
    assert_eq!(t.graphics.placements.len(), 1);
    assert!(!t.graphics.placements[0].alt_screen);
    t.feed(b"\x1b[?1049h");
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=2,C=1,c=1,r=1;/wAAAP8A\x1b\\");
    assert_eq!(t.graphics.placements.len(), 2);
    assert!(t.graphics.placements[1].alt_screen);
    // Clearing the alt screen removes only alt-screen placements.
    t.feed(b"\x1b[2J");
    assert_eq!(t.graphics.placements.len(), 1);
    assert!(!t.graphics.placements[0].alt_screen);
    // Leaving and re-entering does not show primary placements on alt.
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=3,C=1,c=1,r=1;/wAAAP8A\x1b\\");
    t.feed(b"\x1b[?1049l");
    assert_eq!(t.graphics.placements.len(), 2);
    t.feed(b"\x1b[?1049h");
    // Fresh alt entry with clear wipes alt placements.
    assert_eq!(t.graphics.placements.len(), 1);
    assert!(!t.graphics.placements[0].alt_screen);
}

#[test]
fn kitty_crop_and_offset_parameters_follow_spec() {
    use base64::Engine as _;
    let mut t = Terminal::new(20, 5, 10);
    let raw = vec![0u8; 64 * 64 * 4];
    let payload = base64::engine::general_purpose::STANDARD.encode(raw);
    t.feed(format!("\x1b_Ga=t,f=32,s=64,v=64,i=7;{payload}\x1b\\").as_bytes());
    let _ = t.take_responses();
    t.feed(b"\x1b_Ga=p,i=7,x=10,y=20,w=30,h=40,X=3,Y=5,c=2,r=2\x1b\\");
    let p = t.graphics.placements.last().expect("placement");
    assert_eq!((p.src_x, p.src_y, p.src_w, p.src_h), (10, 20, 30, 40));
    assert_eq!((p.x_offset, p.y_offset), (3, 5));
    assert_eq!((p.cols, p.rows), (2, 2));
}

#[test]
fn osc_utf8_with_0x9c_byte_does_not_end_strings_early() {
    let mut t = Terminal::new(40, 4, 10);
    let title = "build ✅ done ✓ Ü";
    let mut osc = b"\x1b]0;".to_vec();
    osc.extend_from_slice(title.as_bytes());
    osc.extend_from_slice(b"\x1b\\");
    t.feed(&osc);
    assert_eq!(t.title, title);
    assert_eq!(row_text(&t, 0), "");

    t.feed("\x1b]9;✨ ready\x07".as_bytes());
    assert_eq!(
        t.take_notifications(),
        vec![Notification {
            title: String::new(),
            body: "✨ ready".into(),
        }]
    );
    assert_eq!(row_text(&t, 0), "");

    // A standalone C1 ST still terminates OSC.
    t.feed(b"\x9d0;legacy\x9c");
    assert_eq!(t.title, "legacy");
}

#[test]
fn parser_decodes_8bit_c1_controls_and_large_dcs() {
    let mut t = Terminal::new(10, 3, 10);
    // CSI 2;3 H via 8-bit C1 (0x9b) bytes.
    t.feed(b"\x9b2;3H");
    assert_eq!(t.cursor_position(), (2, 1));
    // OSC title with 8-bit ST terminator (0x9c).
    t.feed(b"\x9d2;c1-title\x9c");
    assert_eq!(t.title, "c1-title");
    // IND (0x84) advances one line, NEL (0x85) carriage-returns too.
    t.feed(b"\x9b1;1H\x84x");
    assert_eq!(t.cursor_position().1, 1);
    assert_eq!(t.lines()[0].cells[0].ch, ' ');
    t.feed(b"\x9b1;1H\x85y");
    assert_eq!(t.cursor_position(), (1, 1));
    // A DCS payload well above the old 64 KiB cap is delivered intact.
    let mut dcs = b"\x1bP+q".to_vec();
    dcs.extend(std::iter::repeat_n(b'4', 200_000));
    dcs.extend_from_slice(b"\x1b\\");
    t.feed(&dcs);
    assert!(!t.take_responses().is_empty());
}

#[test]
fn soft_wrap_reflow_shrink_expand_roundtrips_cursor() {
    let mut t = Terminal::new(80, 5, 100);
    let text: String = (0..100).map(|i| (b'a' + (i % 26) as u8) as char).collect();
    t.feed(text.as_bytes());
    assert_eq!(t.cursor_position(), (20, 1));
    assert!(t.lines()[0].wrapped);
    assert!(!t.lines()[1].wrapped);

    t.resize(40, 5);
    assert_eq!(t.cursor_position(), (20, 2));
    assert_eq!(row_text(&t, 0).len(), 40);
    assert_eq!(row_text(&t, 1).len(), 40);
    assert_eq!(row_text(&t, 2).len(), 20);
    assert!(t.lines()[0].wrapped);
    assert!(t.lines()[1].wrapped);
    assert!(!t.lines()[2].wrapped);

    t.resize(80, 5);
    assert_eq!(t.cursor_position(), (20, 1));
    assert_eq!(row_text(&t, 0).len(), 80);
    assert_eq!(row_text(&t, 1).len(), 20);
    assert!(t.lines()[0].wrapped);
    assert!(!t.lines()[1].wrapped);
    let joined: String = [row_text(&t, 0), row_text(&t, 1)].concat();
    assert_eq!(joined, text);
}

#[test]
fn reflow_never_splits_wide_cells_and_preserves_scrollback() {
    let mut t = Terminal::new(40, 4, 100);
    let wide = "中".repeat(60);
    t.feed(wide.as_bytes());
    let (cols_before, rows_before) = t.cursor_position();
    assert_eq!((cols_before, rows_before), (39, 2));
    assert_eq!(t.scrolled_lines, 0);

    t.resize(30, 4);
    for row in 0..t.rows {
        let line = &t.lines()[row];
        for (i, cell) in line.cells.iter().enumerate() {
            if cell.width == 2 {
                assert!(
                    line.cells.get(i + 1).is_some_and(|c| c.is_spacer()),
                    "wide head at ({row},{i}) lost its spacer"
                );
            }
            if cell.is_spacer() {
                assert!(i > 0 && line.cells[i - 1].width == 2);
            }
        }
    }
    // Collect every logical line from scrollback + screen and confirm text.
    let mut joined = String::new();
    let mut prev_wrapped = false;
    let mut parts = Vec::new();
    parts.extend(t.scrollback_lines_for_test());
    parts.extend((0..t.rows).map(|r| t.lines()[r].clone()));
    for line in parts {
        for c in &line.cells {
            if !c.is_spacer() && c.ch != ' ' {
                joined.push(c.ch);
            }
        }
        if !line.wrapped && prev_wrapped {
            joined.push('\n');
        }
        prev_wrapped = line.wrapped;
    }
    let joined: String = joined.chars().filter(|c| *c != '\n').collect();
    assert_eq!(joined, wide);

    t.resize(40, 4);
    let visible: String = (0..t.rows)
        .flat_map(|r| {
            t.lines()[r]
                .cells
                .iter()
                .filter(|c| !c.is_spacer())
                .map(|c| c.ch)
                .collect::<Vec<_>>()
        })
        .collect();
    let _ = visible;
    let mut all_chars = String::new();
    for line in t
        .scrollback_lines_for_test()
        .iter()
        .chain((0..t.rows).map(|r| &t.lines()[r]).collect::<Vec<_>>())
    {
        for c in &line.cells {
            if !c.is_spacer() && c.ch != ' ' {
                all_chars.push(c.ch);
            }
        }
    }
    assert_eq!(all_chars, wide);
}

trait ScrollbackTestExt {
    fn scrollback_lines_for_test(&self) -> Vec<darky_term::Line>;
}
impl ScrollbackTestExt for Terminal {
    fn scrollback_lines_for_test(&self) -> Vec<darky_term::Line> {
        // Use the public searchable view and keep only absolute rows below
        // the visible viewport start.
        let top = self.scrolled_lines as usize;
        self.searchable_lines()
            .into_iter()
            .filter(|(abs, _)| (*abs as usize) < top)
            .map(|(_, line)| line.clone())
            .collect()
    }
}

#[test]
fn reflow_maps_prompt_marks_and_kitty_placements() {
    let mut t = Terminal::new(20, 4, 100);
    t.feed(b"\x1b]133;A\x07");
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=1,C=1,c=1,r=1;/wAAAP8A\x1b\\");
    let row = t.cursor_position().1;
    t.feed(b"0123456789abcdefghijk");
    assert!(t.lines()[0].wrapped);
    let old_abs = t.graphics.placements[0].abs_row;
    t.resize(10, 4);
    // The original row still holds the placement, now shifted in history.
    let placement = &t.graphics.placements[0];
    assert!(placement.abs_row <= old_abs || placement.abs_row == t.scrolled_lines + row as u64);
    let mark_row = t.shell_marks()[0].abs_row;
    assert!(t.absolute_line(mark_row as usize).is_some());
}

#[test]
fn modify_other_keys_xterm_modes_and_privacy() {
    use darky_term::LineSize;
    let mut t = Terminal::new(10, 4, 10);
    t.feed(b"\x1b[>4;2m");
    assert_eq!(t.modify_other_keys, 2);
    t.feed(b"\x1b[?4m");
    assert_eq!(t.take_responses(), b"\x1b[>4;2m");

    let ctrl_enter = KeyInput {
        code: KITTY_KEY_ENTER,
        mods: KITTY_MOD_CTRL,
        ..Default::default()
    };
    assert_eq!(t.encode_key(&ctrl_enter), b"\x1b[27;5;13~");
    let shift_enter = KeyInput {
        code: KITTY_KEY_ENTER,
        mods: KITTY_MOD_SHIFT,
        ..Default::default()
    };
    assert_eq!(t.encode_key(&shift_enter), b"\x1b[27;2;13~");
    let ctrl_i = KeyInput {
        code: 'i' as u32,
        text: Some("i".to_string()),
        mods: KITTY_MOD_CTRL,
        ..Default::default()
    };
    assert_eq!(t.encode_key(&ctrl_i), b"\x1b[27;5;105~");
    t.feed(b"\x1b[>4m");
    assert_eq!(t.modify_other_keys, 0);
    let plain_enter = KeyInput {
        code: KITTY_KEY_ENTER,
        text: Some("\r".to_string()),
        ..Default::default()
    };
    assert_eq!(t.encode_key(&plain_enter), b"\r");

    // DECRQM answered for XTerm private modes.
    for (mode, expected) in [(45, 2), (67, 2), (1007, 1), (1016, 2), (1036, 1), (1039, 1)] {
        t.feed(format!("\x1b[?{mode}$p").as_bytes());
        assert_eq!(
            t.take_responses(),
            format!("\x1b[?{mode};{expected}$y").as_bytes()
        );
    }
    t.feed(b"\x1b[?45;67;1007;1016;1036;1039h");
    assert!(t.reverse_wraparound && t.backarrow_bs);
    assert!(t.alternate_scroll && t.sgr_pixel_mouse && t.meta_sends_escape && t.alt_sends_escape);
    assert_eq!(t.mouse_encoding, MouseEncoding::SgrPixel);
    t.feed(b"\x1b[?1007;1036;1039l");
    assert!(!t.alternate_scroll && !t.meta_sends_escape && !t.alt_sends_escape);

    // Reverse wraparound BS crosses a soft-wrap boundary.
    let mut r = Terminal::new(4, 2, 10);
    r.feed(b"abcdef");
    assert_eq!(r.cursor_position(), (2, 1));
    assert!(r.lines()[0].wrapped);
    r.feed(b"\x1b[?45h\x1b[2;1H\x08");
    assert_eq!(r.cursor_position(), (3, 0));
    r.feed(b"\x1b[?45l\x1b[2;1H\x08");
    assert_eq!(r.cursor_position(), (0, 1));

    // XTSAVE/XTRESTORE round-trips private mode states.
    t.feed(b"\x1b[?1006h\x1b[?7;1006s");
    t.feed(b"\x1b[?7l\x1b[?1006l\x1b[?1016h");
    assert!(!t.auto_wrap);
    assert_eq!(t.mouse_encoding, MouseEncoding::SgrPixel);
    assert!(t.sgr_pixel_mouse);
    t.feed(b"\x1b[?7;1006r");
    assert!(t.auto_wrap);
    assert_eq!(t.mouse_encoding, MouseEncoding::Sgr);
    assert!(!t.sgr_pixel_mouse);
    // Restoring an unsaved mode leaves it unchanged.
    t.feed(b"\x1b[?45r");
    assert!(t.reverse_wraparound);

    // XTPUSHSGR/XTPOPSGR stack the active pen.
    t.feed(b"\x1b[31m\x1b[#{\x1b[32m\x1b[#}X");
    assert_eq!(t.lines()[0].cells[0].fg, Color::Indexed(1));
    t.feed(b"\x1b[32m\x1b[#{\x1b[39m\x1b[#}Y");
    assert_eq!(t.lines()[0].cells[1].fg, Color::Indexed(2));

    // Charset designations G0-G3, locking/single shifts.
    let mut c = Terminal::new(16, 2, 10);
    c.feed(b"\x1b(0qx\x1b(B");
    assert_eq!(row_text(&c, 0), "─│");
    c.feed(b"\x1b)A\x0e#\x0f#");
    assert_eq!(row_text(&c, 0), "─│£#");
    c.feed(b"\x1b*0\x1bNq\x1b+A\x1bO#");
    assert_eq!(row_text(&c, 0), "─│£#─£");
    c.feed(b"\x1b+0\x1boq\x1bnq");
    assert_eq!(row_text(&c, 0), "─│£#─£──");
    c.feed(b"\x1b(B\x0f#");
    assert_eq!(row_text(&c, 0), "─│£#─£──#");

    // Double-size line attributes.
    let mut d = Terminal::new(8, 3, 10);
    d.feed(b"\x1b#3");
    assert_eq!(d.lines()[0].size_attr, LineSize::DoubleHeightTop);
    d.feed(b"\x1b#4");
    assert_eq!(d.lines()[0].size_attr, LineSize::DoubleHeightBottom);
    d.feed(b"\x1b#5");
    assert_eq!(d.lines()[0].size_attr, LineSize::DoubleWidth);
    d.feed(b"\x1b#6");
    assert_eq!(d.lines()[0].size_attr, LineSize::Normal);
    d.feed(b"\x1b#5\x1b#8");
    assert!(d.lines().iter().all(|l| l.size_attr == LineSize::Normal));
}

#[test]
fn decsca_selective_erase_and_rectangle_operations() {
    let mut t = Terminal::new(8, 4, 10);
    t.feed(b"ABCDE");
    t.feed(b"\x1b[1;2H\x1b[1\"qBC\x1b[0\"q");
    t.feed(b"\x1b[1;1H\x1b[?2J");
    assert_eq!(row_text(&t, 0), " BC");
    assert!(t.lines()[0].cells[1].attrs.protected);
    assert!(t.lines()[0].cells[2].attrs.protected);

    t.feed(b"\x1b[2;1HHELLO\x1b[2;2H\x1b[1\"qEL\x1b[0\"q\x1b[2;1H\x1b[?0K");
    assert_eq!(row_text(&t, 1), " EL");

    // DECFRA fills a rectangle with one character.
    let mut r = Terminal::new(6, 4, 10);
    r.feed(b"\x1b[65;2;2;3;4$x");
    assert_eq!(row_text(&r, 1), " AAA");
    assert_eq!(row_text(&r, 2), " AAA");

    // DECERA/DECSERA erase a rectangle, optionally selective.
    r.feed(b"\x1b[1;1HABCD\x1b[1;2;1;3$z");
    assert_eq!(row_text(&r, 0), "A  D");
    r.feed(b"\x1b[4;1H\x1b[1\"qA\x1b[0\"qBC\x1b[4;1;4;3${");
    assert_eq!(row_text(&r, 3), "A");

    // DECCRA copies a source rectangle to a destination.
    let mut c = Terminal::new(6, 4, 10);
    c.feed(b"AB\r\nCD");
    c.feed(b"\x1b[1;1;2;2;0;3;4;0$v");
    assert_eq!(&row_text(&c, 2)[3..5], "AB");
    assert_eq!(&row_text(&c, 3)[3..5], "CD");

    // DECCARA applies attributes; DECRARA toggles them.
    let mut a = Terminal::new(6, 2, 10);
    a.feed(b"AB\x1b[1;1;1;2;1;7$r");
    assert!(a.lines()[0].cells[0].attrs.bold && a.lines()[0].cells[0].attrs.reverse);
    assert!(a.lines()[0].cells[1].attrs.bold && a.lines()[0].cells[1].attrs.reverse);
    a.feed(b"\x1b[1;1;1;2;1;7$t");
    assert!(!a.lines()[0].cells[0].attrs.bold && !a.lines()[0].cells[0].attrs.reverse);

    // DECRQCRA is disabled: it must never echo screen contents back.
    let mut q = Terminal::new(6, 2, 10);
    q.feed(b"AB\x1b[1;0;1;1;1;2*y\x1b[1;1;1;1;1;1*y");
    assert!(q.take_responses().is_empty());

    // DECIC/DECDC and DECBI/DECFI horizontal edits.
    let mut e = Terminal::new(6, 2, 10);
    e.feed(b"ABCD\x1b[1;2H\x1b[1'}");
    assert_eq!(row_text(&e, 0), "A BCD");
    e.feed(b"\x1b[1;2H\x1b[1'~");
    assert_eq!(row_text(&e, 0), "ABCD");
    e.feed(b"\x1b[1;1H\x1b6");
    assert_eq!(row_text(&e, 0), " ABCD");
    e.feed(b"\x1b[1;6H\x1b9");
    assert_eq!(row_text(&e, 0), "ABCD");
}

#[test]
fn decrqss_reports_state() {
    let mut t = Terminal::new(10, 6, 10);
    t.feed(b"\x1b[1;31m\x1bP$qm\x1b\\");
    assert_eq!(t.take_responses(), b"\x1bP1$r0;1;31m\x1b\\");
    t.feed(b"\x1b[2;5r\x1bP$qr\x1b\\");
    assert_eq!(t.take_responses(), b"\x1bP1$r2;5r\x1b\\");
    t.feed(b"\x1b[?69h\x1b[2;6s\x1bP$qs\x1b\\");
    assert_eq!(t.take_responses(), b"\x1bP1$r2;6s\x1b\\");
    t.feed(b"\x1b[1\"q\x1bP$q\"q\x1b\\");
    assert_eq!(t.take_responses(), b"\x1bP1$r1\"q\x1b\\");
    t.feed(b"\x1b[5 q\x1bP$qq\x1b\\");
    assert_eq!(t.take_responses(), b"\x1bP1$r5 q\x1b\\");
    t.feed(b"\x1bP$qZ\x1b\\");
    assert_eq!(t.take_responses(), b"\x1bP0$r\x1b\\");
}

#[test]
fn title_reporting_disabled_and_control_chars_stripped() {
    let mut t = Terminal::new(8, 3, 10);
    t.feed(b"\x1b]0;badrm -rf ~\r\x1b\\");
    assert_eq!(t.title, "badrm -rf ~");
    assert_eq!(t.icon_title, "badrm -rf ~");
    t.feed(b"\x1b[20t\x1b[21t");
    assert!(t.take_responses().is_empty());
}

#[test]
fn title_stack_dynamic_colors_and_window_ops() {
    use darky_term::WindowOp;
    let mut t = Terminal::new(8, 3, 10);
    t.feed(b"\x1b]0;Base\x07");
    assert_eq!(t.title, "Base");
    assert_eq!(t.icon_title, "Base");
    t.feed(b"\x1b]1;Icon\x07\x1b]2;Title\x07");
    assert_eq!(t.icon_title, "Icon");
    assert_eq!(t.title, "Title");
    t.feed(b"\x1b[22;0t\x1b]1;NewIcon\x07\x1b]2;NewTitle\x07\x1b[23;0t");
    assert_eq!(t.icon_title, "Icon");
    assert_eq!(t.title, "Title");
    t.feed(b"\x1b[19t\x1b[11t\x1b[13t");
    assert_eq!(t.take_responses(), b"\x1b[9;3;8t\x1b[1t\x1b[3;0;0t");

    t.feed(b"\x1b[10;0t\x1b[10;1t\x1b[10;2t");
    assert_eq!(
        t.take_window_ops(),
        vec![
            WindowOp::Fullscreen(false),
            WindowOp::Fullscreen(true),
            WindowOp::Toggle
        ]
    );

    // OSC 17/19 dynamic selection colours and reset.
    t.feed(b"\x1b]17;#102030\x1b\\\x1b]19;#405060\x1b\\");
    assert_eq!(t.selection_bg, Some([0x10, 0x20, 0x30]));
    assert_eq!(t.selection_fg, Some([0x40, 0x50, 0x60]));
    t.feed(b"\x1b]17;?\x1b\\\x1b]19;?\x1b\\");
    assert_eq!(
        t.take_responses(),
        b"\x1b]17;rgb:1010/2020/3030\x1b\\\x1b]19;rgb:4040/5050/6060\x1b\\"
    );
    t.feed(b"\x1b]117\x1b\\\x1b]119\x1b\\");
    assert_eq!(t.selection_bg, None);
    assert_eq!(t.selection_fg, None);

    // Kitty color stack push/pop restores palette and dynamic colours.
    t.feed(b"\x1b]10;#112233\x07\x1b]12;#445566\x07\x1b]4;1;#010203\x07\x1b]17;#0a0b0c\x07");
    t.feed(b"\x1b]30001\x1b\\");
    t.feed(b"\x1b]10;#aabbcc\x07\x1b]12;#ddeeff\x07\x1b]4;1;#a1a2a3\x07\x1b]17;#b1b2b3\x07");
    assert_eq!(t.default_fg, [0xaa, 0xbb, 0xcc]);
    assert_eq!(t.cursor_color, [0xdd, 0xee, 0xff]);
    assert_eq!(t.palette_color(1), [0xa1, 0xa2, 0xa3]);
    assert_eq!(t.selection_bg, Some([0xb1, 0xb2, 0xb3]));
    t.feed(b"\x1b]30101\x1b\\");
    assert_eq!(t.default_fg, [0x11, 0x22, 0x33]);
    assert_eq!(t.cursor_color, [0x44, 0x55, 0x66]);
    assert_eq!(t.palette_color(1), [0x01, 0x02, 0x03]);
    assert_eq!(t.selection_bg, Some([0x0a, 0x0b, 0x0c]));
}

fn b64_std(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn unique_temp_path(tag: &str) -> std::path::PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!(
        "darky-term-test-{}-{}-{}-{}.bin",
        tag,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
        std::thread::current()
            .name()
            .unwrap_or("t")
            .replace("::", "-")
    ));
    path
}

#[test]
fn sixel_decodes_to_placement_and_reports_xtsmgraphics() {
    let mut t = Terminal::new(10, 4, 10);
    t.cell_px = (10, 20);
    t.screen_px = (100, 80);
    t.feed(b"\x1bP0;1q#0;2;100;0;0#0!2~\x1b\\");
    assert_eq!(t.graphics.placements.len(), 1);
    let placement = &t.graphics.placements[0];
    assert_eq!((placement.cell_x, placement.cell_y), (0, 0));
    assert_eq!((placement.cols, placement.rows), (0, 0));
    let image = t
        .graphics
        .images
        .get(&placement.image_id)
        .expect("sixel image");
    assert_eq!((image.width, image.height), (2, 6));
    assert_eq!(image.pixels.len(), 2 * 6 * 4);
    assert!(image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .all(|px| *px == [255, 0, 0, 255]));
    // ?8452 is off by default: the cursor lands below the image.
    assert_eq!(t.cursor_position(), (0, 1));

    // Sixel scrolling places the cursor to the right on the last image row.
    let mut scrolling = Terminal::new(10, 4, 10);
    scrolling.cell_px = (10, 20);
    scrolling.feed(b"\x1b[?8452h\x1bP0;1q#0;2;100;0;0#0!2~\x1b\\");
    assert_eq!(scrolling.cursor_position(), (1, 0));

    // XTSMGRAPHICS reports color-register count and geometry.
    t.feed(b"\x1b[?1;0S\x1b[?2;0S");
    assert_eq!(t.take_responses(), b"\x1b[?1;0;256S\x1b[?2;0;100;80S");
}

#[test]
fn kitty_external_file_and_shm_transmit_with_mock_resolver() {
    use std::path::PathBuf;
    let raw = [10u8, 20, 30, 255, 40, 50, 60, 255];

    // t=f: regular host file, kept after the read.
    let file = unique_temp_path("kitty-file");
    std::fs::write(&file, raw).unwrap();
    let mut t = Terminal::new(10, 4, 10);
    t.graphics.path_resolver = Some(Box::new(|path| Some(PathBuf::from(path))));
    t.feed(
        format!(
            "\x1b_Ga=t,t=f,f=32,s=2,v=1,i=9;{}\x1b\\",
            b64_std(file.to_string_lossy().as_bytes())
        )
        .as_bytes(),
    );
    let responses = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(responses.contains("OK"), "{responses}");
    assert_eq!(t.graphics.images.get(&9).unwrap().pixels, raw);
    assert!(file.exists());
    let _ = std::fs::remove_file(&file);

    // t=t: temporary file whose name contains tty-graphics-protocol is unlinked.
    let temp = unique_temp_path("tty-graphics-protocol-temp");
    std::fs::write(&temp, raw).unwrap();
    let mut t = Terminal::new(10, 4, 10);
    t.graphics.path_resolver = Some(Box::new(|path| Some(PathBuf::from(path))));
    t.feed(
        format!(
            "\x1b_Ga=t,t=t,f=32,s=2,v=1,i=10;{}\x1b\\",
            b64_std(temp.to_string_lossy().as_bytes())
        )
        .as_bytes(),
    );
    let responses = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(responses.contains("OK"), "{responses}");
    assert_eq!(t.graphics.images.get(&10).unwrap().pixels, raw);
    assert!(!temp.exists(), "t=t temp file must be unlinked");

    // t=s: guest /dev/shm/<name> is mapped to a host path and unlinked.
    let host = unique_temp_path("kitty-shm");
    std::fs::write(&host, raw).unwrap();
    let host_for_resolver = host.clone();
    let mut t = Terminal::new(10, 4, 10);
    t.graphics.path_resolver = Some(Box::new(move |guest: &str| {
        guest
            .strip_prefix("/dev/shm/")
            .filter(|name| *name == "darky-tty-shm-id")
            .map(|_| host_for_resolver.clone())
    }));
    t.feed(
        format!(
            "\x1b_Ga=t,t=s,f=32,s=2,v=1,i=11;{}\x1b\\",
            b64_std(b"darky-tty-shm-id")
        )
        .as_bytes(),
    );
    let responses = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(responses.contains("OK"), "{responses}");
    assert_eq!(t.graphics.images.get(&11).unwrap().pixels, raw);
    assert!(
        !host.exists(),
        "t=s shm file must be unlinked after reading"
    );

    // Traversal in an shm name is rejected before touching the resolver.
    t.feed(
        format!(
            "\x1b_Ga=t,t=s,f=32,s=2,v=1,i=12;{}\x1b\\",
            b64_std(b"../evil")
        )
        .as_bytes(),
    );
    assert!(!t.graphics.images.contains_key(&12));
    let responses = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(responses.contains("EINVAL"), "{responses}");

    // Files outside the allowlisted roots are rejected.
    t.feed(
        format!(
            "\x1b_Ga=t,t=f,f=32,s=2,v=1,i=13;{}\x1b\\",
            b64_std(b"/etc/passwd")
        )
        .as_bytes(),
    );
    assert!(!t.graphics.images.contains_key(&13));
    let responses = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(responses.contains("EPERM"), "{responses}");

    // S= limits how many bytes an external read may consume.
    let file = unique_temp_path("kitty-size-limit");
    std::fs::write(&file, raw).unwrap();
    t.feed(
        format!(
            "\x1b_Ga=t,t=f,f=32,s=2,v=1,i=14,S=3;{}\x1b\\",
            b64_std(file.to_string_lossy().as_bytes())
        )
        .as_bytes(),
    );
    assert!(!t.graphics.images.contains_key(&14));
    let responses = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(responses.contains("EFBIG"), "{responses}");
    let _ = std::fs::remove_file(&file);
}

#[test]
fn kitty_zlib_payload_decodes_and_rejects_bad_stream() {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;
    let raw = [1u8, 2, 3, 255, 4, 5, 6, 255];
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw).unwrap();
    let compressed = encoder.finish().unwrap();

    let mut t = Terminal::new(10, 4, 10);
    t.feed(
        format!(
            "\x1b_Ga=t,f=32,s=2,v=1,i=21,o=z;{}\x1b\\",
            b64_std(&compressed)
        )
        .as_bytes(),
    );
    assert_eq!(t.graphics.images.get(&21).unwrap().pixels, raw);
    let responses = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(responses.contains("OK"), "{responses}");

    t.feed(
        format!(
            "\x1b_Ga=t,f=32,s=2,v=1,i=22,o=z;{}\x1b\\",
            b64_std(b"not-a-zlib-stream")
        )
        .as_bytes(),
    );
    assert!(!t.graphics.images.contains_key(&22));
    let responses = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(responses.contains("EDECODE"), "{responses}");
}

#[test]
fn kitty_animation_frames_advance_with_gap() {
    use std::time::Duration;
    let red = [255u8, 0, 0, 255, 255, 0, 0, 255];
    let green = [0u8, 255, 0, 255, 0, 255, 0, 255];
    let mut t = Terminal::new(10, 4, 10);
    t.feed(format!("\x1b_Ga=t,f=32,s=2,v=1,i=30;{}\x1b\\", b64_std(&red)).as_bytes());
    t.feed(
        format!(
            "\x1b_Ga=f,i=30,f=32,s=2,v=1,x=0,y=0,w=2,h=1,z=10;{}\x1b\\",
            b64_std(&green)
        )
        .as_bytes(),
    );
    assert_eq!(t.graphics.images.get(&30).unwrap().frames.len(), 1);
    assert_eq!(t.graphics.images.get(&30).unwrap().pixels, red);

    t.feed(b"\x1b_Ga=a,i=30,s=3\x1b\\");
    let deadline = t.graphics.next_animation_deadline().expect("deadline");
    assert!(t
        .graphics
        .advance_animations(deadline + Duration::from_millis(1)));
    assert_eq!(t.graphics.images.get(&30).unwrap().pixels, green);
    assert_eq!(t.graphics.images.get(&30).unwrap().displayed_frame, 1);

    let deadline = t.graphics.next_animation_deadline().expect("deadline");
    assert!(t
        .graphics
        .advance_animations(deadline + Duration::from_millis(1)));
    assert_eq!(t.graphics.images.get(&30).unwrap().pixels, red);
    assert_eq!(t.graphics.images.get(&30).unwrap().displayed_frame, 0);
}

#[test]
fn kitty_gapless_animation_does_not_busy_loop() {
    use std::time::Duration;
    let red = [255u8, 0, 0, 255, 255, 0, 0, 255];
    let green = [0u8, 255, 0, 255, 0, 255, 0, 255];
    let mut t = Terminal::new(10, 4, 10);
    t.feed(format!("\x1b_Ga=t,f=32,s=2,v=1,i=31;{}\x1b\\", b64_std(&red)).as_bytes());
    t.feed(
        format!(
            "\x1b_Ga=f,i=31,f=32,s=2,v=1,x=0,y=0,w=2,h=1,z=-1;{}\x1b\\",
            b64_std(&green)
        )
        .as_bytes(),
    );
    t.feed(b"\x1b_Ga=a,i=31,s=3\x1b\\");
    let now = std::time::Instant::now();
    let _ = t.graphics.advance_animations(now + Duration::from_secs(5));
    let deadline = t.graphics.next_animation_deadline().expect("deadline");
    assert!(deadline > now + Duration::from_secs(4));
}

#[test]
fn kitty_unicode_placeholders_and_relative_placements() {
    use darky_term::decode_placeholder_cell;
    let pixels = vec![0u8; 16]; // 2x2 RGBA
    let mut t = Terminal::new(8, 4, 10);
    t.feed(format!("\x1b_Ga=t,f=32,s=2,v=2,i=77;{}\x1b\\", b64_std(&pixels)).as_bytes());
    t.feed(b"\x1b_Ga=p,i=77,p=5,U=1,c=2,r=2,C=1\x1b\\");
    let virtual_placement = t.graphics.placements.last().expect("placement");
    assert!(virtual_placement.virtual_placeholder);
    assert_eq!(virtual_placement.placement_id, 5);
    let _ = t.take_responses();

    t.feed(b"\x1b[38;5;77;58;5;5m");
    t.feed("\u{10EEEE}\u{0305}\u{0305}".as_bytes());
    t.feed(b"\x1b[0m");
    let cell = t.lines()[0].cells[0].clone();
    assert_eq!(cell.ch, '\u{10EEEE}');
    let info = decode_placeholder_cell(&cell).expect("placeholder");
    assert_eq!(info.image_id, 77);
    assert_eq!(info.placement_id, 5);
    assert_eq!((info.row, info.col), (0, 0));

    // Relative child anchored to the virtual placement.
    t.feed(b"\x1b_Ga=p,i=77,p=6,C=1,P=77,Q=5,H=2,V=1\x1b\\");
    let child = t.graphics.placements.last().expect("child");
    assert_eq!(
        (
            child.parent_image_id,
            child.parent_placement_id,
            child.rel_col_offset,
            child.rel_row_offset
        ),
        (77, 5, 2, 1)
    );

    // A relative placement may not form a cycle.
    t.feed(b"\x1b_Ga=p,i=77,p=7,C=1\x1b\\");
    t.feed(b"\x1b_Ga=p,i=77,p=8,C=1,P=77,Q=7,H=1,V=0\x1b\\");
    let before = t.graphics.placements.len();
    t.feed(b"\x1b_Ga=p,i=77,p=8,C=1,P=77,Q=8,H=1,V=0\x1b\\");
    let responses = String::from_utf8_lossy(&t.take_responses()).into_owned();
    assert!(responses.contains("ECYCLE"), "{responses}");
    assert_eq!(t.graphics.placements.len(), before);
}

#[test]
fn kitty_delete_is_scoped_to_active_screen() {
    let mut t = Terminal::new(10, 4, 10);
    let red = b64_std(&[255, 0, 0, 255]);
    t.feed(format!("\x1b_Ga=T,f=32,s=1,v=1,i=1,C=1;{red}\x1b\\").as_bytes());
    assert_eq!(t.graphics.placements.len(), 1);
    assert!(!t.graphics.placements[0].alt_screen);
    let _ = t.take_responses();

    t.feed(b"\x1b[?1049h");
    let place_alt = |t: &mut Terminal| {
        t.feed(b"\x1b[1;1H");
        t.feed(b"\x1b_Ga=p,i=1,p=2,c=1,r=1,C=1;\x1b\\");
    };
    let deletes: &[&[u8]] = &[
        b"\x1b_Ga=d,d=p,i=1\x1b\\",
        b"\x1b_Ga=d,d=q,x=1,y=1\x1b\\",
        b"\x1b_Ga=d,d=x,x=1\x1b\\",
        b"\x1b_Ga=d,d=y,y=1\x1b\\",
        b"\x1b_Ga=d,d=z,z=0\x1b\\",
        b"\x1b_Ga=d,d=c\x1b\\",
    ];
    for delete in deletes {
        place_alt(&mut t);
        assert_eq!(t.graphics.placements.len(), 2);
        t.feed(delete);
        assert_eq!(
            t.graphics.placements.len(),
            1,
            "delete {delete:?} removed cross-screen placement"
        );
        assert!(!t.graphics.placements[0].alt_screen);
        assert!(t.graphics.images.contains_key(&1));
    }
    place_alt(&mut t);
    t.feed(b"\x1b_Ga=d,d=P,i=1\x1b\\");
    assert_eq!(t.graphics.placements.len(), 1);
    assert!(!t.graphics.placements[0].alt_screen);
    assert!(t.graphics.images.contains_key(&1));
    t.feed(b"\x1b[?1049l");
    assert_eq!(t.graphics.placements.len(), 1);
}

#[test]
fn kitty_delete_frames_resets_animation_state() {
    use darky_term::AnimState;
    use std::time::Duration;
    let red = [255u8, 0, 0, 255, 255, 0, 0, 255];
    let green = [0u8, 255, 0, 255, 0, 255, 0, 255];
    let mut t = Terminal::new(10, 4, 10);
    t.feed(format!("\x1b_Ga=t,f=32,s=2,v=1,i=30;{}\x1b\\", b64_std(&red)).as_bytes());
    t.feed(
        format!(
            "\x1b_Ga=f,i=30,f=32,s=2,v=1,x=0,y=0,w=2,h=1,z=10;{}\x1b\\",
            b64_std(&green)
        )
        .as_bytes(),
    );
    t.feed(b"\x1b_Ga=a,i=30,s=3\x1b\\");
    let deadline = t.graphics.next_animation_deadline().expect("animation");
    assert!(t
        .graphics
        .advance_animations(deadline + Duration::from_millis(1)));
    let image = t.graphics.images.get(&30).unwrap();
    assert_eq!(image.displayed_frame, 1);
    assert!(image.root_pixels.is_some());

    t.feed(b"\x1b_Ga=d,d=f,i=30\x1b\\");
    let image = t.graphics.images.get(&30).unwrap();
    assert!(image.frames.is_empty());
    assert_eq!(image.displayed_frame, 0);
    assert!(image.loading_next_tick.is_none());
    assert!(image.root_pixels.is_none());
    assert_eq!(image.pixels, red);
    assert!(matches!(image.anim_state, AnimState::Stopped));
    assert!(t.graphics.next_animation_deadline().is_none());

    // `d=F` without an id clears all animation state as well.
    t.feed(
        format!(
            "\x1b_Ga=f,i=30,f=32,s=2,v=1,x=0,y=0,w=2,h=1,z=10;{}\x1b\\",
            b64_std(&green)
        )
        .as_bytes(),
    );
    t.feed(b"\x1b_Ga=a,i=30,s=3\x1b\\");
    assert_eq!(t.graphics.images.get(&30).unwrap().frames.len(), 1);
    t.feed(b"\x1b_Ga=d,d=F\x1b\\");
    let image = t.graphics.images.get(&30).unwrap();
    assert!(image.frames.is_empty());
    assert_eq!(image.displayed_frame, 0);
    assert!(image.root_pixels.is_none());
    assert_eq!(image.pixels, red);
}

#[test]
fn mouse_encoding_disable_only_clears_matching_mode() {
    let mut t = Terminal::new(10, 4, 10);
    t.feed(b"\x1b[?1006h");
    assert_eq!(t.mouse_encoding, MouseEncoding::Sgr);
    t.feed(b"\x1b[?1005l");
    assert_eq!(t.mouse_encoding, MouseEncoding::Sgr);
    t.feed(b"\x1b[?1016h");
    assert_eq!(t.mouse_encoding, MouseEncoding::SgrPixel);
    assert!(t.sgr_pixel_mouse);
    t.feed(b"\x1b[?1006l");
    assert_eq!(t.mouse_encoding, MouseEncoding::SgrPixel);
    assert!(t.sgr_pixel_mouse);
    t.feed(b"\x1b[?1016l");
    assert_eq!(t.mouse_encoding, MouseEncoding::X10);
    assert!(!t.sgr_pixel_mouse);
    t.feed(b"\x1b[?1015h");
    t.feed(b"\x1b[?1015l");
    assert_eq!(t.mouse_encoding, MouseEncoding::X10);
}

#[test]
fn decrqss_reports_indexed_underline_color_extended_form() {
    let mut t = Terminal::new(10, 4, 10);
    t.feed(b"\x1b[0m\x1b[58;5;5m\x1bP$qm\x1b\\");
    assert_eq!(t.take_responses(), b"\x1bP1$r0;58;5;5m\x1b\\");
    t.feed(b"\x1b[58;5;12m\x1bP$qm\x1b\\");
    assert_eq!(t.take_responses(), b"\x1bP1$r0;58;5;12m\x1b\\");
    t.feed(b"\x1b[58;2;1;2;3m\x1bP$qm\x1b\\");
    assert_eq!(t.take_responses(), b"\x1bP1$r0;58;2;1;2;3m\x1b\\");
}

#[test]
fn kitty_functional_keys_and_modifier_events_follow_canonical_forms() {
    use darky_term::terminal::{
        KITTY_KB_ALL_KEYS, KITTY_KB_DISAMBIGUATE, KITTY_KB_REPORT_EVENTS, KITTY_KEY_DELETE,
        KITTY_KEY_F1, KITTY_KEY_LEFT_SHIFT,
    };
    let mut t = Terminal::new(10, 2, 10);
    // Disambiguate-only: arrows/function keys with modifiers use canonical forms.
    t.feed(b"\x1b[>1u");
    assert_eq!(t.encode_key(&key(KITTY_KEY_UP, 0, None)), b"\x1b[A");
    assert_eq!(
        t.encode_key(&key(KITTY_KEY_UP, KITTY_MOD_SHIFT, None)),
        b"\x1b[1;2A"
    );
    assert_eq!(
        t.encode_key(&key(KITTY_KEY_DELETE, KITTY_MOD_CTRL, None)),
        b"\x1b[3;5~"
    );
    assert_eq!(
        t.encode_key(&key(KITTY_KEY_F1, KITTY_MOD_ALT, None)),
        b"\x1b[1;3P"
    );
    // F3 avoids CPR ambiguity; tilde-style keys keep their xterm numbers.
    assert_eq!(t.encode_key(&key(KITTY_KEY_F1 + 2, 0, None)), b"\x1b[13~");
    assert_eq!(
        t.encode_key(&key(KITTY_KEY_F1 + 2, KITTY_MOD_SHIFT, None)),
        b"\x1b[13;2~"
    );
    assert_eq!(t.encode_key(&key(KITTY_KEY_F1 + 4, 0, None)), b"\x1b[15~");
    assert_eq!(
        t.encode_key(&key(KITTY_KEY_F1 + 4, KITTY_MOD_CTRL, None)),
        b"\x1b[15;5~"
    );

    // Report events adds the event type; release of Shift+Up is CSI 1;2:3A.
    t.feed(b"\x1b[>3u");
    assert_eq!(
        t.encode_key(&KeyInput {
            code: KITTY_KEY_UP,
            mods: KITTY_MOD_SHIFT,
            event_type: KeyEventType::Release,
            ..Default::default()
        }),
        b"\x1b[1;2:3A"
    );
    assert_eq!(
        t.encode_key(&KeyInput {
            code: KITTY_KEY_DELETE,
            mods: KITTY_MOD_CTRL,
            event_type: KeyEventType::Repeat,
            ..Default::default()
        }),
        b"\x1b[3;5:2~"
    );

    // Report-all-keys includes standalone modifier press/release events.
    t.feed(
        format!(
            "\x1b[>{}u",
            KITTY_KB_DISAMBIGUATE | KITTY_KB_REPORT_EVENTS | KITTY_KB_ALL_KEYS
        )
        .as_bytes(),
    );
    assert_eq!(
        t.encode_key(&KeyInput {
            code: KITTY_KEY_LEFT_SHIFT,
            ..Default::default()
        }),
        b"\x1b[57441;1:1u"
    );
    assert_eq!(
        t.encode_key(&KeyInput {
            code: KITTY_KEY_LEFT_SHIFT,
            event_type: KeyEventType::Release,
            ..Default::default()
        }),
        b"\x1b[57441;1:3u"
    );
}

#[test]
fn keyboard_modes_and_legacy_functional_keys_avoid_raw_pua_output() {
    use darky_term::terminal::{
        KITTY_KEY_BACKSPACE, KITTY_KEY_CAPS_LOCK, KITTY_KEY_F1, KITTY_KEY_MEDIA_PLAY,
        KITTY_KEY_MENU, KITTY_KEY_PAUSE, KITTY_KEY_PRINT_SCREEN, KITTY_MOD_META,
    };
    let mut t = Terminal::new(10, 2, 10);

    // Functional keys with no legacy sequence are suppressed instead of
    // leaking raw private-use characters into the shell.
    for code in [
        KITTY_KEY_F1 + 12,
        KITTY_KEY_F1 + 34,
        KITTY_KEY_CAPS_LOCK,
        KITTY_KEY_PRINT_SCREEN,
        KITTY_KEY_PAUSE,
        KITTY_KEY_MENU,
        KITTY_KEY_MEDIA_PLAY,
        57441,
    ] {
        assert!(
            t.encode_key(&key(code, 0, None)).is_empty(),
            "code {code} should be suppressed"
        );
    }
    assert_eq!(t.encode_key(&key(57399, 0, None)), b"0");
    assert_eq!(t.encode_key(&key(57416, 0, None)), b",");
    assert_eq!(
        t.encode_key(&key(KITTY_KEY_F1 + 2, KITTY_MOD_SHIFT, None)),
        b"\x1b[13;2~"
    );

    // Backarrow sets whether Backspace emits BS instead of DEL.
    assert_eq!(t.encode_key(&key(KITTY_KEY_BACKSPACE, 0, None)), vec![0x7f]);
    t.feed(b"\x1b[?67h");
    assert_eq!(t.encode_key(&key(KITTY_KEY_BACKSPACE, 0, None)), vec![0x08]);
    t.feed(b"\x1b[?67l");

    // Application keypad mode uses SS3 keypad sequences.
    t.feed(b"\x1b=");
    assert_eq!(
        t.encode_key(&KeyInput {
            code: 57399,
            mods: 0,
            keypad: true,
            ..Default::default()
        }),
        b"\x1bOp"
    );
    assert_eq!(
        t.encode_key(&KeyInput {
            code: '+' as u32,
            text: Some("+".into()),
            mods: 0,
            keypad: true,
            ..Default::default()
        }),
        b"\x1bOk"
    );
    assert_eq!(
        t.encode_key(&KeyInput {
            code: 57414,
            mods: 0,
            keypad: true,
            ..Default::default()
        }),
        b"\x1bOM"
    );
    t.feed(b"\x1b>");
    assert_eq!(
        t.encode_key(&KeyInput {
            code: 57399,
            mods: 0,
            keypad: true,
            ..Default::default()
        }),
        b"0"
    );

    // metaSendsEscape and altSendsEscape control ESC prefixes.
    let alt_a = key('a' as u32, KITTY_MOD_ALT, Some("a"));
    let meta_a = key('a' as u32, KITTY_MOD_META, Some("a"));
    assert_eq!(t.encode_key(&alt_a), b"\x1ba");
    assert_eq!(t.encode_key(&meta_a), b"\x1ba");
    t.feed(b"\x1b[?1036;1039l");
    assert_eq!(t.encode_key(&alt_a), b"a");
    assert_eq!(t.encode_key(&meta_a), b"a");
    // DECRQM reports keypad mode 66 and the modes round-trip.
    t.feed(b"\x1b[?66h");
    t.feed(b"\x1b[?66$p");
    assert_eq!(t.take_responses(), b"\x1b[?66;1$y");
    t.feed(b"\x1b[?66l");
    t.feed(b"\x1b[?66$p");
    assert_eq!(t.take_responses(), b"\x1b[?66;2$y");
}

#[test]
fn osc52_targets_and_read_queries_are_typed() {
    let mut t = Terminal::new(20, 3, 10);
    t.feed(b"\x1b]52;p;aGVsbG8=\x07");
    t.feed(b"\x1b]52;03;d29ybGQ=\x1b\\");
    t.feed(b"\x1b]52;c;?\x07");
    t.feed(b"\x1b]52;bogus;?\x1b\\");
    assert_eq!(
        t.take_clipboard_requests(),
        vec![
            ClipboardRequest::Write {
                targets: "p".to_string(),
                data: b"hello".to_vec(),
            },
            ClipboardRequest::Write {
                targets: "03".to_string(),
                data: b"world".to_vec(),
            },
            ClipboardRequest::Read {
                targets: "c".to_string(),
            },
            ClipboardRequest::Read {
                targets: "s".to_string(),
            },
        ]
    );
    // Oversized payloads and invalid base64 are dropped.
    t.feed(b"\x1b]52;c;not base64!!\x07");
    assert!(t.take_clipboard_requests().is_empty());
    // Queue depth is bounded.
    for _ in 0..8 {
        t.feed(b"\x1b]52;c;?\x07");
    }
    assert_eq!(t.take_clipboard_requests().len(), 4);
}

#[test]
fn kitty_osc5522_mime_clipboard_write_read_and_chunks() {
    let mut t = Terminal::new(20, 3, 10);
    t.feed(b"\x1b]5522;type=write;mime=text/plain;aGVsbG8=\x1b\\");
    assert_eq!(
        t.take_mime_clipboard_requests(),
        vec![MimeClipboardRequest::Write {
            mime: "text/plain".to_string(),
            data: b"hello".to_vec(),
        }]
    );
    t.feed(b"\x1b]5522;type=read;mime=image/png;id=42\x1b\\");
    assert_eq!(
        t.take_mime_clipboard_requests(),
        vec![MimeClipboardRequest::Read {
            mime: "image/png".to_string(),
            id: Some("42".to_string()),
        }]
    );

    // `wdata` chunks accumulate until the declared length is reached.
    t.feed(b"\x1b]5522;type=write;mime=image/png;len=6\x1b\\");
    t.feed(b"\x1b]5522;type=wdata;Zm9v\x1b\\");
    assert!(t.take_mime_clipboard_requests().is_empty());
    t.feed(b"\x1b]5522;type=wdata;YmFy\x1b\\");
    assert_eq!(
        t.take_mime_clipboard_requests(),
        vec![MimeClipboardRequest::Write {
            mime: "image/png".to_string(),
            data: b"foobar".to_vec(),
        }]
    );

    // `data=` metadata form and final-chunk flag also work.
    t.feed(b"\x1b]5522;type=write;mime=image/png;data=cG5n\x1b\\");
    assert_eq!(
        t.take_mime_clipboard_requests(),
        vec![MimeClipboardRequest::Write {
            mime: "image/png".to_string(),
            data: b"png".to_vec(),
        }]
    );
    t.feed(b"\x1b]5522;type=wdata;f=1;aGk=\x1b\\");
    assert_eq!(
        t.take_mime_clipboard_requests(),
        vec![MimeClipboardRequest::Write {
            mime: "text/plain".to_string(),
            data: b"hi".to_vec(),
        }]
    );
}

#[test]
fn alt_screen_resize_reflows_primary_without_truncation() {
    let mut t = Terminal::new(10, 6, 100);
    t.feed(b"0123456789abc");
    assert!(t.lines()[0].wrapped);
    t.feed(b"\x1b[?1049hALT");
    assert!(t.alt_active());
    assert_eq!(row_text(&t, 0), "ALT");
    t.resize(6, 6);
    assert!(t.alt_active());
    assert_eq!(row_text(&t, 0), "ALT");
    t.feed(b"\x1b[?1049l");
    assert!(!t.alt_active());
    let lines: Vec<String> = (0..3).map(|row| row_text(&t, row)).collect();
    assert_eq!(lines, vec!["012345", "6789ab", "c"]);
}

#[test]
fn alt_placements_follow_scrolled_base_on_resize_and_ed3() {
    let mut t = Terminal::new(10, 4, 100);
    t.feed(b"1\r\n2\r\n3\r\n4\r\n5");
    assert_eq!(t.scrolled_lines, 1);
    t.feed(b"\x1b[?47h\x1b[2;1H");
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=1,C=1,c=1,r=1;/wAAAP8A\x1b\\");
    assert_eq!(t.graphics.placements[0].abs_row, t.scrolled_lines + 1);
    t.feed(b"\x1b[?47l");
    let before = t.scrolled_lines;
    t.resize(10, 3);
    assert_eq!(t.scrolled_lines, before + 1);
    assert_eq!(t.graphics.placements[0].abs_row, t.scrolled_lines + 1);
    t.feed(b"\x1b[3J");
    assert_eq!(t.scrolled_lines, 0);
    assert_eq!(t.graphics.placements[0].abs_row, 1);
}

#[test]
fn alt_scroll_shifts_placements_and_origin_mode_graphics_cursor() {
    let mut t = Terminal::new(10, 4, 10);
    t.feed(b"\x1b[?1049h\x1b[3;1H");
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=1,C=1,c=1,r=1;/wAAAP8A\x1b\\");
    assert_eq!(t.graphics.placements[0].abs_row, 2);
    t.feed(b"\x1b[4;1H\n");
    assert_eq!(t.graphics.placements[0].abs_row, 1);
    t.feed(b"\x1b[T");
    assert_eq!(t.graphics.placements[0].abs_row, 2);

    // Graphics cursor advancement uses physical rows under DECOM.
    let mut o = Terminal::new(10, 5, 10);
    o.feed(b"\x1b[2;4r\x1b[?6h");
    assert_eq!(o.cursor_position(), (0, 1));
    o.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=2,C=0,c=1,r=1;/wAAAP8A\x1b\\");
    assert_eq!(o.cursor_position(), (1, 1));

    let mut s = Terminal::new(10, 5, 10);
    s.cell_px = (10, 20);
    s.feed(b"\x1b[2;4r\x1b[?6h");
    assert_eq!(s.cursor_position(), (0, 1));
    s.feed(b"\x1bP0;1q#0;2;100;0;0#0!2~\x1b\\");
    assert_eq!(s.cursor_position(), (0, 2));
}

#[test]
fn full_line_erase_resets_wrapped_and_line_size() {
    use darky_term::LineSize;

    let mut t = Terminal::new(5, 3, 10);
    t.feed(b"abcdefg");
    assert!(t.lines()[0].wrapped);
    t.feed(b"\x1b[1;1H\x1b#5");
    assert_eq!(t.lines()[0].size_attr, LineSize::DoubleWidth);
    t.feed(b"\x1b[2K");
    assert!(!t.lines()[0].wrapped);
    assert_eq!(t.lines()[0].size_attr, LineSize::Normal);
    assert_eq!(row_text(&t, 0), "");

    t.feed(b"\x1b[1;1Habcdefg\x1b[1;1H\x1b#5");
    assert!(t.lines()[0].wrapped);
    assert_eq!(t.lines()[0].size_attr, LineSize::DoubleWidth);
    t.feed(b"\x1b[2J");
    assert!(!t.lines()[0].wrapped);
    assert!(t.lines().iter().all(|l| l.size_attr == LineSize::Normal));
}

#[test]
fn kitty_osc5522_accepts_colon_metadata_and_standard_chunks() {
    let mut t = Terminal::new(20, 3, 10);
    t.feed(b"\x1b]5522;type=write:mime=text/plain;aGVsbG8=\x1b\\");
    assert_eq!(
        t.take_mime_clipboard_requests(),
        vec![MimeClipboardRequest::Write {
            mime: "text/plain".to_string(),
            data: b"hello".to_vec(),
        }]
    );

    // Standard metadata is colon-separated and MIME types are base64 encoded.
    t.feed(b"\x1b]5522;type=write:mime=dGV4dC9wbGFpbg==;d29ybGQ=\x1b\\");
    assert_eq!(
        t.take_mime_clipboard_requests(),
        vec![MimeClipboardRequest::Write {
            mime: "text/plain".to_string(),
            data: b"world".to_vec(),
        }]
    );
    t.feed(b"\x1b]5522;type=read:id=42;aW1hZ2UvcG5nIHRleHQvcGxhaW4=\x1b\\");
    assert_eq!(
        t.take_mime_clipboard_requests(),
        vec![
            MimeClipboardRequest::Read {
                mime: "image/png".to_string(),
                id: Some("42".to_string()),
            },
            MimeClipboardRequest::Read {
                mime: "text/plain".to_string(),
                id: Some("42".to_string()),
            },
        ]
    );
    // Colon-separated metadata without a payload separator is valid too.
    t.feed(b"\x1b]5522;type=read:mime=image/png:id=42\x1b\\");
    assert_eq!(
        t.take_mime_clipboard_requests(),
        vec![MimeClipboardRequest::Read {
            mime: "image/png".to_string(),
            id: Some("42".to_string()),
        }]
    );

    // Standard write flow: start packet, chunks, then an empty final packet.
    t.feed(b"\x1b]5522;type=write\x1b\\");
    t.feed(b"\x1b]5522;type=wdata:mime=aW1hZ2UvcG5n;Zm9v\x1b\\");
    t.feed(b"\x1b]5522;type=wdata;YmFy\x1b\\");
    assert!(t.take_mime_clipboard_requests().is_empty());
    t.feed(b"\x1b]5522;type=wdata\x1b\\");
    assert_eq!(
        t.take_mime_clipboard_requests(),
        vec![MimeClipboardRequest::Write {
            mime: "image/png".to_string(),
            data: b"foobar".to_vec(),
        }]
    );
}

#[test]
fn kitty_osc5522_standard_write_mime_list_waits_for_wdata() {
    let mut t = Terminal::new(20, 3, 10);
    // Standard Kitty initiation: the type=write payload is a base64 MIME list,
    // not clipboard data.
    t.feed(b"\x1b]5522;type=write;dGV4dC9wbGFpbg==\x1b\\");
    assert!(t.take_mime_clipboard_requests().is_empty());

    t.feed(b"\x1b]5522;type=wdata;aGVsbG8g\x1b\\");
    assert!(t.take_mime_clipboard_requests().is_empty());
    t.feed(b"\x1b]5522;type=wdata;d29ybGQ=\x1b\\");
    assert!(t.take_mime_clipboard_requests().is_empty());

    // An empty final wdata packet commits the accumulated payload.
    t.feed(b"\x1b]5522;type=wdata\x1b\\");
    assert_eq!(
        t.take_mime_clipboard_requests(),
        vec![MimeClipboardRequest::Write {
            mime: "text/plain".to_string(),
            data: b"hello world".to_vec(),
        }]
    );
}

#[test]
fn osc_payloads_larger_than_one_mib_are_retained() {
    use base64::Engine as _;
    let mut t = Terminal::new(10, 2, 10);

    let raw52 = vec![b'A'; 1_000_000];
    let encoded52 = base64::engine::general_purpose::STANDARD.encode(&raw52);
    assert!(encoded52.len() > 1024 * 1024);
    let mut osc52 = b"\x1b]52;c;".to_vec();
    osc52.extend_from_slice(encoded52.as_bytes());
    osc52.push(0x07);
    t.feed(&osc52);
    match t.take_clipboard_requests().as_slice() {
        [ClipboardRequest::Write { targets, data }] => {
            assert_eq!(targets, "c");
            assert_eq!(data.len(), raw52.len());
            assert!(data.iter().all(|&b| b == b'A'));
        }
        other => panic!("unexpected OSC 52 requests: {other:?}"),
    }

    let raw5522 = vec![b'B'; 1_200_000];
    let encoded5522 = base64::engine::general_purpose::STANDARD.encode(&raw5522);
    assert!(encoded5522.len() > 1024 * 1024);
    let mut osc5522 = b"\x1b]5522;type=write:mime=text/plain;".to_vec();
    osc5522.extend_from_slice(encoded5522.as_bytes());
    osc5522.extend_from_slice(b"\x1b\\");
    t.feed(&osc5522);
    match t.take_mime_clipboard_requests().as_slice() {
        [MimeClipboardRequest::Write { mime, data }] => {
            assert_eq!(mime, "text/plain");
            assert_eq!(data.len(), raw5522.len());
            assert!(data.iter().all(|&b| b == b'B'));
        }
        other => panic!("unexpected OSC 5522 requests: {other:?}"),
    }
}

#[test]
fn osc_color_chains_and_resets_respect_reverse_video() {
    let mut t = Terminal::new(10, 2, 10);
    t.feed(b"\x1b]10;#112233;#445566;#778899\x1b\\");
    assert_eq!(t.default_fg, [0x11, 0x22, 0x33]);
    assert_eq!(t.default_bg, [0x44, 0x55, 0x66]);
    assert_eq!(t.theme_cursor(), [0x77, 0x88, 0x99]);
    t.feed(b"\x1b]10;?;?;?\x1b\\");
    assert_eq!(
        t.take_responses(),
        b"\x1b]10;rgb:1111/2222/3333\x1b\\\x1b]11;rgb:4444/5555/6666\x1b\\\x1b]12;rgb:7777/8888/9999\x1b\\"
    );

    t.set_theme_colors([1, 2, 3], [4, 5, 6], [7, 8, 9], [[0u8; 3]; 16], false);
    t.feed(b"\x1b]10;#aaaaaa\x1b\\\x1b]11;#bbbbbb\x1b\\");
    t.feed(b"\x1b[?5h");
    assert_eq!(t.default_fg, [0xbb, 0xbb, 0xbb]);
    assert_eq!(t.default_bg, [0xaa, 0xaa, 0xaa]);
    // Resetting the foreground while reverse video is active restores the
    // effective (swapped) baseline, not the unswapped theme foreground.
    t.feed(b"\x1b]110\x1b\\");
    assert_eq!(t.default_fg, [4, 5, 6]);
    assert_eq!(t.default_bg, [0xaa, 0xaa, 0xaa]);
    t.feed(b"\x1b]111\x1b\\");
    assert_eq!(t.default_bg, [1, 2, 3]);
    t.feed(b"\x1b[?5l");
    assert_eq!(t.default_fg, [1, 2, 3]);
    assert_eq!(t.default_bg, [4, 5, 6]);
}

#[test]
fn kitty_osc66_allocates_scaled_cell_block() {
    let mut t = Terminal::new(24, 5, 10);
    t.feed(b"\x1b]66;s=2:w=0:n=1:d=1;Heading\x1b\\");
    let origin = &t.lines()[0].cells[0];
    let meta = origin.scale_meta.as_deref().expect("scale metadata");
    assert!(meta.is_origin);
    assert_eq!(meta.scale, 2);
    assert_eq!(meta.width, 0);
    assert_eq!(meta.num, 1);
    assert_eq!(meta.den, 1);
    assert_eq!(meta.span_cols, 14);
    assert_eq!(meta.span_rows, 2);
    assert_eq!(meta.text, "Heading");
    assert_eq!(origin.text(), "Heading");
    for col in 1..14 {
        let covered = &t.lines()[0].cells[col];
        assert_eq!(covered.width, 0);
        assert!(!covered.scale_meta.as_deref().unwrap().is_origin);
    }
    for col in 0..14 {
        assert_eq!(t.lines()[1].cells[col].width, 0);
    }
    assert_eq!(t.cursor_position(), (14, 0));
    // Fractional scale and explicit alignment/width are preserved.
    t.feed(b"\x1b]66;s=1:w=6:n=3:d=2:v=1:h=2;Big\x1b\\");
    let cell = &t.lines()[0].cells[14];
    let meta = cell.scale_meta.as_deref().expect("fractional metadata");
    assert_eq!(meta.span_cols, 6);
    assert_eq!(meta.span_rows, 1);
    assert_eq!((meta.num, meta.den), (3, 2));
    assert_eq!((meta.valign, meta.halign), (1, 2));
}

#[test]
fn kitty_osc66_unscaled_graphemes_are_stored_as_ordinary_cells() {
    let mut t = Terminal::new(24, 3, 10);
    for grapheme in ["س", "ل", "ا", "م", " ", "د", "ن", "ی", "ا"] {
        t.feed(format!("\x1b]66;w=1;{grapheme}\x1b\\").as_bytes());
    }
    let row = &t.lines()[0];
    for (col, cell) in row.cells.iter().take(9).enumerate() {
        assert!(cell.scale_meta.is_none(), "col {col}");
        assert_eq!(cell.width, 1, "col {col}");
    }
    let text: String = (0..9).map(|col| row.cells[col].text()).collect();
    assert_eq!(text, "سلام دنیا");
    assert_eq!(t.cursor_position(), (9, 0));

    // A grapheme with ZWNJ keeps its extra codepoint, and a wide grapheme
    // occupies a normal two-cell block with a spacer instead of scale_meta.
    t.feed(b"\r\n");
    t.feed("\x1b]66;w=1;ه\u{200c}\x1b\\".as_bytes());
    t.feed("\x1b]66;w=2;界\x1b\\".as_bytes());
    let row = &t.lines()[1];
    assert!(row.cells[0].scale_meta.is_none());
    assert_eq!(row.cells[0].ch, 'ه');
    assert_eq!(row.cells[0].extra.as_deref(), Some("\u{200c}"));
    assert_eq!(row.cells[0].width, 1);
    assert!(row.cells[1].scale_meta.is_none());
    assert_eq!(row.cells[1].ch, '界');
    assert_eq!(row.cells[1].width, 2);
    assert_eq!(row.cells[2].width, 0);
    assert_eq!(t.cursor_position(), (3, 1));
}

#[test]
fn kitty_osc66_at_bottom_row_scrolls_full_block() {
    let mut t = Terminal::new(24, 5, 10);
    // Move to the last row, then print a 2-row scaled block: the screen must
    // scroll up one row and keep both block rows intact.
    t.feed(b"\x1b[5;1H");
    t.feed(b"\x1b]66;s=2:w=0;Heading\x1b\\");
    let origin = t
        .lines()
        .iter()
        .enumerate()
        .find_map(|(row, line)| {
            line.cells
                .iter()
                .position(|c| c.scale_meta.as_deref().is_some_and(|m| m.is_origin))
                .map(|col| (row, col))
        })
        .expect("origin cell");
    assert_eq!(origin, (3, 0));
    let meta = t.lines()[3].cells[0].scale_meta.as_deref().unwrap();
    assert_eq!(meta.span_rows, 2);
    assert_eq!(t.lines()[4].cells[0].width, 0);
    assert!(t.lines()[4].cells[0].scale_meta.is_some());
    assert_eq!(t.lines()[4].cells[13].width, 0);
}

#[test]
fn reflow_preserves_osc66_covered_cells_and_following_text() {
    let mut t = Terminal::new(24, 5, 10);
    t.feed(b"\x1b]66;s=2:w=0;Heading\x1b\\");
    t.feed(b"tail");
    t.resize(30, 5);
    let origin = &t.lines()[0].cells[0];
    let meta = origin.scale_meta.as_deref().expect("origin metadata");
    assert!(meta.is_origin);
    assert_eq!((meta.span_cols, meta.span_rows), (14, 2));
    assert_eq!(t.lines()[0].cells[14].ch, 't');
    assert_eq!(t.lines()[0].cells[17].ch, 'l');
    for col in 1..14 {
        let covered = &t.lines()[0].cells[col];
        assert_eq!(covered.width, 0, "row 0 col {col} covered");
        assert!(covered.scale_meta.is_some(), "row 0 col {col} metadata");
    }
    for col in 0..14 {
        let covered = &t.lines()[1].cells[col];
        assert_eq!(covered.width, 0, "row 1 col {col} covered");
        assert!(covered.scale_meta.is_some(), "row 1 col {col} metadata");
    }
    // Shrinking below the block width clamps the origin metadata to the new
    // grid instead of leaving an oversized block pointing off-screen.
    t.resize(10, 5);
    let origin = t
        .lines()
        .iter()
        .flat_map(|line| line.cells.iter())
        .find(|c| c.scale_meta.as_deref().is_some_and(|m| m.is_origin))
        .expect("origin after shrink");
    let meta = origin.scale_meta.as_deref().unwrap();
    assert!(meta.span_cols <= 10, "span_cols={}", meta.span_cols);
}

#[test]
fn kitty_osc99_decodes_base64_metadata_and_queries() {
    let mut t = Terminal::new(20, 3, 10);
    t.feed(b"\x1b]99;i=n1:d=0:u=2:a=report:c=1:o=unfocused:e=1:p=title;SGVsbG8=\x1b\\");
    t.feed(b"\x1b]99;i=n1:d=1:e=1:p=body;V29ybGQ=\x1b\\");
    let events = t.take_notification_events();
    assert_eq!(
        events,
        vec![NotificationEvent {
            title: "Hello".into(),
            body: "World".into(),
            id: Some("n1".into()),
            urgency: 2,
            action: NotificationAction::Report,
            close_reporting: true,
            occasion: NotificationOccasion::Unfocused,
        }]
    );
    assert!(t.take_notification_events().is_empty());

    // Capability query reply.
    t.feed(b"\x1b]99;i=q1:p=?\x1b\\");
    assert_eq!(
        t.take_responses(),
        b"\x1b]99;i=q1:p=?;a=focus,report:o=always,unfocused:u=0,1,2:p=title,body,close,alive\x1b\\"
    );
    // Close cancels a pending chunked notification.
    t.feed(b"\x1b]99;i=c1:d=0:p=title;Gone\x1b\\");
    t.feed(b"\x1b]99;i=c1:p=close\x1b\\");
    t.feed(b"\x1b]99;i=c1:d=1:p=body;Nope\x1b\\");
    let events = t.take_notification_events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].title, "");
    assert_eq!(events[0].body, "Nope");
    // Alive queries do not create notifications.
    t.feed(b"\x1b]99;i=c1:p=alive\x1b\\");
    assert!(t.take_notification_events().is_empty());
}

#[test]
fn osc50_profile_and_color_requests_are_queued() {
    let mut t = Terminal::new(20, 3, 10);
    t.feed(b"before\x1b]50;Profile=Work\x07after");
    assert_eq!(t.take_profile_changes(), vec!["profile=Work".to_string()]);
    t.feed(b"\x1b]50;SetProfile=Play\x1b\\\x1b]50;colors=rose-light\x07");
    assert_eq!(
        t.take_profile_changes(),
        vec!["profile=Play".to_string(), "colors=rose-light".to_string()]
    );
    // Empty values and malformed parts are ignored; the screen still updates.
    t.feed(b"\x1b]50;Profile=\x07\x1b]50;colors=\x07\x1b]50;bogus=1\x07");
    assert!(t.take_profile_changes().is_empty());
    let line: String = t.lines()[0]
        .cells
        .iter()
        .filter(|c| !c.is_spacer())
        .map(|c| c.ch)
        .collect();
    assert!(line.contains("beforeafter"), "{line:?}");
}

#[test]
fn osc22_pointer_shapes_update_terminal_state() {
    let mut t = Terminal::new(20, 3, 10);
    assert_eq!(t.pointer_shape(), PointerShape::Default);
    t.feed(b"\x1b]22;pointer\x1b\\");
    assert_eq!(t.pointer_shape(), PointerShape::Pointer);
    t.feed(b"\x1b]22;text\x07");
    assert_eq!(t.pointer_shape(), PointerShape::Text);
    t.feed(b"\x1b]22;crosshair\x1b\\");
    assert_eq!(t.pointer_shape(), PointerShape::Crosshair);
    t.feed(b"\x1b]22;wait\x1b\\");
    assert_eq!(t.pointer_shape(), PointerShape::Wait);
    t.feed(b"\x1b]22;not-allowed\x1b\\");
    assert_eq!(t.pointer_shape(), PointerShape::NotAllowed);
    t.feed(b"\x1b]22;grab\x1b\\");
    assert_eq!(t.pointer_shape(), PointerShape::Grab);
    t.feed(b"\x1b]22;ew-resize\x1b\\");
    assert_eq!(t.pointer_shape(), PointerShape::ResizeHorizontal);
    t.feed(b"\x1b]22;ns-resize\x1b\\");
    assert_eq!(t.pointer_shape(), PointerShape::ResizeVertical);
    t.feed(b"\x1b]22;default\x1b\\");
    assert_eq!(t.pointer_shape(), PointerShape::Default);
    // Unknown names are ignored instead of resetting the current shape.
    t.feed(b"\x1b]22;pointer\x1b\\");
    t.feed(b"\x1b]22;bogus\x1b\\");
    assert_eq!(t.pointer_shape(), PointerShape::Pointer);
    assert_eq!(PointerShape::from_name("xterm"), Some(PointerShape::Text));
}

#[test]
fn decscnm_preserves_osc_color_overrides_across_toggles() {
    let mut t = Terminal::new(10, 2, 10);
    t.feed(b"\x1b]10;#112233\x07\x1b]11;#445566\x07");
    assert_eq!(t.default_fg, [0x11, 0x22, 0x33]);
    assert_eq!(t.default_bg, [0x44, 0x55, 0x66]);
    t.feed(b"\x1b[?5h");
    assert_eq!(t.default_fg, [0x44, 0x55, 0x66]);
    assert_eq!(t.default_bg, [0x11, 0x22, 0x33]);
    t.feed(b"\x1b[?5l");
    assert_eq!(t.default_fg, [0x11, 0x22, 0x33]);
    assert_eq!(t.default_bg, [0x44, 0x55, 0x66]);
    // Repeated mode sets do not swap again.
    t.feed(b"\x1b[?5h\x1b[?5h");
    assert_eq!(t.default_fg, [0x44, 0x55, 0x66]);
    assert_eq!(t.default_bg, [0x11, 0x22, 0x33]);
}

#[test]
fn decslrm_wide_chars_stay_within_horizontal_margins() {
    let mut t = Terminal::new(8, 2, 10);
    t.feed(b"ABCDEFGH\x1b[?69h\x1b[3;7s");
    t.feed("中中中".as_bytes());
    assert_eq!(t.cursor_position(), (4, 1));
    assert_eq!(row_text(&t, 0), "AB中中GH");
    assert_eq!(row_text(&t, 1), "  中");
    assert_wide_consistent(&t);

    // A two-column DECSLRM region fits one wide glyph exactly at its right
    // edge without touching columns outside the margins.
    let mut exact = Terminal::new(6, 2, 10);
    exact.feed(b"abcdef\x1b[?69h\x1b[3;4s");
    exact.feed("中".as_bytes());
    assert_eq!(exact.cursor_position(), (3, 0));
    assert_eq!(row_text(&exact, 0), "ab中ef");
    assert_eq!(exact.lines()[0].cells[2].width, 2);
    assert_wide_consistent(&exact);
    exact.feed(b"X");
    assert_eq!(exact.cursor_position(), (3, 1));
    assert_eq!(row_text(&exact, 1), "  X");
    // Invalid zero-width margins (equal values) are rejected.
    exact.feed(b"\x1b[?69h\x1b[3;3sY");
    assert_eq!(row_text(&exact, 1), "  XY");

    // With autowrap disabled a wide glyph slides left to fit the right margin.
    let mut nowrap = Terminal::new(8, 2, 10);
    nowrap.feed(b"ABCDEFGH\x1b[?69h\x1b[3;7s\x1b[?7l\x1b[1;7H");
    nowrap.feed("中".as_bytes());
    assert_eq!(nowrap.cursor_position(), (6, 0));
    assert_eq!(row_text(&nowrap, 0), "ABCDE中H");
    assert_wide_consistent(&nowrap);
}

#[test]
fn line_generations_drive_shaping_cache_invalidation() {
    let mut t = Terminal::new(8, 3, 10);
    t.feed(b"one\r\ntwo\r\nthree");
    let gen0 = t.view_line_with_generation(0, 0).unwrap().0;
    let gen1 = t.view_line_with_generation(1, 0).unwrap().0;
    let gen2 = t.view_line_with_generation(2, 0).unwrap().0;
    assert_ne!(gen0, gen1);
    assert_ne!(gen1, gen2);

    // Writing on the current row invalidates only that row.
    t.feed(b"!");
    assert_eq!(t.view_line_with_generation(0, 0).unwrap().0, gen0);
    assert_eq!(t.view_line_with_generation(1, 0).unwrap().0, gen1);
    assert_ne!(t.view_line_with_generation(2, 0).unwrap().0, gen2);

    // Cursor motion and style-only changes preserve line generations; the
    // renderer keys those on the row style generation instead.
    t.feed(b"\x1b[H");
    assert_eq!(t.view_line_with_generation(0, 0).unwrap().0, gen0);
    let palette = t.palette_generation();
    t.set_theme_colors([1, 2, 3], [4, 5, 6], [7, 8, 9], [[10, 11, 12]; 16], true);
    assert_ne!(t.palette_generation(), palette);
    assert_eq!(t.view_line_with_generation(0, 0).unwrap().0, gen0);
    assert_eq!(t.view_line_with_generation(1, 0).unwrap().0, gen1);

    // Full-width scrolling relocates existing Line objects without touching
    // unchanged rows; the new bottom row gets a fresh generation.
    let mut t = Terminal::new(4, 2, 10);
    t.feed(b"aaaa\r\nbbbb");
    let gen_bbbb = t.view_line_with_generation(1, 0).unwrap().0;
    let gen_aaaa = t.view_line_with_generation(0, 0).unwrap().0;
    t.feed(b"\r\ncc");
    assert_eq!(t.view_line_with_generation(0, 0).unwrap().0, gen_bbbb);
    assert_eq!(t.view_line_with_generation(0, 1).unwrap().0, gen_aaaa);
    assert_ne!(t.view_line_with_generation(1, 0).unwrap().0, gen_aaaa);
}
