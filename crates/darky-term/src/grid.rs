//! Screen lines and cursor state.

use crate::color::{Cell, Pen};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_LINE_GENERATION: AtomicU64 = AtomicU64::new(1);

fn next_line_generation() -> u64 {
    NEXT_LINE_GENERATION.fetch_add(1, Ordering::Relaxed)
}

/// Character sets selectable with G0-G3 and single shifts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Charset {
    #[default]
    Ascii,
    DecSpecial,
    Uk,
}

/// DECDWL/DECDHL line attribute.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineSize {
    #[default]
    Normal,
    DoubleWidth,
    DoubleHeightTop,
    DoubleHeightBottom,
}

#[derive(Debug)]
pub struct Line {
    pub cells: Vec<Cell>,
    pub wrapped: bool,
    pub size_attr: LineSize,
    /// Monotonic content generation. Every mutation bumps it and the renderer
    /// keys shaped-text reuse on it instead of re-hashing row text each frame.
    generation: u64,
}

impl Clone for Line {
    fn clone(&self) -> Self {
        Self {
            cells: self.cells.clone(),
            wrapped: self.wrapped,
            size_attr: self.size_attr,
            generation: next_line_generation(),
        }
    }
}

impl Line {
    pub fn new(cols: usize, pen: &Pen) -> Self {
        Self {
            cells: vec![Cell::blank(pen); cols],
            wrapped: false,
            size_attr: LineSize::Normal,
            generation: next_line_generation(),
        }
    }

    /// A unique generation for every content/style mutation of this line.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Invalidate any cached shaped text derived from this line.
    #[inline]
    pub fn touch(&mut self) {
        self.generation = next_line_generation();
    }

    pub fn resize(&mut self, cols: usize, pen: &Pen) {
        if cols == self.cells.len() {
            return;
        }
        self.touch();
        if cols < self.cells.len() {
            // Never leave half of a wide cell behind.
            if self.cells.get(cols).map(|c| c.is_spacer()).unwrap_or(false) && cols > 0 {
                self.cells[cols - 1] = Cell::blank(pen);
            }
            self.cells.truncate(cols);
        } else {
            self.cells.resize(cols, Cell::blank(pen));
        }
    }

    pub fn clear(&mut self, pen: &Pen) {
        for cell in &mut self.cells {
            *cell = Cell::blank(pen);
        }
        self.wrapped = false;
        self.size_attr = LineSize::Normal;
        self.touch();
    }
}

#[derive(Clone, Debug)]
pub struct SavedCursor {
    pub x: usize,
    pub y: usize,
    pub pen: Pen,
    pub wrap_next: bool,
    pub origin_mode: bool,
    pub charsets: [Charset; 4],
    pub gl: usize,
    pub single_shift: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Screen {
    pub lines: Vec<Line>,
    pub cursor_x: usize,
    pub cursor_y: usize,
    pub pen: Pen,
    pub wrap_next: bool,
    pub scroll_top: usize,
    pub scroll_bottom: usize,
    /// DECSLRM horizontal margins: left inclusive, right exclusive.
    pub left_margin: usize,
    pub right_margin: usize,
    pub saved_cursor: Option<SavedCursor>,
    pub origin_mode: bool,
    pub charsets: [Charset; 4],
    pub gl: usize,
    pub single_shift: Option<usize>,
}

impl Screen {
    pub fn new(cols: usize, rows: usize, pen: &Pen) -> Self {
        Self {
            lines: (0..rows).map(|_| Line::new(cols, pen)).collect(),
            cursor_x: 0,
            cursor_y: 0,
            pen: *pen,
            wrap_next: false,
            scroll_top: 0,
            scroll_bottom: rows.saturating_sub(1),
            left_margin: 0,
            right_margin: cols,
            saved_cursor: None,
            origin_mode: false,
            charsets: [Charset::Ascii; 4],
            gl: 0,
            single_shift: None,
        }
    }

    pub fn cols(&self) -> usize {
        self.lines.first().map(|l| l.cells.len()).unwrap_or(0)
    }

    pub fn rows(&self) -> usize {
        self.lines.len()
    }

