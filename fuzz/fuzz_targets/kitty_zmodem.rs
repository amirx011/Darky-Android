#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let input = &data[..data.len().min(64 * 1024)];
    darky_app::fuzz_api::zmodem_scan(input);
    darky_app::fuzz_api::png_rgba(input);

    // Exercise Kitty graphics APC, Sixel DCS, OSC 52/5522 and hyperlink paths
    // through the terminal parser with bounded input.
    let mut term = darky_term::Terminal::new(80, 24, 500);
    term.feed(b"\x1b_Ga=T,f=100;");
    term.feed(input);
    term.feed(b"\x1b\\");
    term.feed(b"\x1bPq");
    term.feed(input);
    term.feed(b"\x1b\\");
    let _ = term.take_clipboard_requests();
    let _ = term.take_mime_clipboard_requests();
    let _ = term.take_responses();
});
