use super::*;

pub(super) fn translate_charset(charset: Charset, ch: char) -> char {
    match charset {
        Charset::DecSpecial => match ch {
            '`' => '◆',
            'a' => '▒',
            'b' => '␉',
            'c' => '␌',
            'd' => '␍',
            'e' => '␊',
            'f' => '°',
            'g' => '±',
            'h' => '␤',
            'i' => '␋',
            'j' => '┘',
            'k' => '┐',
            'l' => '┌',
            'm' => '└',
            'n' => '┼',
            'o' => '⎺',
            'p' => '⎻',
            'q' => '─',
            'r' => '⎼',
            's' => '⎽',
            't' => '├',
            'u' => '┤',
            'v' => '┴',
            'w' => '┬',
            'x' => '│',
            'y' => '≤',
            'z' => '≥',
            '{' => 'π',
            '|' => '≠',
            '}' => '£',
            '~' => '·',
            other => other,
        },
        Charset::Uk => match ch {
            '#' => '£',
            other => other,
        },
        Charset::Ascii => ch,
    }
}

pub(super) fn line_is_blank(line: &Line) -> bool {
    line.cells
        .iter()
        .all(|c| c.ch == ' ' && c.extra.is_none() && c.bg == Color::Default)
}

/// XTGETTCAP answers for capabilities Darky really implements. `Some(None)`
/// is a true boolean capability, `Some(Some(value))` a string/number one.
/// Capability names are case-sensitive terminfo names.
pub(super) fn xtgettcap_value(name: &str) -> Option<Option<&'static str>> {
    match name {
        "TN" => Some(Some("darky")),
        "RGB" => Some(Some("8/8/8")),
        "Tc" | "Su" => Some(None),
        "Co" => Some(Some("256")),
        "Ms" => Some(Some("\x1b]52;%p1%s;%p2%s\x1b\\")),
        "Ss" => Some(Some("\x1b[%p1%d q")),
        "Se" => Some(Some("\x1b[0 q")),
        "Smulx" => Some(Some("\x1b[4:%p1%dm")),
        "Setulc" => Some(Some(
            "\x1b[58:2:%p1%{65536}%/%d:%p1%{256}%/%{255}%&%d:%p1%{255}%&%d%;m",
        )),
        "Sync" => Some(Some("\x1bP=%p1%ds\x1b\\")),
        _ => None,
    }
}

/// A width-2 cell must be followed by its spacer and a spacer must be
/// preceded by its head; blank any orphan left at an edit boundary.
pub(super) fn normalize_wide(line: &mut Line, pen: &Pen) {
    let len = line.cells.len();
    for i in 0..len {
        let orphan = match line.cells[i].width {
            2 => i + 1 >= len || !line.cells[i + 1].is_spacer(),
            // Kitty OSC 66 covered cells also use width 0, but they carry
            // scale metadata and are owned by their origin cell.
            0 => line.cells[i].scale_meta.is_none() && (i == 0 || line.cells[i - 1].width != 2),
            _ => false,
        };
        if orphan {
            line.cells[i] = Cell::blank(pen);
        }
    }
}

pub(super) fn copy_line_segment(
    dst: &mut Line,
    src_cells: &[Cell],
    src_wrapped: bool,
    left: usize,
    right: usize,
    pen: &Pen,
) {
    dst.touch();
    let width = dst.cells.len().min(src_cells.len());
    let full_width = left == 0 && right >= width;
    let left = left.min(width);
    let right = right.min(width);
    dst.cells[left..right].clone_from_slice(&src_cells[left..right]);
    if full_width {
        dst.wrapped = src_wrapped;
    }
    normalize_wide(dst, pen);
}

pub(super) fn blank_line_segment(line: &mut Line, left: usize, right: usize, pen: &Pen) {
    line.touch();
    let width = line.cells.len();
    let full_width = left == 0 && right >= width;
    let left = left.min(width);
    let right = right.min(width);
    for cell in &mut line.cells[left..right] {
        *cell = Cell::blank(pen);
    }
    if full_width {
        line.wrapped = false;
    }
    normalize_wide(line, pen);
}

pub(super) fn shift_line_right(line: &mut Line, left: usize, right: usize, pen: &Pen) {
    line.touch();
    let width = line.cells.len();
    let left = left.min(width);
    let right = right.min(width);
    if left >= right {
        return;
    }
    for i in (left + 1..right).rev() {
        line.cells[i] = line.cells[i - 1].clone();
    }
    line.cells[left] = Cell::blank(pen);
    normalize_wide(line, pen);
}