    pub fn resize(&mut self, cols: usize, rows: usize, pen: &Pen) {
        for line in &mut self.lines {
            line.resize(cols, pen);
        }
        if rows < self.lines.len() {
            self.lines.truncate(rows);
        } else {
            while self.lines.len() < rows {
                self.lines.push(Line::new(cols, pen));
            }
        }
        self.cursor_x = self.cursor_x.min(cols.saturating_sub(1));
        self.cursor_y = self.cursor_y.min(rows.saturating_sub(1));
        if let Some(saved) = &mut self.saved_cursor {
            saved.x = saved.x.min(cols.saturating_sub(1));
            saved.y = saved.y.min(rows.saturating_sub(1));
        }
        self.scroll_top = 0;
        self.scroll_bottom = rows.saturating_sub(1);
        self.left_margin = 0;
        self.right_margin = cols;
        self.wrap_next = false;
    }
}

/// Hard memory-budget cap used when the configured limit is `0` ("unlimited").
pub const UNLIMITED_SCROLLBACK_LINES: usize = 200_000;

pub struct Scrollback {
    pub lines: VecDeque<Line>,
    pub limit: usize,
}

impl Scrollback {
    pub fn effective_limit(limit: usize) -> usize {
        if limit == 0 {
            UNLIMITED_SCROLLBACK_LINES
        } else {
            limit
        }
    }

    pub fn new(limit: usize) -> Self {
        Self {
            lines: VecDeque::new(),
            limit: Self::effective_limit(limit),
        }
    }

    pub fn set_limit(&mut self, limit: usize) {
        self.limit = Self::effective_limit(limit);
        while self.lines.len() > self.limit {
            self.lines.pop_front();
        }
    }

