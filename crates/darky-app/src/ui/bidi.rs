//! Per-row visual BiDi layout for the terminal grid.
//!
//! Terminal cells are stored in logical order. This module keeps the grid's
//! left-to-right layout intact (so prompts and command lines never move) while
//! reordering each right-to-left phrase inside its own run of cells. Every row
//! exposes both directions of the logical/visual column mapping so rendering,
//! cursor placement, selection highlights and pointer hit-testing agree.

use darky_term::{Cell, Pen, UnderlineStyle};
use std::collections::HashMap;
use std::sync::Arc;
use unicode_bidi::{bidi_class, BidiClass, BidiInfo, Level};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Default number of terminal rows kept in the per-row BiDi layout cache.
/// Covers a typical viewport plus scrollback/tab context without growing
/// without bound.
pub(crate) const ROW_LAYOUT_CACHE_CAPACITY: usize = 256;

/// Stable identity of one row's BiDi inputs. Line generations are globally
/// unique and bump on every content mutation, so unchanged rows (including
/// scrollback rows that merely move on screen) reuse their layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RowLayoutKey {
    pub(crate) line_generation: u64,
    pub(crate) cols: usize,
}

impl RowLayoutKey {
    pub(crate) fn new(line_generation: u64, cols: usize) -> Self {
        Self {
            line_generation,
            cols,
        }
    }
}

struct CachedRowLayout {
    layout: Arc<RowLayout>,
    last_used: u64,
}

/// Small LRU cache of computed row layouts owned by the persistent UI state.
/// Keeping the cache outside the per-frame builder avoids recomputing BiDi
/// analysis and visual maps for every visible row on every frame.
pub(crate) struct RowLayoutCache {
    entries: HashMap<RowLayoutKey, CachedRowLayout>,
    tick: u64,
    capacity: usize,
    #[cfg(test)]
    hits: u64,
    #[cfg(test)]
    misses: u64,
}

impl Default for RowLayoutCache {
    fn default() -> Self {
        Self::with_capacity(ROW_LAYOUT_CACHE_CAPACITY)
    }
}

impl RowLayoutCache {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            tick: 0,
            capacity,
            #[cfg(test)]
            hits: 0,
            #[cfg(test)]
            misses: 0,
        }
    }

    /// Look up or compute the layout for a terminal row. Returns a shared
    /// handle so the caller can keep using it while borrowing other UI state.
    pub(crate) fn layout(
        &mut self,
        key: RowLayoutKey,
        cells: &[Cell],
        cols: usize,
    ) -> Arc<RowLayout> {
        debug_assert_eq!(key.cols, cols);
        self.tick = self.tick.wrapping_add(1);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = self.tick;
            let layout = Arc::clone(&entry.layout);
            #[cfg(test)]
            {
                self.hits = self.hits.saturating_add(1);
            }
            return layout;
        }
        #[cfg(test)]
        {
            self.misses = self.misses.saturating_add(1);
        }
        let layout = Arc::new(RowLayout::new(cells, cols));
        if self.capacity > 0 {
            if self.entries.len() >= self.capacity {
                if let Some(oldest) = self
                    .entries
                    .iter()
                    .min_by_key(|(_, entry)| entry.last_used)
                    .map(|(key, _)| *key)
                {
                    self.entries.remove(&oldest);
                }
            }
            self.entries.insert(
                key,
                CachedRowLayout {
                    layout: Arc::clone(&layout),
                    last_used: self.tick,
                },
            );
        }
        layout
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(crate) fn hits(&self) -> u64 {
        self.hits
    }

    #[cfg(test)]
    pub(crate) fn misses(&self) -> u64 {
        self.misses
    }
}

/// Logical/visual column mapping for one visible row. Empty vectors mean the
/// row is pure LTR and maps to itself.
#[derive(Clone, Debug, Default)]
pub(crate) struct RowMap {
    pub(crate) logical_to_visual: Vec<usize>,
    pub(crate) visual_to_logical: Vec<usize>,
}

impl RowMap {
    pub(crate) fn from_layout(layout: &RowLayout) -> Self {
        if layout.has_rtl {
            Self {
                logical_to_visual: layout.logical_to_visual.clone(),
                visual_to_logical: layout.visual_to_logical.clone(),
            }
        } else {
            Self::default()
        }
    }