pub(super) fn shift_line_left(line: &mut Line, left: usize, right: usize, pen: &Pen) {
    line.touch();
    let width = line.cells.len();
    let left = left.min(width);
    let right = right.min(width);
    if left >= right {
        return;
    }
    for i in left..right.saturating_sub(1) {
        line.cells[i] = line.cells[i + 1].clone();
    }
    line.cells[right - 1] = Cell::blank(pen);
    normalize_wide(line, pen);
}

pub(super) fn is_regional_indicator(ch: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&ch)
}

pub(super) fn is_skin_tone_modifier(ch: char) -> bool {
    ('\u{1F3FB}'..='\u{1F3FF}').contains(&ch)
}

pub(super) fn scroll_region_up(
    lines: &mut [Line],
    top: usize,
    bottom: usize,
    count: usize,
    pen: &Pen,
    left: usize,
    right: usize,
) {
    let rows = lines.len();
    if rows == 0 || top >= rows || bottom >= rows || top > bottom || left >= right {
        return;
    }
    let height = bottom - top + 1;
    let count = count.min(height);
    if count == 0 {
        return;
    }
    if count >= height {
        for line in &mut lines[top..=bottom] {
            blank_line_segment(line, left, right, pen);
        }
        return;
    }
    // Snapshot the source rows so overlapping shifts cannot clobber them.
    let sources: Vec<(Vec<Cell>, bool)> = lines[top + count..=bottom]
        .iter()
        .map(|line| (line.cells.clone(), line.wrapped))
        .collect();
    for (dst, (src_cells, src_wrapped)) in
        lines[top..=bottom - count].iter_mut().zip(sources.iter())
    {
        copy_line_segment(dst, src_cells, *src_wrapped, left, right, pen);
    }
    for line in &mut lines[bottom + 1 - count..=bottom] {
        blank_line_segment(line, left, right, pen);
    }
}

pub(super) fn scroll_region_down(
    lines: &mut [Line],
    top: usize,
    bottom: usize,
    count: usize,
    pen: &Pen,
    left: usize,
    right: usize,
) {
    let rows = lines.len();
    if rows == 0 || top >= rows || bottom >= rows || top > bottom || left >= right {
        return;
    }
    let height = bottom - top + 1;
    let count = count.min(height);
    if count == 0 {
        return;
    }
    if count >= height {
        for line in &mut lines[top..=bottom] {
            blank_line_segment(line, left, right, pen);
        }
        return;
    }
    let sources: Vec<(Vec<Cell>, bool)> = lines[top..=bottom - count]
        .iter()
        .map(|line| (line.cells.clone(), line.wrapped))
        .collect();
    for (dst, (src_cells, src_wrapped)) in
        lines[top + count..=bottom].iter_mut().zip(sources.iter())
    {
        copy_line_segment(dst, src_cells, *src_wrapped, left, right, pen);
    }
    for line in &mut lines[top..top + count] {
        blank_line_segment(line, left, right, pen);
    }
}

pub(super) fn default_palette() -> [Rgb; 256] {
    let mut pal = [[0u8; 3]; 256];
    let ansi16: [Rgb; 16] = [
        [0, 0, 0],
        [205, 49, 49],
        [13, 188, 121],
        [229, 229, 16],
        [36, 114, 200],
        [188, 63, 188],
        [17, 168, 205],
        [229, 229, 229],
        [102, 102, 102],
        [241, 76, 76],
        [35, 209, 139],
        [245, 245, 67],
        [59, 142, 234],
        [214, 112, 214],
        [41, 184, 219],
        [255, 255, 255],
    ];
    for (slot, rgb) in pal.iter_mut().zip(ansi16) {
        *slot = rgb;
    }
    let levels: [u8; 6] = [0, 95, 135, 175, 215, 255];
    for (i, slot) in pal.iter_mut().enumerate().take(232).skip(16) {
        let idx = i - 16;
        let r = levels[idx / 36];
        let g = levels[(idx / 6) % 6];
        let b = levels[idx % 6];
        *slot = [r, g, b];
    }
    for (i, slot) in pal.iter_mut().enumerate().skip(232) {
        let v = (8 + (i - 232) * 10) as u8;
        *slot = [v, v, v];
    }
    pal
}
