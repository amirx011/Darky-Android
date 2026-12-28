//! Deterministic reflow property tests.
//!
//! Feeds mixed ASCII/RTL/CJK/grapheme buffers and OSC 66 scaled blocks through
//! random column/row resize sequences (including alt-screen resizes) and
//! asserts grid/layout invariants hold.

use darky_term::terminal::Terminal;
use darky_term::Line;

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
}

const PIECES: &[&str] = &[
    "alpha",
    "beta",
    "سلام",
    "دنیا",
    "مرحبا",
    "中文",
    "字符测试",
    "👨‍👩‍👧‍👦",
    "👩🏽‍💻",
    "🇺🇸",
    "🇮🇷",
    "e\u{301}",
    "a\u{200d}b",
    "0123",
];

fn assert_wide_pairing(line: &Line) {
    for (i, cell) in line.cells.iter().enumerate() {
        let covered = cell.scale_meta.is_some();
        if cell.width >= 2 && !covered {
            assert!(
                line.cells
                    .get(i + 1)
                    .is_some_and(|next| next.width == 0 && next.scale_meta.is_none()),
                "wide cell {i} lacks trailing spacer"
            );
        }
        if cell.width == 0 && !covered {
            assert!(
                i > 0 && line.cells[i - 1].width >= 2,
                "orphan spacer at {i}"
            );
        }
    }
}

fn check_invariants(term: &Terminal) {
    let (x, y) = term.cursor_position();
    assert!(
        x < term.cols && y < term.rows,
        "cursor ({x},{y}) outside {}x{}",
        term.cols,
        term.rows
    );
    for (_, line) in term.searchable_lines() {
        assert_wide_pairing(line);
    }
}

fn flattened(term: &Terminal) -> String {
    let mut out = String::new();
    for (_, line) in term.searchable_lines() {
        for cell in &line.cells {
            out.push_str(&cell.text());
        }
    }
    out
}

fn random_buffer(rng: &mut Rng, lines: usize) -> String {
    let mut buf = String::from("\x1b[?2027h\x1b[?8452h");
    for _ in 0..lines {
        let words = 2 + rng.below(10);
        for _ in 0..words {
            buf.push_str(PIECES[rng.below(PIECES.len())]);
            buf.push(' ');
        }
        buf.push_str("\r\n");
    }
    buf
}

const WIDTHS: &[usize] = &[4, 5, 7, 13, 20, 41, 80, 120];
const HEIGHTS: &[usize] = &[1, 2, 3, 6, 12, 24, 40];

#[test]
fn random_resizes_preserve_grid_invariants() {
    for seed in [
        0xA1B2_C3D4_E5F6_0718,
        0x1020_3040_5060_7080,
        0xFEED_FACE_B00C_1234,
        0x5EED_5EED_5EED_0001,
    ] {
        let mut rng = Rng::new(seed);
        let mut term = Terminal::new(30, 8, 500);
        term.feed(random_buffer(&mut rng, 6).as_bytes());
        check_invariants(&term);
        for step in 0..32 {
            let cols = WIDTHS[rng.below(WIDTHS.len())];
            let rows = HEIGHTS[rng.below(HEIGHTS.len())];
            term.resize(cols, rows);
            check_invariants(&term);
            if step % 5 == 0 {
                term.feed(random_buffer(&mut rng, 1).as_bytes());
                check_invariants(&term);
            }
        }
    }
}

#[test]
fn alt_screen_resize_does_not_truncate_primary_history() {
    for seed in [0x1111_2222_3333_4444, 0x9999_8888_7777_6666] {
        let mut rng = Rng::new(seed);
        let mut term = Terminal::new(24, 6, 500);
        term.feed(b"\x1b[?2027h");
        let mut tokens = Vec::new();
        for i in 0..12 {
            let token = format!("tk{i:02}");
            term.feed(token.as_bytes());
            term.feed(b" ".as_slice());
            term.feed(PIECES[rng.below(PIECES.len())].as_bytes());
            term.feed(b"\r\n");
            tokens.push(token);
        }
        check_invariants(&term);
        term.feed(b"\x1b[?1049h");
        term.feed(b"alt-screen content \x1b[?2026h");
        check_invariants(&term);
        for _ in 0..20 {
            let cols = WIDTHS[rng.below(WIDTHS.len())];
            let rows = HEIGHTS[rng.below(HEIGHTS.len())];
            term.resize(cols, rows);
            assert!(term.alt_active() || term.is_alt_screen());
            check_invariants(&term);
            term.feed(b"alt");
            check_invariants(&term);
        }
        term.feed(b"\x1b[?1049l");
        assert!(!term.is_alt_screen());
        check_invariants(&term);
        let text = flattened(&term);
        for token in tokens {
            assert!(
                text.contains(&token),
                "primary token {token} lost after alt-screen resize\n{text}"
            );
        }
    }
}

#[test]
fn osc66_scaled_blocks_and_following_text_survive_resizes() {
    for seed in [0xC0FF_EE00_1234_5678, 0xABCD_EF01_2345_6789] {
        let mut rng = Rng::new(seed);
        let mut term = Terminal::new(32, 8, 500);
        term.feed(b"\x1b[?2027h");
        let mut tails = Vec::new();
        for i in 0..4 {
            let tail = format!("TAIL{i}");
            term.feed(b"\x1b]66;s=2:w=0:n=1:d=1;Heading\x1b\\");
            term.feed(b" \x1b]66;s=1:w=6;Block\x1b\\");
            term.feed(tail.as_bytes());
            term.feed(b"\r\n");
            tails.push(tail);
        }
        check_invariants(&term);
        for _ in 0..16 {
            let cols = WIDTHS[rng.below(WIDTHS.len())];
            let rows = HEIGHTS[rng.below(HEIGHTS.len())];
            term.resize(cols, rows);
            check_invariants(&term);
        }
        let text = flattened(&term);
        for tail in tails {
            assert!(
                text.contains(&tail),
                "text {tail} corrupted after OSC 66 resize\n{text}"
            );
        }
    }
}