    pub(crate) fn logical_to_visual(&self, col: usize) -> usize {
        self.logical_to_visual.get(col).copied().unwrap_or(col)
    }

    pub(crate) fn visual_to_logical(&self, col: usize) -> usize {
        self.visual_to_logical.get(col).copied().unwrap_or(col)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Phrase {
    pub(crate) logical_start: usize,
    pub(crate) logical_end: usize,
    pub(crate) visual_start: usize,
    pub(crate) visual_end: usize,
}

/// Computed BiDi layout for one terminal row.
#[derive(Clone, Debug)]
pub(crate) struct RowLayout {
    pub(crate) has_rtl: bool,
    pub(crate) logical_to_visual: Vec<usize>,
    pub(crate) visual_to_logical: Vec<usize>,
    cell_widths: Vec<usize>,
    phrases: Vec<Phrase>,
}

struct Unit {
    logical: usize,
    width: usize,
    text: String,
    base: char,
}

impl RowLayout {
    pub(crate) fn new(cells: &[Cell], cols: usize) -> Self {
        let mut cell_widths = vec![1usize; cols];
        for (col, width) in cell_widths.iter_mut().enumerate() {
            if let Some(cell) = cells.get(col) {
                if cell.is_spacer() {
                    *width = 0;
                } else if cell.width >= 2 {
                    *width = 2;
                }
            }
        }
        let has_rtl_letter = cells.iter().take(cols).any(|cell| {
            !cell.is_spacer()
                && (is_rtl_letter(cell.ch)
                    || cell
                        .extra
                        .as_deref()
                        .is_some_and(|extra| extra.chars().any(is_rtl_letter)))
        });
        if !has_rtl_letter {
            return Self {
                has_rtl: false,
                logical_to_visual: Vec::new(),
                visual_to_logical: Vec::new(),
                cell_widths,
                phrases: Vec::new(),
            };
        }
        let mut logical_to_visual: Vec<usize> = (0..cols).collect();
        let mut visual_to_logical: Vec<usize> = (0..cols).collect();
        let mut units: Vec<Unit> = Vec::new();
        for (col, cell_width) in cell_widths.iter_mut().enumerate().take(cols) {
            let Some(cell) = cells.get(col) else {
                break;
            };
            let width = if cell.is_spacer() {
                continue;
            } else if cell.width >= 2 {
                2
            } else {
                1
            };
            *cell_width = width;
            let mut text = String::new();
            text.push(cell.ch);
            if let Some(extra) = &cell.extra {
                text.push_str(extra);
            }
            units.push(Unit {
                logical: col,
                width,
                text,
                base: cell.ch,
            });
        }

        let phrase_ranges = detect_phrases(&units);
        let mut phrases = Vec::with_capacity(phrase_ranges.len());
        for (start_unit, end_unit) in phrase_ranges {
            let logical_start = units[start_unit].logical;
            let logical_end = (units[end_unit - 1].logical + units[end_unit - 1].width).min(cols);
            let visual_start = logical_start;
            let visual_end = logical_end;

            let mut analysis = String::new();
            let mut unit_char_offsets = Vec::with_capacity(end_unit - start_unit);
            for unit in &units[start_unit..end_unit] {
                unit_char_offsets.push(analysis.chars().count());
                analysis.push_str(&unit.text);
            }
            let info = BidiInfo::new(&analysis, Some(Level::rtl()));
            let mut levels = vec![Level::rtl(); end_unit - start_unit];
            if let Some(para) = info.paragraphs.first() {
                let char_levels = info.reordered_levels_per_char(para, para.range.clone());
                for (slot, offset) in unit_char_offsets.iter().copied().enumerate() {
                    levels[slot] = char_levels.get(offset).copied().unwrap_or(Level::rtl());
                }
            }
            let order = BidiInfo::reorder_visual(&levels);
            let mut visual_col = visual_start;
            for index in order {
                let unit = &units[start_unit + index];
                let target = visual_col;
                logical_to_visual[unit.logical] = target;
                visual_to_logical[target] = unit.logical;
                if unit.width >= 2 {
                    let spacer = unit.logical + 1;
                    if spacer < cols {
                        logical_to_visual[spacer] = target + 1;
                    }
                    if target + 1 < cols {
                        visual_to_logical[target + 1] = spacer.min(cols.saturating_sub(1));
                    }
                }
                visual_col += unit.width;
            }
            phrases.push(Phrase {
                logical_start,
                logical_end,
                visual_start,
                visual_end,
            });
        }
        let has_rtl = !phrases.is_empty();
        Self {
            has_rtl,
            logical_to_visual,
            visual_to_logical,
            cell_widths,
            phrases,
        }
    }

    pub(crate) fn logical_to_visual(&self, col: usize) -> usize {
        self.logical_to_visual.get(col).copied().unwrap_or(col)
    }

    pub(crate) fn phrase_at(&self, logical_col: usize) -> Option<Phrase> {
        self.phrases.iter().copied().find(|phrase| {
            logical_col >= phrase.logical_start && logical_col < phrase.logical_end
        })
    }

    /// Map a logical cursor boundary to the visual cell where the block/bar
    /// cursor should be painted. In an RTL phrase the insertion boundary at
    /// the logical end is the left edge of the phrase; mid-phrase boundaries
    /// sit to the left edge of the cell holding the preceding logical glyph.
    pub(crate) fn cursor_visual(&self, cursor_col: usize, cols: usize) -> (usize, usize) {
        if cols == 0 {
            return (0, 1);
        }
        let cursor_col = cursor_col.min(cols);
        let target = self.cursor_target_logical(cursor_col, cols);
        let width = self.cell_widths.get(target).copied().unwrap_or(1).max(1);
        if let Some(phrase) = self.phrases.iter().find(|phrase| {
            cursor_col >= phrase.logical_start && cursor_col <= phrase.logical_end
        }) {
            if cursor_col == phrase.logical_start {
                return (phrase.visual_end, width);
            }
            return (self.logical_to_visual(cursor_col - 1), width);
        }
        (self.logical_to_visual(target), width)
    }

    /// The logical cell visually under the cursor target. For an RTL phrase
    /// this is the glyph immediately to the right of the insertion boundary.
    pub(crate) fn cursor_target_logical(&self, cursor_col: usize, cols: usize) -> usize {
        if cols == 0 {
            return 0;
        }
        let cursor_col = cursor_col.min(cols);
        for phrase in &self.phrases {
            if cursor_col >= phrase.logical_start && cursor_col <= phrase.logical_end {
                return if cursor_col > phrase.logical_start {
                    cursor_col - 1
                } else {
                    phrase.logical_start
                };
            }
        }
        cursor_col.min(cols - 1)
    }
}

fn is_rtl_letter(ch: char) -> bool {
    matches!(bidi_class(ch), BidiClass::R | BidiClass::AL)
}

fn is_digit(ch: char) -> bool {
    ch.is_ascii_digit()
        || matches!(ch as u32,
            0x0660..=0x0669 | 0x06F0..=0x06F9 | 0x0966..=0x096F)
}

fn is_bracket(ch: char) -> bool {
    matches!(ch, '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>')
}

fn is_phrase_neutral(ch: char) -> bool {
    ch.is_whitespace()
        || is_digit(ch)
        || is_bracket(ch)
        || ch.is_ascii_punctuation()
        || matches!(ch as u32,
            0x060C | 0x061B | 0x061F | 0x066A..=0x066D | 0x06D4
            | 0x200C..=0x200F | 0x202A..=0x202E | 0x2066..=0x2069
            | 0x0300..=0x036F | 0xFE00..=0xFE0F)
}

/// Return unit-index ranges for right-to-left phrases. A phrase starts at an
/// RTL letter and absorbs connected digits, punctuation and spaces, stopping
/// before a strong LTR letter, bracket, symbol or wide/special cell. Leading
/// neutral cells (prompt glyphs, colons) are never pulled into the phrase.
fn detect_phrases(units: &[Unit]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut index = 0usize;
    while index < units.len() {
        let unit = &units[index];
        if !is_rtl_letter(unit.base) {
            index += 1;
            continue;
        }
        let start = index;
        let mut last_content = index;
        let mut probe = index + 1;
        while probe < units.len() {
            let next = &units[probe];
            if is_rtl_letter(next.base) {
                last_content = probe;
                probe += 1;
                continue;
            }
            if is_bracket(next.base)
                || next.base == '\u{10EEEE}'
                || (next.base.is_alphabetic() && !is_rtl_letter(next.base))
                || (!next.base.is_ascii() && !is_phrase_neutral(next.base))
            {
                break;
            }
            if !next.base.is_whitespace() {
                last_content = probe;
            }
            probe += 1;
        }
        let end = last_content + 1;
        ranges.push((start, end));
        index = end;
    }
    ranges
}

/// One visible row worth of a wrapped IME preedit/pending overlay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OverlaySegment {
    pub(crate) row: usize,
    pub(crate) start_col: usize,
    pub(crate) text: String,
}

/// Precomputed wrapped overlay placement. `cursor_row`/`cursor_col` describe
/// the insertion point after the overlay text; `cursor_col` may equal `cols`
/// when the text ends exactly at the right edge (terminal pending wrap).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OverlayPlan {
    pub(crate) segments: Vec<OverlaySegment>,
    pub(crate) cursor_row: usize,
    pub(crate) cursor_col: usize,
}

