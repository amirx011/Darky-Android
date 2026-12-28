#![no_main]

use libfuzzer_sys::fuzz_target;

const MAX_INPUT: usize = 16 * 1024;

fuzz_target!(|data: &[u8]| {
    let input = &data[..data.len().min(MAX_INPUT)];
    let mut term = darky_term::Terminal::new(80, 24, 2000);
    term.feed(input);
    // Resize and reset/alternate-screen sequences must keep cursor and grid
    // bounds consistent after arbitrary parsing.
    let (col, row) = term.cursor_position();
    let rows = term.lines().len();
    assert!(rows > 0 && rows <= 24, "rows out of bounds: {rows}");
    assert!(col <= 80 && row <= 24, "cursor escaped grid: {col},{row}");

    // Exercise a resize and a few control sequences on the same state.
    term.resize(40, 12);
    term.feed(b"\x1b[?1049h\x1b[2J\x1b[H\x1b[999;999H");
    let (col, row) = term.cursor_position();
    assert!(col <= 40 && row <= 12, "post-resize cursor escaped grid");
    term.feed(b"\x1b[?1049l");
    let _ = term.take_responses();
    let _ = term.take_clipboard_requests();
    let _ = term.take_notifications();
    let _ = term.take_window_ops();
});
