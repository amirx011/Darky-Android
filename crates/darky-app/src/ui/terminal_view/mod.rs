use super::*;
use darky_render::ShapeTag;
use std::cell::Cell;
#[cfg(test)]
use unicode_width::UnicodeWidthStr;


#[inline]
fn mix_style(mut hash: u64, value: u64) -> u64 {
    hash ^= value;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash.rotate_left(13)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn terminal_base_style_generation(
    term: &Terminal,
    sel: Option<Selection>,
    sel_bg: darky_term::Rgb,
    sel_fg: darky_term::Rgb,
    font_px: f32,
    cell_h: f32,
    scale: f32,
    font_generation: u64,
) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    h = mix_style(h, term.palette_generation());
    h = mix_style(h, term.alt_active() as u64);
    h = mix_style(h, font_generation);
    h = mix_style(h, rgb_bits(sel_bg));
    h = mix_style(h, rgb_bits(sel_fg));
    h = mix_style(h, rgb_bits(term.theme_default_bg()));
    h = mix_style(h, rgb_bits(term.theme_default_fg()));
    h = mix_style(h, font_px.to_bits() as u64);
    h = mix_style(h, cell_h.to_bits() as u64);
    h = mix_style(h, scale.to_bits() as u64);
    if let Some(sel) = sel {
        h = mix_style(h, ((sel.anchor.0 as u64) << 32) | sel.anchor.1 as u64);
        h = mix_style(h, ((sel.head.0 as u64) << 32) | sel.head.1 as u64);
        h = mix_style(h, sel.mode as u64);
    }
    h
}

fn rgb_bits(rgb: darky_term::Rgb) -> u64 {
    rgb[0] as u64 | ((rgb[1] as u64) << 8) | ((rgb[2] as u64) << 16)
}

/// Row-scoped style key: cursor blink/move and per-row glyph metrics only
/// invalidate the row that actually changed, leaving the rest of the viewport
/// reused from the shaping cache.
#[allow(clippy::too_many_arguments)]
fn terminal_row_style_generation(
    base: u64,
    term: &Terminal,
    row: usize,
    glyph_px: f32,
    line_height: f32,
    advance: f32,
    cursor: (usize, usize),
    focused: bool,
    blink_on: bool,
    scroll: usize,
) -> u64 {
    let mut h = base;
    h = mix_style(h, glyph_px.to_bits() as u64);
    h = mix_style(h, line_height.to_bits() as u64);
    h = mix_style(h, advance.to_bits() as u64);
    if row == cursor.1 {
        h = mix_style(h, focused as u64);
        h = mix_style(h, blink_on as u64);
        h = mix_style(h, (scroll == 0) as u64);
        h = mix_style(h, term.cursor_visible as u64);
        h = mix_style(h, term.cursor_shape as u64);
        h = mix_style(h, cursor.0 as u64);
    }
    h
}

mod display;
mod graphics;
mod terminal;

/// Geometry of the scrollback thumb within its track. `scroll` is the
/// distance from the bottom, so zero places the thumb at the bottom edge.
pub(crate) fn scrollbar_thumb_rect(
    track: Rect,
    scroll: usize,
    max_scroll: usize,
    rows: usize,
    min_thumb: f32,
) -> Option<Rect> {
    if max_scroll == 0 || track.h <= 0.0 || track.w <= 0.0 {
        return None;
    }
    let visible = rows.max(1) as f32;
    let fraction = visible / (visible + max_scroll as f32);
    let thumb_h = (track.h * fraction).clamp(min_thumb.min(track.h), track.h);
    let progress = (scroll.min(max_scroll) as f32 / max_scroll as f32).clamp(0.0, 1.0);
    let y = track.y + (track.h - thumb_h) * (1.0 - progress);
    Some(Rect::new(track.x, y, track.w, thumb_h))
}

/// Visual state of the prompt gutter pill derived from OSC 133 marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PromptGutter {
    Running,
    Success,
    Failure,
}