impl OverlayPlan {
    pub(crate) fn segment(&self, row: usize) -> Option<&OverlaySegment> {
        self.segments.iter().find(|segment| segment.row == row)
    }
}

/// Split IME overlay text into terminal rows using the same wrapping rules as
/// `Terminal::print_char`: a glyph that does not fit wraps before being drawn,
/// wide glyphs consume two cells (or one in a one-column terminal), and
/// combining marks attach to the previous grapheme.
pub(crate) fn plan_overlay(
    cursor_row: usize,
    cursor_col: usize,
    wrap_pending: bool,
    text: &str,
    cols: usize,
    rows: usize,
) -> OverlayPlan {
    if cols == 0 {
        return OverlayPlan {
            segments: Vec::new(),
            cursor_row,
            cursor_col: 0,
        };
    }
    let mut row = cursor_row;
    let mut col = if wrap_pending {
        cols
    } else {
        cursor_col.min(cols)
    };
    if col >= cols {
        row += 1;
        col = 0;
    }
    let mut segments: Vec<OverlaySegment> = Vec::new();
    let mut cursor_row = row;
    let mut cursor_col = col;
    for grapheme in text.graphemes(true) {
        let raw_width = UnicodeWidthStr::width(grapheme);
        if raw_width == 0 {
            if let Some(segment) = segments.last_mut() {
                if segment.row == row && !segment.text.is_empty() {
                    segment.text.push_str(grapheme);
                }
            }
            continue;
        }
        let width = if cols < 2 { 1 } else { raw_width.min(2) };
        if col + width > cols {
            row += 1;
            col = 0;
        }
        if row < rows {
            if segments.last().is_none_or(|segment| segment.row != row) {
                segments.push(OverlaySegment {
                    row,
                    start_col: col,
                    text: String::new(),
                });
            }
            if let Some(segment) = segments.last_mut() {
                if segment.row == row {
                    segment.text.push_str(grapheme);
                }
            }
        }
        col += width;
        cursor_row = row;
        cursor_col = col;
    }
    OverlayPlan {
        segments,
        cursor_row,
        cursor_col,
    }
}

