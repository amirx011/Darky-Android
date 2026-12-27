//! Deterministic VT/ANSI/OSC/DCS/APC fuzz harness.
//!
//! Uses a tiny Xorshift64 PRNG with fixed seeds (no external dependencies) so
//! failures reproduce identically. Runs cheaply inside `cargo test` while
//! exercising parser states, screen edits, resizing, scrolling and reset.

use darky_term::terminal::Terminal;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }

    fn byte(&mut self) -> u8 {
        self.next_u64() as u8
    }
}

const EDGE_SEQUENCES: &[&[u8]] = &[
    b"\x1b[65535;65535H",
    b"\x1b[65535;65535;65535;65535;65535m",
    b"\x1b[65535@",
    b"\x1b[65535P",
    b"\x1b[65535X",
    b"\x1b[65535L",
    b"\x1b[65535M",
    b"\x1b[65535b",
    b"\x1b[65535;65535r",
    b"\x1b[?69h\x1b[65535;65535s",
    b"\x1b[3;1;1;1;1;1r",
    b"\x1b[?1049h\x1b[?1049l",
    b"\x1b[?47h\x1b[?47l",
    b"\x1b[?2026h\x1b[?2026l",
    b"\x1b[?2027h",
    b"\x1b[?2027l",
    b"\x1b[?2004h",
    b"\x1b[3J",
    b"\x1b[2J\x1b[H",
    b"\x1b#8",
    b"\x1bc",
    b"\x1b]0;\x07\xff\xfe\xfd",
    b"\x1b]66;s=2:w=0:n=1:d=1;Hi\x1b\\",
    b"\x1b]52;c;?\x07",
    b"\x1bPq#0;2;0;0;0#1~~@\x1b\\",
    b"\x1b_Ga=T,f=32,s=1,v=1,i=1;AAAA\x1b\\",
    b"\x1b_Ga=q,i=1;AAAA\x1b\\",
    b"\x1b_Ga=d,d=a\x1b\\",
];

fn gen_csi(rng: &mut Rng) -> Vec<u8> {
    let mut out = b"\x1b[".to_vec();
    if rng.below(3) == 0 {
        let markers = b"?><;=";
        out.push(markers[rng.below(markers.len())]);
    }
    let params = 1 + rng.below(5);
    for i in 0..params {
        if i > 0 {
            out.push(if rng.below(6) == 0 { b':' } else { b';' });
        }
        match rng.below(6) {
            0 => out.extend_from_slice(b"65535"),
            1 => out.extend_from_slice(b"0"),
            2 => out.extend_from_slice(b"999999999"),
            3 => out.extend_from_slice(b"1"),
            _ => {
                for _ in 0..1 + rng.below(3) {
                    out.push(b'0' + rng.below(10) as u8);
                }
            }
        }
    }
    if rng.below(4) == 0 {
        out.push(*b" $!'\"*".get(rng.below(6)).unwrap());
    }
    let finals = b"@ABCDEFGHJKLMPSTXZbcdefghlmnpqrstuxyz~";
    out.push(finals[rng.below(finals.len())]);
    out
}

fn gen_osc(rng: &mut Rng) -> Vec<u8> {
    let mut out = b"\x1b]".to_vec();
    let code = match rng.below(10) {
        0 => b"0".to_vec(),
        1 => b"2".to_vec(),
        2 => b"8;id=x".to_vec(),
        3 => b"52;c;".to_vec(),
        4 => b"66;s=2:w=0".to_vec(),
        5 => b"133;D;1".to_vec(),
        6 => b"5522;type=write".to_vec(),
        7 => b"9999999999999999999999".to_vec(),
        _ => {
            let mut v = Vec::new();
            for _ in 0..rng.below(6) {
                v.push(b'0' + rng.below(10) as u8);
            }
            v
        }
    };
    out.extend_from_slice(&code);
    out.push(b';');
    let body = 0..rng.below(32);
    for _ in body {
        match rng.below(8) {
            0 => out.extend_from_slice("سلام".as_bytes()),
            1 => out.extend_from_slice("中".as_bytes()),
            2 => out.push(rng.byte()),
            _ => out.push(b'a' + rng.below(26) as u8),
        }
    }
    if rng.below(2) == 0 {
        out.push(0x07);
    } else {
        out.extend_from_slice(b"\x1b\\");
    }
    out
}

fn gen_dcs(rng: &mut Rng) -> Vec<u8> {
    let mut out = b"\x1bP".to_vec();
    if rng.below(2) == 0 {
        out.push(b'q');
        let sixel_alphabet = b"#0;2~!@$?-[\\]^_`0123456789";
        for _ in 0..1 + rng.below(20) {
            out.push(sixel_alphabet[rng.below(sixel_alphabet.len())]);
        }
    } else {
        out.extend_from_slice(b"1+r");
        for _ in 0..rng.below(16) {
            out.push(b'!' + rng.below(90) as u8);
        }
    }
    let _ = rng.below(4);
    out.extend_from_slice(b"\x1b\\");
    out
}

fn gen_apc(rng: &mut Rng) -> Vec<u8> {
    let mut out = b"\x1b_G".to_vec();
    let controls = [
        b"a=T,f=32,s=1,v=1,i=1;".as_slice(),
        b"a=T,f=24,s=2,v=2,i=2;".as_slice(),
        b"a=t;".as_slice(),
        b"a=p,i=1,p=1,x=1,y=1;".as_slice(),
        b"a=d,d=a;".as_slice(),
        b"a=T,f=100,q=2,t=s,i=3;dGVzdA==".as_slice(),
    ];
    out.extend_from_slice(controls[rng.below(controls.len())]);
    let b64 = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/=";
    for _ in 0..rng.below(12) {
        out.push(b64[rng.below(b64.len())]);
    }
    if rng.below(2) == 0 {
        out.extend_from_slice(b"\x1b\\");
    } else {
        out.push(0x07);
    }
    out
}