/// Find the completion status for the prompt `A` mark at `index`.
pub(crate) fn prompt_gutter_state(marks: &[ShellMark], index: usize) -> PromptGutter {
    let Some(mark) = marks.get(index) else {
        return PromptGutter::Running;
    };
    let finished = marks
        .iter()
        .skip(index + 1)
        .find(|m| m.kind == 'D' && m.abs_row >= mark.abs_row);
    match finished {
        None => PromptGutter::Running,
        Some(d) if !matches!(d.exit_code, Some(code) if code != 0) => PromptGutter::Success,
        Some(_) => PromptGutter::Failure,
    }
}

pub(crate) fn prompt_gutter_color(kind: PromptGutter, accent: [u8; 3]) -> [f32; 4] {
    match kind {
        PromptGutter::Success => col([74, 222, 128], 0.95),
        PromptGutter::Failure => col([248, 113, 113], 0.95),
        PromptGutter::Running => col(accent, 0.95),
    }
}

/// Draw the exit-code gutter pills in the left padding next to each OSC 133
/// `A` prompt currently in view.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_prompt_gutter(
    builder: &mut FrameBuilder<'_>,
    term: &Terminal,
    oy: f32,
    term_rect: Rect,
    rows: usize,
    cell_h: f32,
    pad: f32,
    top_i64: i64,
    clip: Rect,
) {
    // Shell prompt markers belong to the primary screen. Alternate-screen
    // fullscreen apps (opencode, vim, less) reuse the same rows for their own
    // UI, so drawing gutter pills there appears as stray vertical bars.
    if term.is_alt_screen() {
        return;
    }
    let marks = term.shell_marks();
    if marks.is_empty() {
        return;
    }
    let s = builder.s();
    let pill_w = (3.0 * s).max(1.0);
    // The pills live entirely in the left padding. With zero (or too little)
    // padding there is no room for them without covering terminal column 0.
    if pad < pill_w {
        return;
    }
    let gutter_x = term_rect.x + (pad - pill_w) * 0.5;
    // Leave a little extra vertical breathing room between consecutive pills.
    let pill_h = (cell_h - 5.5 * s).max(2.0);
    for (index, mark) in marks.iter().enumerate() {
        if mark.kind != 'A' {
            continue;
        }
        let view_row = mark.abs_row as i64 - top_i64;
        if view_row < 0 || view_row >= rows as i64 {
            continue;
        }
        let row_y = oy + view_row as f32 * cell_h;
        if row_y + cell_h < clip.y || row_y > clip.bottom() {
            continue;
        }
        let kind = prompt_gutter_state(marks, index);
        let color = prompt_gutter_color(kind, builder.colors.accent);
        let pill_y = row_y + (cell_h - pill_h) * 0.5;
        builder.rounded(gutter_x, pill_y, pill_w, pill_h, pill_w * 0.5, color);
    }
}

/// How a terminal run is shaped. ASCII cells are monospace and can share one
/// buffer; other glyphs are pinned to the cells they own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunKind {
    Ascii,
    Cell,
    Rtl,
}

pub(crate) struct TermRun {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) kind: RunKind,
    pub(crate) spans: Vec<TextSpan>,
}

/// Display columns reserved for the IME preedit string starting at
/// `cursor_col`, clamped to the remaining row width.
#[cfg(test)]
pub(crate) fn preedit_columns(preedit: &str, cursor_col: usize, cols: usize) -> usize {
    if preedit.is_empty() {
        return 0;
    }
    let avail = cols.saturating_sub(cursor_col).max(1);
    UnicodeWidthStr::width(preedit).max(1).min(avail)
}

pub(crate) fn block_cursor_cell(
    focused: bool,
    scroll: usize,
    cursor_visible: bool,
    row: usize,
    col: usize,
    cursor: (usize, usize),
    shape: CursorShape,
) -> bool {
    focused
        && scroll == 0
        && cursor_visible
        && row == cursor.1
        && col == cursor.0
        && matches!(shape, CursorShape::Block)
}
