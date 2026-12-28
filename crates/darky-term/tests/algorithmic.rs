//! Targeted boundary tests for terminal algorithms: alt-screen Kitty image
//! anchors across scroll/resize/ED3 and margin edits around wide cells.

use darky_term::Line;
use darky_term::Terminal;

fn row_text(term: &Terminal, row: usize) -> String {
    term.lines()[row]
        .cells
        .iter()
        .map(|c| c.text())
        .collect::<String>()
        .trim_end()
        .to_string()
}

fn assert_wide_pairing(line: &Line, context: &str) {
    for (i, cell) in line.cells.iter().enumerate() {
        if cell.width >= 2 {
            assert!(
                line.cells
                    .get(i + 1)
                    .is_some_and(|next| next.width == 0 && next.is_spacer()),
                "{context}: wide head at {i} missing spacer: {:?}",
                line.cells
                    .iter()
                    .map(|c| (c.ch, c.width))
                    .collect::<Vec<_>>()
            );
        } else if cell.width == 0 {
            assert!(
                i > 0 && line.cells[i - 1].width >= 2,
                "{context}: orphan spacer at {i}"
            );
        }
    }
}

fn placement_row(term: &Terminal, image_id: u32) -> Option<(u64, i64)> {
    term.graphics
        .placements
        .iter()
        .find(|p| p.image_id == image_id)
        .map(|p| (p.abs_row, p.abs_row as i64 - term.scrolled_lines as i64))
}

#[test]
fn alt_screen_image_anchors_track_scroll_resize_and_ed3() {
    let mut t = Terminal::new(20, 4, 100);
    // Put a couple of rows into primary scrollback.
    for i in 0..6 {
        t.feed(format!("primary-{i:02} long tail\r\n").as_bytes());
    }
    assert!(t.scrolled_lines >= 2);
    // Primary placement on visible row 1.
    t.feed(b"\x1b[2;1H\x1b_Ga=T,f=24,s=2,v=1,i=1,C=1,c=1,r=1;/wAAAP8A\x1b\\");
    let primary_before = placement_row(&t, 1).expect("primary placement");
    assert_eq!(primary_before.1, 1);
    assert!(
        !t.graphics
            .placements
            .iter()
            .find(|p| p.image_id == 1)
            .unwrap()
            .alt_screen
    );

    // Enter the alternate screen and place an image on alt row 1.
    t.feed(b"\x1b[?1049h\x1b[2;1H");
    t.feed(b"\x1b_Ga=T,f=24,s=2,v=1,i=2,C=1,c=1,r=1;/wAAAP8A\x1b\\");
    let alt_start = placement_row(&t, 2).expect("alt placement");
    assert_eq!(alt_start.1, 1);
    assert!(
        t.graphics
            .placements
            .iter()
            .find(|p| p.image_id == 2)
            .unwrap()
            .alt_screen
    );

    // Alt-screen scroll up moves the alt image with its row; primary stays.
    t.feed(b"\x1b[S");
    assert_eq!(placement_row(&t, 2).unwrap().1, 0);
    assert_eq!(placement_row(&t, 1).unwrap(), primary_before);
    // And scroll down puts it back.
    t.feed(b"\x1b[T");
    assert_eq!(placement_row(&t, 2).unwrap().1, 1);

    // Row-only resize keeps the anchor on the same alt row.
    t.resize(20, 6);
    assert_eq!(placement_row(&t, 2).unwrap().1, 1);
    // Column reflow may change primary scrollback depth; the alt placement
    // must track the absolute base so its visible row stays at 1.
    t.resize(8, 6);
    assert_eq!(placement_row(&t, 2).unwrap().1, 1);
    // ED 3 rebases scrollback while preserving on-screen anchors on both
    // screens.
    let primary_before_ed3 = placement_row(&t, 1).expect("primary placement after resize");
    assert!(primary_before_ed3.1 >= 0 && primary_before_ed3.1 < t.rows as i64);
    t.feed(b"\x1b[3J");
    assert_eq!(t.scrolled_lines, 0);
    assert_eq!(placement_row(&t, 2).unwrap(), (1, 1));
    let primary_after = placement_row(&t, 1).expect("primary survives ED 3");
    assert_eq!(
        primary_after,
        (primary_before_ed3.1 as u64, primary_before_ed3.1)
    );

    // Leaving the alt screen hides alt placements and keeps primary anchors.
    t.feed(b"\x1b[?1049l");
    assert!(!t.is_alt_screen());
    assert!(placement_row(&t, 2).is_some(), "alt placement stays scoped");
    assert_eq!(placement_row(&t, 1).unwrap(), primary_after);
    assert!(
        t.graphics
            .placements
            .iter()
            .find(|p| p.image_id == 2)
            .unwrap()
            .alt_screen
    );
}

#[test]
fn decstbm_decslrm_edit_ops_keep_wide_cells_paired() {
    let mut t = Terminal::new(12, 5, 20);
    t.feed("A中B文C\r\n".as_bytes());
    t.feed(b"1234567890ab\r\nABCDEFGHIJKL\r\nmnopqrstuvwx\r\nYZ0123456789");
    let outside_before = row_text(&t, 0);
    assert_eq!(outside_before, "A中B文C");

    // Rows 2..4 and columns 4..9 active together; ICH/DCH/IL/DL/ECH must
    // never leave orphaned spacer halves.
    t.feed(b"\x1b[?69h\x1b[4;9s\x1b[2;4r");
    t.feed(b"\x1b[2;4H\x1b[2@");
    assert_wide_pairing(&t.lines()[0], "ich row0");
    t.feed(b"\x1b[3;5H\x1b[P");
    for (row, line) in t.lines().iter().enumerate() {
        assert_wide_pairing(line, &format!("dch row{row}"));
    }
    t.feed(b"\x1b[3;6H\x1b[2L");
    t.feed(b"\x1b[4;5H\x1b[M");
    t.feed(b"\x1b[2;5H\x1b[2X");
    for (row, line) in t.lines().iter().enumerate() {
        assert_wide_pairing(line, &format!("edits row{row}"));
    }
    // Row 0 is outside the vertical scroll region and must stay intact.
    assert_eq!(row_text(&t, 0), outside_before);
    let (cx, cy) = t.cursor_position();
    assert!(cx < t.cols && cy < t.rows);

    // Combined margins also hold for scrolls and insert-mode printing.
    t.feed(b"\x1b[2;4H\x1b[4h");
    t.feed("中".as_bytes());
    t.feed(b"\x1b[4l\x1b[S\x1b[T");
    for (row, line) in t.lines().iter().enumerate() {
        assert_wide_pairing(line, &format!("scroll row{row}"));
    }
    assert_eq!(row_text(&t, 0), outside_before);
}

#[test]
fn selective_erase_preserves_protected_wide_cells() {
    let mut t = Terminal::new(8, 2, 10);
    // Print the first cells with DECSCA protection enabled, then an
    // unprotected cell at the end.
    t.feed(b"\x1b[1\"q");
    t.feed("A中B".as_bytes());
    t.feed(b"\x1b[0\"qC\x1b[1;1H\x1b[?0K");
    assert_wide_pairing(&t.lines()[0], "selective erase");
    let protected: String = t.lines()[0]
        .cells
        .iter()
        .filter(|c| c.attrs.protected)
        .map(|c| c.text())
        .collect();
    assert!(
        protected.contains('中'),
        "wide protected cell erased: {protected:?}"
    );
    assert_eq!(row_text(&t, 0), "A中B");
    assert_eq!(t.lines()[0].cells[4].ch, ' ');
}