/// Build synthetic cells for IME preedit/pending text inserted at `cursor_col`.
/// The returned vector starts as a copy of `cells` with the composed glyphs
/// overwriting the cells they cover, matching the grid terminal echo will
/// produce so the committed text lands in exactly the same visual cells.
pub(crate) fn overlay_cells(
    cells: &[Cell],
    cols: usize,
    cursor_col: usize,
    text: &str,
    pen: &Pen,
    underline: bool,
) -> (Vec<Cell>, usize) {
    let mut out = vec![Cell::blank(pen); cols];
    for (slot, cell) in out.iter_mut().enumerate() {
        if let Some(existing) = cells.get(slot) {
            *cell = existing.clone();
        }
    }
    let mut col = cursor_col.min(cols);
    let start_col = col;
    for grapheme in text.graphemes(true) {
        if col >= cols {
            break;
        }
        let width = UnicodeWidthStr::width(grapheme);
        if width == 0 {
            if col > 0 {
                for ch in grapheme.chars() {
                    out[col - 1].append_extra(ch);
                }
            }
            continue;
        }
        if width == 2 && col + 1 >= cols {
            break;
        }
        let mut chars = grapheme.chars();
        let Some(base) = chars.next() else {
            continue;
        };
        let extra: String = chars.collect();
        let mut cell = Cell::blank(pen);
        cell.ch = base;
        cell.width = if width >= 2 { 2 } else { 1 };
        if !extra.is_empty() {
            cell.extra = Some(extra.into_boxed_str());
        }
        if underline {
            cell.attrs.underline = UnderlineStyle::Single;
        }
        out[col] = cell;
        col += 1;
        if width >= 2 {
            let mut spacer = Cell::blank(pen);
            spacer.width = 0;
            out[col] = spacer;
            col += 1;
        }
    }
    (out, col - start_col)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells_from(text: &str, cols: usize) -> Vec<Cell> {
        let pen = Pen::default();
        let mut cells = vec![Cell::blank(&pen); cols];
        let mut col = 0usize;
        for grapheme in text.graphemes(true) {
            if col >= cols {
                break;
            }
            let width = UnicodeWidthStr::width(grapheme);
            if width == 0 {
                if col > 0 {
                    for ch in grapheme.chars() {
                        cells[col - 1].append_extra(ch);
                    }
                }
                continue;
            }
            let mut chars = grapheme.chars();
            if let Some(base) = chars.next() {
                cells[col].ch = base;
                let extra: String = chars.collect();
                if !extra.is_empty() {
                    cells[col].extra = Some(extra.into_boxed_str());
                }
                cells[col].width = if width >= 2 { 2 } else { 1 };
                if width >= 2 && col + 1 < cols {
                    cells[col + 1].width = 0;
                    cells[col + 1].ch = ' ';
                    col += 1;
                }
                col += 1;
            }
        }
        cells
    }

    fn visual_text(layout: &RowLayout, cells: &[Cell], cols: usize) -> String {
        let mut out = String::new();
        for vcol in 0..cols {
            let lcol = layout.visual_to_logical.get(vcol).copied().unwrap_or(vcol);
            let cell = &cells[lcol];
            if cell.is_spacer() {
                continue;
            }
            out.push(cell.ch);
        }
        out.trim_end().to_string()
    }

    #[test]
    fn prompt_stays_left_and_rtl_phrase_reverses_in_place() {
        let cells = cells_from("› سلام", 12);
        let layout = RowLayout::new(&cells, 12);
        assert!(layout.has_rtl);
        assert_eq!(layout.logical_to_visual(0), 0);
        assert_eq!(layout.logical_to_visual(1), 1);
        assert_eq!(visual_text(&layout, &cells, 12), "› مالس");
    }

    #[test]
    fn video_phrase_with_preedit_keeps_prompt_and_layout_stable() {
        let phrase = cells_from("› من اینجا چیزی", 30);
        let layout = RowLayout::new(&phrase, 30);
        assert_eq!(layout.logical_to_visual(0), 0);
        assert_eq!(layout.logical_to_visual(1), 1);
        assert_eq!(visual_text(&layout, &phrase, 30), "› یزیچ اجنیا نم");

        let pen = Pen::default();
        let (composed, width) = overlay_cells(&phrase, 30, 15, "نوشتگ", &pen, true);
        assert_eq!(width, 5);
        let composed_layout = RowLayout::new(&composed, 30);
        assert_eq!(composed_layout.logical_to_visual(0), 0);
        assert_eq!(
            visual_text(&composed_layout, &composed, 30),
            "› گتشونیزیچ اجنیا نم"
        );
        // Cursor after the composed word sits at the left edge of the RTL
        // phrase, not at the logical end on the far right of the screen.
        let (cursor_visual, _) = composed_layout.cursor_visual(20, 30);
        assert_eq!(cursor_visual, composed_layout.logical_to_visual(19));
        assert_eq!(cursor_visual, 2);
    }

    #[test]
    fn ltr_prefix_punctuation_and_brackets_stay_outside_rtl_phrase() {
        let cells = cells_from("persian truecolor: سلام دنیا خوش", 40);
        let layout = RowLayout::new(&cells, 40);
        let visual = visual_text(&layout, &cells, 40);
        assert!(visual.starts_with("persian truecolor: "), "{visual}");
        assert!(visual.ends_with("شوخ ایند مالس"), "{visual}");

        let wrapped = cells_from("(سلام)", 10);
        let layout = RowLayout::new(&wrapped, 10);
        assert_eq!(visual_text(&layout, &wrapped, 10), "(مالس)");

        let ascii = cells_from("plain text", 12);
        let layout = RowLayout::new(&ascii, 12);
        assert!(!layout.has_rtl);
    }

    #[test]
    fn digits_and_trailing_punctuation_order_naturally_inside_rtl_phrase() {
        let cells = cells_from("سلام دنیا 1404!", 30);
        let layout = RowLayout::new(&cells, 30);
        assert!(layout.has_rtl);
        assert_eq!(visual_text(&layout, &cells, 30), "!1404 ایند مالس");
    }

    #[test]
    fn cursor_boundaries_map_to_visual_edges() {
        // "› سلام": logical phrase cols 2..=5 reversed to visual cols 2..=5.
        let cells = cells_from("› سلام", 10);
        let layout = RowLayout::new(&cells, 10);
        // End of phrase is the left edge of the phrase.
        assert_eq!(layout.cursor_visual(6, 10).0, 2);
        assert_eq!(layout.cursor_target_logical(6, 10), 5);
        // Mid-phrase boundary sits left of the preceding logical glyph.
        assert_eq!(layout.cursor_visual(4, 10).0, layout.logical_to_visual(3));
        assert_eq!(layout.cursor_target_logical(4, 10), 3);
        // Start of phrase sits at its right edge.
        assert_eq!(layout.cursor_visual(2, 10).0, 6);
        assert_eq!(layout.cursor_target_logical(2, 10), 2);
        // Text after the phrase maps normally.
        assert_eq!(layout.cursor_visual(7, 10).0, 7);
    }

    #[test]
    fn visual_and_logical_maps_are_inverse() {
        let cells = cells_from("› سلام 1404 دنیا", 25);
        let layout = RowLayout::new(&cells, 25);
        for col in 0..25 {
            let visual = layout.logical_to_visual(col);
            let logical = layout.visual_to_logical[visual];
            assert_eq!(logical, col, "col {col} visual {visual}");
        }
    }

    #[test]
    fn wide_cells_and_spacers_keep_their_cells_together() {
        let cells = cells_from("› سلام 界", 16);
        let layout = RowLayout::new(&cells, 16);
        assert!(layout.has_rtl);
        let head = cells.iter().position(|c| c.ch == '界').unwrap();
        let visual = layout.logical_to_visual(head);
        assert_eq!(layout.visual_to_logical[visual], head);
        assert_eq!(layout.visual_to_logical[visual + 1], head + 1);
    }

    #[test]
    fn overlay_plan_wraps_at_column_edge_like_terminal_echo() {
        // 52-column terminal, cursor at col 50: two glyphs fill the row and
        // the next 9 wrap to the following row. Cursor ends on row 1 at col 9.
        let plan = plan_overlay(3, 50, false, "github.com/", 52, 24);
        assert_eq!(
            plan.segments,
            vec![
                OverlaySegment {
                    row: 3,
                    start_col: 50,
                    text: "gi".to_string(),
                },
                OverlaySegment {
                    row: 4,
                    start_col: 0,
                    text: "thub.com/".to_string(),
                },
            ]
        );
        assert_eq!((plan.cursor_row, plan.cursor_col), (4, 9));

        // Ending exactly at the right edge keeps the pending-wrap cursor on
        // the same row at the column boundary (visual cursor on last cell).
        let exact = plan_overlay(0, 50, false, "ab", 52, 24);
        assert_eq!(
            exact.segments,
            vec![OverlaySegment {
                row: 0,
                start_col: 50,
                text: "ab".to_string(),
            }]
        );
        assert_eq!((exact.cursor_row, exact.cursor_col), (0, 52));
        let cells = cells_from("", 52);
        let layout = RowLayout::new(&cells, 52);
        assert_eq!(layout.cursor_visual(exact.cursor_col, 52).0, 51);
    }

    #[test]
    fn overlay_plan_respects_pending_wrap_and_wide_glyphs() {
        // Base cursor is parked at the last cell with wrap_next set; the first
        // overlay glyph starts on the next row instead of overwriting col 51.
        let pending = plan_overlay(1, 51, true, "github", 52, 24);
        assert_eq!(
            pending.segments,
            vec![OverlaySegment {
                row: 2,
                start_col: 0,
                text: "github".to_string(),
            }]
        );
        assert_eq!((pending.cursor_row, pending.cursor_col), (2, 6));

        // A wide glyph that would only half-fit wraps to the next row intact.
        let wide = plan_overlay(0, 50, false, "a界b", 52, 24);
        assert_eq!(
            wide.segments,
            vec![
                OverlaySegment {
                    row: 0,
                    start_col: 50,
                    text: "a".to_string(),
                },
                OverlaySegment {
                    row: 1,
                    start_col: 0,
                    text: "界b".to_string(),
                },
            ]
        );
        assert_eq!((wide.cursor_row, wide.cursor_col), (1, 3));

        // Combining marks stay attached to the preceding grapheme.
        let combining = plan_overlay(0, 10, false, "e\u{0301}x", 20, 4);
        assert_eq!(
            combining.segments,
            vec![OverlaySegment {
                row: 0,
                start_col: 10,
                text: "e\u{0301}x".to_string(),
            }]
        );
        assert_eq!((combining.cursor_row, combining.cursor_col), (0, 12));
    }

    #[test]
    fn wrapped_overlay_keeps_rtl_cursor_at_visual_end() {
        // First row fills up at col 10; the Persian word wraps to row 1 col 0.
        let plan = plan_overlay(0, 6, false, "abcdسلام", 10, 6);
        assert_eq!(
            plan.segments,
            vec![
                OverlaySegment {
                    row: 0,
                    start_col: 6,
                    text: "abcd".to_string(),
                },
                OverlaySegment {
                    row: 1,
                    start_col: 0,
                    text: "سلام".to_string(),
                },
            ]
        );
        assert_eq!((plan.cursor_row, plan.cursor_col), (1, 4));
        let pen = Pen::default();
        let row_cells = cells_from("", 10);
        let second = &plan.segments[1];
        let (composed, _) = overlay_cells(
            &row_cells,
            10,
            second.start_col,
            &second.text,
            &pen,
            true,
        );
        let layout = RowLayout::new(&composed, 10);
        // RTL phrase spans logical cols 0..4, so its logical end sits at the
        // left edge (visual col 0) rather than the far right of the row.
        assert_eq!(layout.cursor_visual(plan.cursor_col, 10).0, 0);
    }

    #[test]
    fn row_layout_cache_reuses_unchanged_rows_and_invalidates_on_inputs() {
        let cells = cells_from("› سلام 1404", 16);
        let mut cache = RowLayoutCache::with_capacity(2);
        let key = RowLayoutKey::new(7, 16);
        let first = cache.layout(key, &cells, 16);
        let second = cache.layout(key, &cells, 16);
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(cache.hits(), 1);
        assert_eq!(cache.misses(), 1);
        assert!(first.has_rtl);
        assert_eq!(visual_text(&first, &cells, 16), "› 1404 مالس");

        // A resize changes the column count, so it must compute a new layout.
        let resized = cache.layout(RowLayoutKey::new(7, 12), &cells, 12);
        assert!(!Arc::ptr_eq(&first, &resized));
        assert_eq!(cache.misses(), 2);
        assert_eq!(cache.len(), 2);

        // A line mutation bumps its generation and invalidates the old entry.
        let changed = RowLayoutKey::new(8, 16);
        let mutated = cache.layout(changed, &cells, 16);
        assert!(!Arc::ptr_eq(&first, &mutated));
        assert_eq!(cache.len(), 2);
        // The least-recently-used entry was evicted while the fresh one stays.
        let hit = cache.layout(changed, &cells, 16);
        assert!(Arc::ptr_eq(&hit, &mutated));
        assert_eq!(cache.hits(), 2);
    }

    #[test]
    fn row_layout_cache_can_be_disabled_without_touching_cells() {
        let cells = cells_from("plain", 8);
        let mut cache = RowLayoutCache::with_capacity(0);
        let layout = cache.layout(RowLayoutKey::new(1, 8), &cells, 8);
        assert!(!layout.has_rtl);
        assert_eq!(cache.len(), 0);
    }
}