fn gen_edge_tokens(rng: &mut Rng) -> Vec<u8> {
    let mut out = Vec::new();
    for _ in 0..1 + rng.below(3) {
        let token = EDGE_SEQUENCES[rng.below(EDGE_SEQUENCES.len())];
        out.extend_from_slice(token);
    }
    out
}

fn gen_chunk(rng: &mut Rng) -> Vec<u8> {
    match rng.below(100) {
        0..=24 => gen_csi(rng),
        25..=44 => gen_osc(rng),
        45..=58 => gen_dcs(rng),
        59..=68 => gen_apc(rng),
        69..=78 => gen_edge_tokens(rng),
        79..=84 => {
            // Random raw bytes including broken UTF-8 and controls.
            let len = 1 + rng.below(24);
            (0..len).map(|_| rng.byte()).collect()
        }
        _ => {
            // Printable text with wide / combining / RTL glyphs.
            let mut out = Vec::new();
            let pieces: &[&[u8]] = &[
                b"abc",
                b" ",
                "中".as_bytes(),
                "文".as_bytes(),
                "سلام".as_bytes(),
                "e\u{301}".as_bytes(),
                "👨‍👩‍👧‍👦".as_bytes(),
                b"\r\n",
                b"\r",
                b"\n",
                b"\x08",
                b"\x09",
            ];
            for _ in 0..1 + rng.below(6) {
                let piece = pieces[rng.below(pieces.len())];
                out.extend_from_slice(piece);
            }
            out
        }
    }
}

fn assert_no_orphan_spacers(line: &darky_term::Line) {
    for (i, cell) in line.cells.iter().enumerate() {
        let meta_covered = cell.scale_meta.is_some();
        if cell.width >= 2 && !meta_covered {
            assert!(
                line.cells
                    .get(i + 1)
                    .is_some_and(|next| next.width == 0 && next.scale_meta.is_none()),
                "wide cell at {i} is missing its trailing spacer"
            );
        }
        if cell.width == 0 && !meta_covered {
            assert!(
                i > 0 && line.cells[i - 1].width >= 2,
                "orphan wide spacer at column {i}"
            );
        }
    }
}

fn assert_invariants(term: &Terminal, scrollback_limit: usize, step: usize) {
    let (cx, cy) = term.cursor_position();
    assert!(
        cx < term.cols && cy < term.rows,
        "cursor out of bounds at step {step}: ({cx}, {cy}) for {}x{}",
        term.cols,
        term.rows
    );
    assert!(
        term.scrollback_len() <= scrollback_limit,
        "scrollback {} exceeds cap {scrollback_limit} at step {step}",
        term.scrollback_len()
    );
    // Hyperlinks are pruned at the table boundary; this grid/scrollback size
    // can reference far fewer than the 4096-entry cap.
    assert!(
        term.hyperlinks.len() <= 4096,
        "hyperlink table grew to {} at step {step}",
        term.hyperlinks.len()
    );
    assert!(
        term.graphics.placements.len() <= 1024,
        "placements grew to {} at step {step}",
        term.graphics.placements.len()
    );
    let graphics_bytes: usize = term
        .graphics
        .images
        .values()
        .map(|image| {
            let root = image.root_pixels.as_ref().map_or(0, Vec::len);
            let frames: usize = image.frames.iter().map(|frame| frame.pixels.len()).sum();
            image
                .pixels
                .len()
                .saturating_add(root)
                .saturating_add(frames)
        })
        .sum();
    let total_cap = 320 * 1024 * 1024;
    assert!(
        graphics_bytes <= total_cap,
        "graphics store {graphics_bytes} exceeds cap {total_cap} at step {step}"
    );

    for (_, line) in term.searchable_lines() {
        assert_no_orphan_spacers(line);
    }
}

#[test]
fn random_terminal_streams_preserve_all_invariants() {
    const SEEDS: [u64; 3] = [
        0x1234_5678_9ABC_DEF1,
        0xDEAD_BEEF_CAFE_F00D,
        0x0BAD_5EED_1234_9876,
    ];
    const SCROLLBACK_LIMIT: usize = 32;
    for seed in SEEDS {
        let mut rng = Rng::new(seed);
        let mut cols = 16 + rng.below(16);
        let mut rows = 4 + rng.below(8);
        let mut term = Terminal::new(cols, rows, SCROLLBACK_LIMIT);
        for step in 0..1200 {
            match rng.below(100) {
                0..=69 => {
                    let chunk = gen_chunk(&mut rng);
                    term.feed(&chunk);
                }
                70..=78 => {
                    cols = 1 + rng.below(40);
                    rows = 1 + rng.below(16);
                    term.resize(cols, rows);
                }
                79..=84 => {
                    let max = term.max_scroll_offset();
                    term.scroll_offset = if max == 0 { 0 } else { rng.below(max + 1) };
                    term.feed(b"x");
                }
                85..=88 => {
                    // Viewport scrolling via region/scroll commands.
                    term.feed(b"\x1b[S");
                    term.feed(b"\x1b[T");
                }
                _ => {
                    let chunk = gen_chunk(&mut rng);
                    term.feed(&chunk);
                }
            }
            assert_invariants(&term, SCROLLBACK_LIMIT, step);
        }
    }
}

#[test]
fn running_every_edge_sequence_keeps_invariants() {
    for (i, seq) in EDGE_SEQUENCES.iter().enumerate() {
        let mut term = Terminal::new(8, 4, 16);
        term.feed(b"prefix \x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\");
        term.feed(seq);
        term.resize(4, 2);
        term.resize(12, 6);
        assert_invariants(&term, 16, i);
    }
}