    pub fn push(&mut self, mut line: Line) {
        // Trailing default blanks carry no information on hard-wrapped lines,
        // but soft-wrapped lines need every cell so reflow can re-join them.
        if !line.wrapped {
            let blank = Cell::default();
            let mut trimmed = false;
            while line.cells.last() == Some(&blank) {
                line.cells.pop();
                trimmed = true;
            }
            if trimmed {
                line.touch();
            }
        }
        self.lines.push_back(line);
        while self.lines.len() > self.limit {
            self.lines.pop_front();
        }
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

/// Result of reflowing the primary screen/history to a new grid width.
pub struct ReflowOutcome {
    /// New `scrolled_lines` counter for absolute row numbering.
    pub scrolled_lines: u64,
    /// Old absolute row -> new absolute row for every preserved line.
    pub row_map: std::collections::HashMap<u64, u64>,
    /// New primary-screen cursor as `(col, row)`.
    pub cursor: (usize, usize),
}

struct LogicalLine {
    cells: Vec<Cell>,
    rows: Vec<(u64, usize)>,
    size_attr: LineSize,
}

fn line_is_default_blank(line: &Line) -> bool {
    line.cells.iter().all(|c| {
        c.ch == ' '
            && c.extra.is_none()
            && c.bg == crate::color::Color::Default
            && c.width == 1
            && c.scale_meta.is_none()
    })
}

fn map_logical_offset(
    segments: &[(usize, usize, usize)],
    offset: usize,
    total: usize,
    new_cols: usize,
) -> (usize, usize) {
    if total == 0 {
        return (segments[0].2, 0);
    }
    let offset = offset.min(total);
    for &(start, count, global) in segments {
        let end = start + count;
        if offset >= start && offset < end {
            return (global, (offset - start).min(new_cols.saturating_sub(1)));
        }
    }
    let &(_, count, global) = segments.last().expect("logical line has a segment");
    let col = if count >= new_cols {
        new_cols - 1
    } else {
        count
    };
    (global, col.min(new_cols.saturating_sub(1)))
}

/// Join soft-wrapped physical lines, re-wrap them at `new_cols` and split the
/// result into `new_rows` visible rows plus scrollback. The visible viewport
/// stays bottom-anchored when there is more content than rows.
pub fn reflow_primary(
    scrollback: &mut Scrollback,
    screen: &mut Screen,
    scrolled_lines: u64,
    new_cols: usize,
    new_rows: usize,
    pen: &Pen,
) -> ReflowOutcome {
    let old_cursor_abs = scrolled_lines + screen.cursor_y as u64;
    let cursor_x = screen.cursor_x;
    let old_sb_len = scrollback.lines.len();
    let oldest = scrolled_lines.saturating_sub(old_sb_len as u64);

    let mut all: Vec<Line> = scrollback.lines.drain(..).collect();
    let primary_start = all.len();
    let primary_len = screen.lines.len();
    let cursor_primary_y = screen.cursor_y.min(primary_len.saturating_sub(1));
    all.append(&mut screen.lines);
    // Blank rows below the cursor are padding; dropping them first mirrors
    // xterm's shrink behavior (they are re-added at the bottom if rows allow).
    let min_len = primary_start + (cursor_primary_y + 1).min(primary_len);
    while all.len() > min_len && all.last().is_some_and(line_is_default_blank) {
        all.pop();
    }

    let mut logicals: Vec<LogicalLine> = Vec::new();
    let mut i = 0usize;
    while i < all.len() {
        let mut cells = Vec::new();
        let mut rows = Vec::new();
        let size_attr = all[i].size_attr;
        loop {
            let abs = oldest + i as u64;
            let line = &all[i];
            rows.push((abs, cells.len()));
            if !line.wrapped || i + 1 >= all.len() {
                let blank = Cell::default();
                let mut len = line.cells.len();
                while len > 0 && line.cells[len - 1] == blank {
                    len -= 1;
                }
                cells.extend_from_slice(&line.cells[..len]);
                i += 1;
                break;
            }
            cells.extend_from_slice(&line.cells);
            i += 1;
        }
        logicals.push(LogicalLine {
            cells,
            rows,
            size_attr,
        });
    }

    let mut rebuilt: Vec<Line> = Vec::new();
    let mut row_map = std::collections::HashMap::new();
    let mut cursor_new = (0usize, 0usize);
    let mut cursor_mapped = false;

    for logical in logicals {
        let total = logical.cells.len();
        let cursor_off = logical
            .rows
            .iter()
            .find(|(abs, _)| *abs == old_cursor_abs)
            .map(|(_, start)| start.saturating_add(cursor_x).min(total));
        let mut segments: Vec<(usize, usize, usize)> = Vec::new();
        if logical.cells.is_empty() {
            let global = rebuilt.len();
            let mut line = Line::new(new_cols, pen);
            line.size_attr = logical.size_attr;
            rebuilt.push(line);
            segments.push((0, 0, global));
        } else {
            let mut offset = 0usize;
            while offset < total {
                let global = rebuilt.len();
                let start_off = offset;
                let mut line = Line::new(new_cols, pen);
                let mut col = 0usize;
                while offset < total {
                    let cell = &logical.cells[offset];
                    if cell.is_spacer() {
                        if cell.scale_meta.is_some() {
                            // OSC 66 covered cells have width 0 but own a
                            // distinct grid column; keep them and their block
                            // metadata so following cells do not shift under
                            // the scaled text.
                            if col >= new_cols {
                                break;
                            }
                            let mut placed = cell.clone();
                            if let Some(meta) = placed.scale_meta.as_mut() {
                                meta.span_cols =
                                    meta.span_cols.min(new_cols.min(u16::MAX as usize) as u16);
                                meta.span_rows =
                                    meta.span_rows.min(new_rows.min(u8::MAX as usize) as u8);
                            }
                            placed.width = 0;
                            line.cells[col] = placed;
                            col += 1;
                            offset += 1;
                            continue;
                        }
                        offset += 1;
                        continue;
                    }
                    let wide = cell.width >= 2;
                    let has_spacer = logical
                        .cells
                        .get(offset + 1)
                        .is_some_and(|next| next.is_spacer() && next.scale_meta.is_none());
                    let mut w = if wide && new_cols >= 2 { 2 } else { 1 };
                    if col + w > new_cols {
                        if col == 0 {
                            w = 1;
                        } else {
                            break;
                        }
                    }
                    let mut placed = cell.clone();
                    placed.width = w as u8;
                    if let Some(meta) = placed.scale_meta.as_mut() {
                        if meta.is_origin {
                            let avail = new_cols.saturating_sub(col).max(1);
                            meta.span_cols = meta.span_cols.min(avail as u16);
                        } else {
                            meta.span_cols =
                                meta.span_cols.min(new_cols.min(u16::MAX as usize) as u16);
                        }
                        meta.span_rows = meta.span_rows.min(new_rows.min(u8::MAX as usize) as u8);
                    }
                    line.cells[col] = placed;
                    if w == 2 && col + 1 < new_cols {
                        let mut spacer = if has_spacer {
                            logical.cells[offset + 1].clone()
                        } else {
                            let mut s = Cell::from_pen(pen);
                            s.width = 0;
                            s
                        };
                        spacer.width = 0;
                        line.cells[col + 1] = spacer;
                    }
                    col += w;
                    offset += if wide && has_spacer { 2 } else { 1 };
                }
                line.wrapped = offset < total;
                line.size_attr = logical.size_attr;
                rebuilt.push(line);
                segments.push((start_off, offset - start_off, global));
            }
        }

        for &(abs, start) in &logical.rows {
            let (global, _) = map_logical_offset(&segments, start.min(total), total, new_cols);
            row_map.insert(abs, oldest + global as u64);
        }
        if let Some(off) = cursor_off {
            let (global, col) = map_logical_offset(&segments, off, total, new_cols);
            cursor_new = (col, global);
            cursor_mapped = true;
        }
    }

    while rebuilt.len() < new_rows {
        rebuilt.push(Line::new(new_cols, pen));
    }
    let split_at = rebuilt.len().saturating_sub(new_rows);
    let visible = rebuilt.split_off(split_at);
    for line in rebuilt {
        scrollback.push(line);
    }
    let new_scrolled = oldest + split_at as u64;
    let (new_col, global_row) = if cursor_mapped {
        cursor_new
    } else {
        (0, split_at)
    };
    screen.lines = visible;
    screen.cursor_x = new_col.min(new_cols - 1);
    screen.cursor_y = global_row.saturating_sub(split_at).min(new_rows - 1);
    screen.wrap_next = false;
    screen.scroll_top = 0;
    screen.scroll_bottom = new_rows - 1;
    if let Some(saved) = &mut screen.saved_cursor {
        saved.x = saved.x.min(new_cols - 1);
        saved.y = saved.y.min(new_rows - 1);
    }

    ReflowOutcome {
        scrolled_lines: new_scrolled,
        row_map,
        cursor: (screen.cursor_x, screen.cursor_y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Pen;

    #[test]
    fn line_generation_bumps_on_content_mutations_and_clones() {
        let pen = Pen::default();
        let mut line = Line::new(4, &pen);
        let g0 = line.generation();
        line.touch();
        let g1 = line.generation();
        assert_ne!(g0, g1);
        line.resize(6, &pen);
        let g2 = line.generation();
        assert_ne!(g1, g2);
        // Resizing to the same width is a no-op and keeps the generation.
        line.resize(6, &pen);
        assert_eq!(g2, line.generation());
        let clone = line.clone();
        assert_ne!(clone.generation(), g2);
        assert_eq!(clone.cells.len(), line.cells.len());
        line.clear(&pen);
        assert_ne!(line.generation(), g2);
    }

    #[test]
    fn scrollback_push_touches_only_when_trimming_blanks() {
        let pen = Pen::default();
        let mut scrollback = Scrollback::new(4);
        let mut line = Line::new(3, &pen);
        line.cells[2].ch = 'x';
        let generation = line.generation();
        scrollback.push(line);
        assert_eq!(scrollback.lines[0].generation(), generation);
        assert_eq!(scrollback.lines[0].cells.len(), 3);
        let mut trimmed = Line::new(3, &pen);
        trimmed.cells[0].ch = 'a';
        let before = trimmed.generation();
        scrollback.push(trimmed);
        let after = scrollback.lines[1].generation();
        assert_ne!(before, after);
        assert_eq!(scrollback.lines[1].cells.len(), 1);
    }
}
