//! Scene construction for the native Darky UI and terminal viewport.

use crate::i18n::{fmt_px, fmt_ratio, messages, theme_label, Lang};
use crate::icons::{
    ICON_FLAG_CLOSE, ICON_FLAG_MAX, ICON_FLAG_MIN, ICON_FLAG_RESTORE, LOGO_SMALL_ID,
    WIN_CLOSE_HOVER_ID, WIN_CLOSE_ID, WIN_MAX_HOVER_ID, WIN_MAX_ID, WIN_MIN_HOVER_ID, WIN_MIN_ID,
    WIN_RESTORE_HOVER_ID, WIN_RESTORE_ID,
};
use crate::integrations::palette_short;
use crate::{
    cell_in_selection, Selection, SelectionMode, TabInfo, LIST_OVERLAY_ROW_HEIGHT,
    PALETTE_ROW_HEIGHT, TAB_LIST_ROW_HEIGHT,
};
use darky_render::theme::{theme_for_color, COLOR_THEMES, MODES, STARSHIP_THEMES};
use darky_render::{
    hex_to_rgb, procedural_glyph, rgba, undercurl_pattern, Config, FontFamily, ImageDraw,
    PresetFile, ProceduralKind, Quad, Renderer, Scene, TextItem, TextSpan, ThemeDef,
};
use darky_term::{
    decode_placeholder_cell_in_run, Color, CursorShape, LineSize, PlaceholderCell, PlaceholderInfo,
    Placement, ShellMark, Terminal,
};
use std::collections::HashMap;
use unicode_bidi::{BidiClass, BidiInfo};
use unicode_segmentation::UnicodeSegmentation;

mod layout;
mod overlays;
mod settings;
mod terminal_view;
mod toolbar;

pub(crate) use layout::*;
pub(crate) use overlays::*;
#[cfg(test)]
pub(crate) use terminal_view::*;

pub struct FrameBuilder<'a> {
    pub renderer: Option<&'a mut Renderer>,
    pub scene: &'a mut Scene,
    pub measure: &'a mut MeasureCache,
    pub layout: Layout,
    pub lang: Lang,
    pub config: &'a Config,
    pub presets: &'a PresetFile,
    pub theme: &'a ThemeDef,
    pub ui: &'a mut UiState,
    pub keybar: &'a crate::KeybarLayout,
    pub tabs: &'a [TabInfo<'a>],
    pub active: usize,
    pub panes: &'a [PaneView<'a>],
    pub blink_on: bool,
    pub overlays: FrameOverlays<'a>,
    pub(crate) colors: Colors,
    pub(crate) new_hits: Vec<HitBox>,
    pub(crate) quad_clip: Option<Rect>,
    pub(crate) ui_layer: bool,
    /// When true, quads/text go to the top-most overlay pass so dropdowns and
    /// modals cover the UI text painted underneath them.
    pub(crate) overlay_layer: bool,
}

impl<'a> FrameBuilder<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        renderer: &'a mut Renderer,
        scene: &'a mut Scene,
        measure: &'a mut MeasureCache,
        layout: Layout,
        lang: Lang,
        config: &'a Config,
        presets: &'a PresetFile,
        theme: &'a ThemeDef,
        ui: &'a mut UiState,
        keybar: &'a crate::KeybarLayout,
        tabs: &'a [TabInfo<'a>],
        active: usize,
        panes: &'a [PaneView<'a>],
        blink_on: bool,
        overlays: FrameOverlays<'a>,
    ) -> Self {
        Self::from_parts(
            Some(renderer),
            scene,
            measure,
            layout,
            lang,
            config,
            presets,
            theme,
            ui,
            keybar,
            tabs,
            active,
            panes,
            blink_on,
            overlays,
        )
    }

    /// Test-only constructor that avoids creating a GPU `Renderer`; text
    /// measurement falls back to a deterministic approximate advance width.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_headless(
        scene: &'a mut Scene,
        measure: &'a mut MeasureCache,
        layout: Layout,
        lang: Lang,
        config: &'a Config,
        presets: &'a PresetFile,
        theme: &'a ThemeDef,
        ui: &'a mut UiState,
        keybar: &'a crate::KeybarLayout,
        tabs: &'a [TabInfo<'a>],
        active: usize,
        panes: &'a [PaneView<'a>],
        blink_on: bool,
        overlays: FrameOverlays<'a>,
    ) -> Self {
        Self::from_parts(
            None, scene, measure, layout, lang, config, presets, theme, ui, keybar, tabs, active,
            panes, blink_on, overlays,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_parts(
        renderer: Option<&'a mut Renderer>,
        scene: &'a mut Scene,
        measure: &'a mut MeasureCache,
        layout: Layout,
        lang: Lang,
        config: &'a Config,
        presets: &'a PresetFile,
        theme: &'a ThemeDef,
        ui: &'a mut UiState,
        keybar: &'a crate::KeybarLayout,
        tabs: &'a [TabInfo<'a>],
        active: usize,
        panes: &'a [PaneView<'a>],
        blink_on: bool,
        overlays: FrameOverlays<'a>,
    ) -> Self {
        let colors = Colors::new(theme);
        Self {
            renderer,
            scene,
            measure,
            layout,
            lang,
            config,
            presets,
            theme,
            ui,
            keybar,
            tabs,
            active,
            panes,
            blink_on,
            overlays,
            colors,
            new_hits: Vec::new(),
            quad_clip: None,
            ui_layer: false,
            overlay_layer: false,
        }
    }

    fn with_overlay_layer(&mut self, f: impl FnOnce(&mut Self)) {
        let prev = self.overlay_layer;
        self.overlay_layer = true;
        f(self);
        self.overlay_layer = prev;
    }

    pub(crate) fn has_text_input_overlay(&self) -> bool {
        self.overlays.search.is_some()
            || self.overlays.palette.is_some()
            || self.overlays.list.is_some()
    }

    pub(crate) fn modal_safe_rect(&self) -> Rect {
        let insets = self.layout.insets;
        Rect {
            x: insets.left,
            y: insets.top,
            w: (self.layout.width - insets.left - insets.right).max(1.0),
            h: (self.layout.height - insets.top - insets.bottom).max(1.0),
        }
    }

    fn s(&self) -> f32 {
        self.layout.scale
    }

    fn msg(&self) -> &'static crate::i18n::Msg {
        messages(self.lang)
    }

    fn measure_w(&mut self, text: &str, family: FontFamily, size: f32) -> f32 {
        if let Some(renderer) = self.renderer.as_deref_mut() {
            self.measure.width(renderer, text, family, size)
        } else {
            text.chars().count() as f32 * size * 0.6
        }
    }

    fn elide(&mut self, text: &str, family: FontFamily, size: f32, max_w: f32) -> String {
        elide_to_width(text, max_w, |candidate| {
            self.measure_w(candidate, family, size)
        })
    }

    fn wrap_text(&mut self, text: &str, family: FontFamily, size: f32, max_w: f32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut current = String::new();
        if max_w <= 0.0 {
            return lines;
        }
        for word in text.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if self.measure_w(&candidate, family, size) <= max_w {
                current = candidate;
                continue;
            }
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            if self.measure_w(word, family, size) <= max_w {
                current.push_str(word);
                continue;
            }
            for ch in word.chars() {
                let mut next = current.clone();
                next.push(ch);
                if !current.is_empty() && self.measure_w(&next, family, size) > max_w {
                    lines.push(std::mem::take(&mut current));
                }
                current.push(ch);
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
        lines
    }

    fn hovered(&self, rect: &Rect) -> bool {
        self.ui.hover.is_some_and(|(x, y)| rect.contains(x, y))
    }

    fn push_quad(&mut self, mut quad: Quad) {
        if let Some(clip) = self.quad_clip {
            if quad.y + quad.h < clip.y
                || quad.y > clip.bottom()
                || quad.x + quad.w < clip.x
                || quad.x > clip.right()
            {
                return;
            }
            quad = quad.clipped(clip.tuple());
        }
        if self.overlay_layer {
            self.scene.overlay(quad);
        } else if self.ui_layer {
            self.scene.ui_quad(quad);
        } else {
            self.scene.quad(quad);
        }
    }

    fn quad(&mut self, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
        self.push_quad(Quad::rect(x, y, w, h, color));
    }

    fn rounded(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: [f32; 4]) {
        self.push_quad(Quad::rect(x, y, w, h, color).rounded(radius));
    }

    #[allow(clippy::too_many_arguments)]
    fn bordered(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: [f32; 4],
        border: f32,
        border_color: [f32; 4],
    ) {
        self.push_quad(
            Quad::rect(x, y, w, h, color)
                .rounded(radius)
                .bordered(border, border_color),
        );
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: [f32; 4]) {
        let dx = x2 - x1;
        let dy = y2 - y1;
        let len = dx.hypot(dy);
        if len <= f32::EPSILON || width <= 0.0 {
            return;
        }
        let cx = (x1 + x2) * 0.5;
        let cy = (y1 + y2) * 0.5;
        self.push_quad(
            Quad::rect(cx - len * 0.5, cy - width * 0.5, len, width, color)
                .rounded(width * 0.5)
                .rotated(dy.atan2(dx)),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        x: f32,
        y: f32,
        font_size: f32,
        color: [f32; 4],
        family: FontFamily,
        text: &str,
        bold: bool,
        clip: Option<(f32, f32, f32, f32)>,
    ) {
        if text.is_empty() {
            return;
        }
        let line_height = font_size * 1.35;
        let item = TextItem {
            x,
            y,
            font_size,
            line_height,
            family,
            spans: vec![TextSpan {
                text: text.to_string(),
                color,
                bold,
                italic: false,
            }],
            width: None,
            clip,
            shape_tag: None,
        };
        if self.overlay_layer {
            self.scene.overlay_text(item);
        } else if self.ui_layer {
            self.scene.ui_text(item);
        } else {
            self.scene.text(item);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text_spans(
        &mut self,
        x: f32,
        y: f32,
        font_size: f32,
        family: FontFamily,
        spans: Vec<TextSpan>,
        clip: Option<(f32, f32, f32, f32)>,
    ) {
        if spans.is_empty() || spans.iter().all(|span| span.text.is_empty()) {
            return;
        }
        let line_height = font_size * 1.35;
        let item = TextItem {
            x,
            y,
            font_size,
            line_height,
            family,
            spans,
            width: None,
            clip,
            shape_tag: None,
        };
        if self.overlay_layer {
            self.scene.overlay_text(item);
        } else if self.ui_layer {
            self.scene.ui_text(item);
        } else {
            self.scene.text(item);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text_aligned(
        &mut self,
        rect: Rect,
        text: &str,
        font_size: f32,
        color: [f32; 4],
        family: FontFamily,
        bold: bool,
        align: Align,
        clip: Option<(f32, f32, f32, f32)>,
    ) -> f32 {
        let w = self.measure_w(text, family, font_size);
        let x = match align {
            Align::Start => rect.x,
            Align::Center => rect.x + (rect.w - w) * 0.5,
            Align::End => rect.right() - w,
        };
        let line_h = font_size * 1.35;
        let y = rect.y + (rect.h - line_h) * 0.5;
        self.text(x, y, font_size, color, family, text, bold, clip);
        w
    }

    fn register(&mut self, mut rect: Rect, action: HitAction, clip: Option<Rect>) {
        if let Some(c) = clip {
            let y0 = rect.y.max(c.y);
            let y1 = rect.bottom().min(c.bottom());
            let x0 = rect.x.max(c.x);
            let x1 = rect.right().min(c.right());
            if y1 - y0 < 1.0 || x1 - x0 < 1.0 {
                return;
            }
            rect = Rect::new(x0, y0, x1 - x0, y1 - y0);
        }
        self.new_hits.push(HitBox { rect, action, clip });
    }

    pub fn build(mut self) {
        let full = Rect::new(0.0, 0.0, self.layout.width, self.layout.height);
        self.ui.hits.clear();
        self.ui.panel_rect = None;
        self.ui.term_rect = None;
        self.ui.tooltip_rect = None;
        self.ui.grid = None;
        self.ui.keybar_rect = if self.layout.mobile && self.layout.keybar.h > 0.0 {
            Some(self.layout.keybar)
        } else {
            None
        };

        self.ui_layer = false;
        if self.layout.mobile {
            self.quad(
                0.0,
                0.0,
                self.layout.width,
                self.layout.height,
                col(self.colors.bg, self.layout.bg_alpha),
            );
        }
        self.draw_topbar();
        let term_rect = self.layout.term;
        let c_bg = self.colors.bg;
        let panes = self.panes;
        if panes.is_empty() {
            self.quad(
                term_rect.x,
                term_rect.y,
                term_rect.w,
                term_rect.h,
                col(c_bg, self.layout.bg_alpha),
            );
        }
        for pane in panes.iter().filter(|pane| !pane.focused) {
            self.draw_terminal(pane.tab_id, pane.rect, pane.term, pane.selection, false);
        }
        for pane in panes.iter().filter(|pane| pane.focused) {
            self.draw_terminal(pane.tab_id, pane.rect, pane.term, pane.selection, true);
        }
        self.ui_layer = true;
        self.draw_split_handles();
        self.draw_pane_chromes();
        if self.layout.mobile {
            self.draw_keybar();
        }
        if let Some(selection) = self.overlays.selection {
            self.draw_selection_overlay(selection);
        }
        if self.overlays.hints.is_some() {
            self.draw_hints_overlay();
        }
        if let Some(panel) = self.layout.panel {
            self.draw_settings(panel);
        }
        if self.overlays.search.is_some() {
            self.draw_search_bar();
        }
        if self.overlays.palette.is_some() {
            self.with_overlay_layer(|fb| fb.draw_palette());
        }
        if self.overlays.list.is_some() {
            self.with_overlay_layer(|fb| fb.draw_list_overlay());
        }
        if self.ui.tab_list_open {
            self.with_overlay_layer(|fb| fb.draw_tab_list_overlay());
        }
        if self.overlays.paste_confirm {
            self.with_overlay_layer(|fb| fb.draw_paste_modal());
        }
        if self.overlays.clipboard_read_confirm {
            self.with_overlay_layer(|fb| fb.draw_clipboard_read_modal());
        }
        if let Some(confirm) = self.overlays.zmodem_confirm {
            self.with_overlay_layer(|fb| fb.draw_zmodem_confirm_modal(confirm));
        }
        if self.ui.android_help {
            self.with_overlay_layer(|fb| fb.draw_android_help_modal(full));
        }
        #[cfg(target_os = "android")]
        {
            let setup = crate::android::guest_setup_view();
            if setup.active || setup.error.is_some() {
                self.with_overlay_layer(|fb| fb.draw_guest_setup_modal(full, setup));
            }
        }
        self.with_overlay_layer(|fb| fb.draw_tooltip());
        self.with_overlay_layer(|fb| fb.draw_toast());
        self.ui_layer = false;
        self.ui.hits = std::mem::take(&mut self.new_hits);
    }
}

/// Clip `text` to `max_w`, appending an ellipsis. The longest fitting prefix
/// is found by binary search over grapheme cluster boundaries so complex
/// clusters stay intact and measurement stays O(log n).
fn elide_to_width<F>(text: &str, max_w: f32, mut measure: F) -> String
where
    F: FnMut(&str) -> f32,
{
    if max_w <= 0.0 {
        return String::new();
    }
    if measure(text) <= max_w {
        return text.to_string();
    }
    let boundaries: Vec<usize> = text
        .grapheme_indices(true)
        .map(|(index, _)| index)
        .chain(std::iter::once(text.len()))
        .collect();
    let clusters = boundaries.len() - 1;
    let mut lo = 0usize;
    let mut hi = clusters;
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let prefix = &text[..boundaries[mid]];
        let mut candidate = String::with_capacity(prefix.len() + '…'.len_utf8());
        candidate.push_str(prefix);
        candidate.push('…');
        if measure(&candidate) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let prefix = &text[..boundaries[lo]];
    let mut out = String::with_capacity(prefix.len() + '…'.len_utf8());
    out.push_str(prefix);
    out.push('…');
    out
}

/// Return `(ellipsis, start_byte)` for the longest suffix of `text` that fits
/// within `max_width`, prefixed by an ellipsis when truncated. Trimming only
/// happens on grapheme cluster boundaries so UTF-8 and shaping stay intact.
pub(crate) fn input_tail_start<F>(text: &str, max_width: f32, mut measure: F) -> (bool, usize)
where
    F: FnMut(&str) -> f32,
{
    if max_width <= 0.0 {
        return (false, text.len());
    }
    if measure(text) <= max_width {
        return (false, 0);
    }
    let boundaries: Vec<usize> = text
        .grapheme_indices(true)
        .map(|(index, _)| index)
        .chain(std::iter::once(text.len()))
        .collect();
    let clusters = boundaries.len() - 1;
    let mut lo = 0usize;
    let mut hi = clusters;
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let start = boundaries[clusters - mid];
        let mut candidate = String::with_capacity(text.len() - start + '…'.len_utf8());
        candidate.push('…');
        candidate.push_str(&text[start..]);
        if measure(&candidate) <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    (true, boundaries[clusters - lo])
}

/// Fit the tail of an input string into `max_width`, prefixing `…` when it
/// has to be trimmed. Keeps typed characters visible near the caret.
pub(crate) fn fit_input_tail<F>(text: &str, max_width: f32, mut measure: F) -> String
where
    F: FnMut(&str) -> f32,
{
    let (ellipsis, start) = input_tail_start(text, max_width, |candidate| measure(candidate));
    let tail = &text[start..];
    let mut out = String::with_capacity(tail.len() + 3);
    if ellipsis {
        out.push('…');
    }
    out.push_str(tail);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elide_preserves_grapheme_clusters_and_uses_binary_search() {
        let width = |value: &str| value.graphemes(true).count() as f32;
        assert_eq!(elide_to_width("short", 10.0, width), "short");
        assert_eq!(elide_to_width("short", 0.0, width), "");
        let family = "👨‍👩‍👧‍👦abc";
        assert_eq!(elide_to_width(family, 2.0, width), "👨‍👩‍👧‍👦…");
        let combining = "e\u{0301}x";
        assert_eq!(elide_to_width(combining, 1.5, width), "…");
        let long = "x".repeat(128);
        let mut calls = 0;
        let mut counted = |value: &str| {
            calls += 1;
            width(value)
        };
        let elided = elide_to_width(&long, 32.0, &mut counted);
        assert_eq!(elided, format!("{}…", "x".repeat(31)));
        assert!(calls <= 10, "expected O(log n) measurements, got {calls}");

        // Persian and ZWJ/flag grapheme clusters stay intact at every cut.
        let persian = "سلام دنیا 👨‍👩‍👧‍👦 🇮🇷 e\u{0301}";
        let width = |value: &str| value.graphemes(true).count() as f32;
        let clusters: Vec<&str> = persian.graphemes(true).collect();
        for limit in 0..=clusters.len() {
            let elided = elide_to_width(persian, limit as f32, width);
            match limit {
                0 => assert_eq!(elided, ""),
                n if n >= clusters.len() => assert_eq!(elided, persian),
                n => {
                    let expected = format!("{}…", clusters[..n - 1].concat());
                    assert_eq!(elided, expected, "limit {limit}");
                }
            }
        }
    }

    fn cell_line(text: &str, cols: usize) -> Vec<Option<char>> {
        text.chars()
            .map(Some)
            .chain(std::iter::repeat_n(
                Some(' '),
                cols.saturating_sub(text.chars().count()),
            ))
            .take(cols)
            .collect()
    }

    #[test]
    fn bidi_mask_groups_rtl_words_spaces_and_punctuation() {
        let line = cell_line("سلام دنیا!", 20);
        let mask = rtl_run_mask(&line);
        // The whole phrase including the internal space and trailing `!`
        // shapes as one RTL run.
        assert!(mask[..10].iter().all(|in_run| *in_run));
        // Trailing blank grid cells stay out of the run.
        assert!(mask[10..].iter().all(|in_run| !*in_run));
    }

    #[test]
    fn bidi_mask_keeps_ltr_prefix_separate_and_includes_neutral_wrapping() {
        let line = cell_line("user سلام!", 16);
        let mask = rtl_run_mask(&line);
        assert!(mask[..5].iter().all(|in_run| !*in_run));
        assert!(mask[5..10].iter().all(|in_run| *in_run));
        assert!(mask[10..].iter().all(|in_run| !*in_run));

        let wrapped = cell_line("(سلام)", 8);
        let mask = rtl_run_mask(&wrapped);
        assert!(mask[..6].iter().all(|in_run| *in_run));
        assert!(mask[6..].iter().all(|in_run| !*in_run));

        let ascii = cell_line("plain text", 12);
        assert!(rtl_run_mask(&ascii).iter().all(|in_run| !*in_run));
    }

    #[test]
    fn bidi_mask_handles_mixed_digits_and_hidden_spacers() {
        let line = vec![
            Some('س'),
            Some('ا'),
            Some('ل'),
            Some(' '),
            Some('1'),
            Some('4'),
            Some('0'),
            Some('4'),
            Some('!'),
            Some(' '),
            Some(' '),
            None,
        ];
        let mask = rtl_run_mask(&line);
        assert!(mask[..9].iter().all(|in_run| *in_run));
        assert!(!mask[9]);
        assert!(!mask[10]);
        assert!(!mask[11]);
    }

    #[test]
    fn preedit_columns_use_unicode_display_width() {
        assert_eq!(preedit_columns("", 0, 10), 0);
        assert_eq!(preedit_columns("درود", 0, 10), 4);
        // Wide CJK occupies two cells even though it is one scalar value.
        assert_eq!(preedit_columns("界", 0, 10), 2);
        // Combining marks do not add extra cells.
        assert_eq!(preedit_columns("e\u{0301}", 0, 10), 1);
        assert_eq!(preedit_columns("\u{0301}", 0, 10), 1);
        // Clamp at the right edge, always reserving at least one cell.
        assert_eq!(preedit_columns("سلام", 8, 10), 2);
        assert_eq!(preedit_columns("سلام", 10, 10), 1);
    }

    #[test]
    fn terminal_style_generation_tracks_alternate_screen() {
        let mut term = Terminal::new(4, 2, 10);
        let primary = terminal_base_style_generation(
            &term,
            None,
            [0, 0, 0],
            [255, 255, 255],
            14.0,
            18.0,
            1.0,
            0,
        );
        term.feed(b"\x1b[?1049h");
        assert!(term.alt_active());
        let alternate = terminal_base_style_generation(
            &term,
            None,
            [0, 0, 0],
            [255, 255, 255],
            14.0,
            18.0,
            1.0,
            0,
        );
        assert_ne!(primary, alternate);
    }

    #[test]
    fn terminal_layout_metrics_snap_to_physical_pixels() {
        // Terminal cell width follows the integer hinted advance used by
        // shaping, not the unrounded float probe.
        assert_eq!(snapped_cell_width(7.8, 13.0), 8.0);
        assert_eq!(snapped_cell_width(8.4, 14.0), 8.0);
        assert_eq!(snapped_cell_width(7.2, 12.0), 7.0);
        assert_eq!(snapped_cell_width(9.6, 16.0), 10.0);
        assert_eq!(snapped_cell_width(0.0, 13.0), 8.0);
        assert_eq!(snapped_cell_width(f32::NAN, 10.0), 6.0);
        assert_eq!(snapped_layout_metrics(13.0, 1.0, 1.2), (13.0, 16.0));
        assert_eq!(snapped_layout_metrics(13.0, 1.25, 1.2), (16.0, 19.0));
        assert_eq!(snapped_layout_metrics(22.0, 1.0, 1.2), (22.0, 26.0));
        // Tiny or invalid sizes still keep a readable minimum cell height.
        assert_eq!(snapped_layout_metrics(2.0, 1.0, 1.2), (6.0, 7.0));
    }

    #[test]
    fn rtl_settings_panel_does_not_overlap_terminal() {
        let (overlay, panel, term) =
            panel_and_term_rects(980.0, 620.0, 1.0, true, true, Insets::default());
        assert!(!overlay);
        let panel = panel.expect("panel");
        assert_eq!(panel.x, 0.0);
        assert_eq!(panel.w, 340.0);
        assert_eq!(term.x, panel.right());
        assert_eq!(term.right(), 980.0);
        assert!(!term.intersects(&panel));

        let (_, ltr_panel, ltr_term) =
            panel_and_term_rects(980.0, 620.0, 1.0, true, false, Insets::default());
        let ltr_panel = ltr_panel.expect("panel");
        assert_eq!(ltr_panel.x, 640.0);
        assert_eq!(ltr_term.x, 0.0);
        assert_eq!(ltr_term.right(), ltr_panel.x);
        assert!(!ltr_term.intersects(&ltr_panel));

        // Narrow windows keep the terminal full-width under the overlay panel.
        let (overlay, panel, term) =
            panel_and_term_rects(640.0, 400.0, 1.0, true, true, Insets::default());
        assert!(overlay);
        assert_eq!(panel.expect("panel").x, 0.0);
        assert_eq!(term.x, 0.0);
        assert_eq!(term.w, 640.0);
    }

    #[test]
    fn titlebar_logo_is_large_and_wordmark_free() {
        let logo = titlebar_logo_rect(0.0, 980.0, 0.0, 34.0, 10.0, 1.0, false);
        assert_eq!(logo.w, 28.0);
        assert_eq!(logo.h, 28.0);
        assert_eq!(logo.x, 10.0);
        assert_eq!(logo.y, 3.0);
        let rtl = titlebar_logo_rect(0.0, 980.0, 0.0, 34.0, 10.0, 1.0, true);
        assert_eq!(rtl.x + rtl.w, 970.0);
    }

    #[test]
    fn topbar_splits_into_titlebar_and_toolbar() {
        let (title_h, tool_h) = topbar_heights(1.0);
        assert_eq!((title_h, tool_h), (34.0, 40.0));
        assert_eq!(title_h + tool_h, 74.0);
        let (title_h, tool_h) = topbar_heights(1.25);
        assert_eq!((title_h, tool_h), (42.5, 50.0));
        // The terminal and settings panel start below both bars.
        let (_, panel, term) =
            panel_and_term_rects(980.0, 620.0, 1.0, true, false, Insets::default());
        assert_eq!(panel.expect("panel").y, 74.0);
        assert_eq!(term.y, 74.0);
        assert_eq!(term.h, 620.0 - 74.0);
    }

    #[test]
    fn dropdown_menu_fits_inside_body() {
        use super::dropdown_menu_rect;
        let body = Rect::new(0.0, 100.0, 340.0, 400.0);
        let button = Rect::new(20.0, 130.0, 300.0, 34.0);
        let menu = dropdown_menu_rect(button, 8, body, 1.0);
        assert_eq!(menu.x, button.x);
        assert_eq!(menu.w, button.w);
        assert_eq!(menu.h, 8.0 * 30.0 + 8.0);
        assert!(menu.y >= body.y && menu.bottom() <= body.bottom());
        assert!(menu.y >= button.bottom());
        // Near the bottom edge the menu flips above the button.
        let low_button = Rect::new(20.0, 420.0, 300.0, 34.0);
        let flipped = dropdown_menu_rect(low_button, 4, body, 1.0);
        assert!(flipped.bottom() <= low_button.y);
        assert!(flipped.y >= body.y);
        // A tiny body still keeps the menu inside its clipped bounds.
        let tiny = Rect::new(0.0, 100.0, 340.0, 120.0);
        let clamped = dropdown_menu_rect(button, 8, tiny, 1.0);
        assert_eq!(clamped.y, tiny.y + 4.0);
        assert_eq!(clamped.x, button.x);
        assert!(clamped.bottom() <= tiny.bottom());
        // A long menu clamps to the body height and scrolls its visible rows.
        let short = Rect::new(0.0, 100.0, 340.0, 200.0);
        let long = dropdown_menu_rect(button, 12, short, 1.0);
        assert_eq!(long.h, short.h - 8.0);
        assert!(long.y >= short.y + 4.0 && long.bottom() <= short.bottom() - 4.0);
        let visible = super::dropdown_visible_items(long, 12, 1.0);
        assert_eq!(visible, 6);
        assert_eq!(super::dropdown_visible_items(long, 12, 1.0), 6);
    }

    #[test]
    fn selection_uses_theme_selection_palette() {
        let presets = darky_render::presets();
        for id in ["blue", "blue-light", "purple"] {
            let theme = presets.themes.get(id).expect("theme");
            let (bg, fg) = selection_colors(theme);
            assert_eq!(bg, hex_to_rgb(&theme.selection_background));
            assert_eq!(fg, hex_to_rgb(&theme.selection_foreground));
            assert_ne!(bg, hex_to_rgb(&theme.cursor));
        }
    }

    #[test]
    fn unfocused_pane_cursor_cell_does_not_invert_text() {
        assert!(!block_cursor_cell(
            false,
            0,
            true,
            1,
            2,
            (2, 1),
            CursorShape::Block
        ));
        assert!(block_cursor_cell(
            true,
            0,
            true,
            1,
            2,
            (2, 1),
            CursorShape::Block
        ));
    }

    #[allow(clippy::too_many_arguments)]
    fn test_placement(
        image_id: u32,
        placement_id: u32,
        cell_x: usize,
        abs_row: u64,
        parent: (u32, u32),
        rel_col: i32,
        rel_row: i32,
        virtual_placeholder: bool,
    ) -> darky_term::Placement {
        darky_term::Placement {
            image_id,
            placement_id,
            cell_x,
            cell_y: 0,
            abs_row,
            x_offset: 0,
            y_offset: 0,
            cols: 1,
            rows: 1,
            src_x: 0,
            src_y: 0,
            src_w: 0,
            src_h: 0,
            z_index: 0,
            cursor_moved: false,
            alt_screen: false,
            parent_image_id: parent.0,
            parent_placement_id: parent.1,
            rel_col_offset: rel_col,
            rel_row_offset: rel_row,
            virtual_placeholder,
        }
    }

    #[test]
    fn relative_placement_origins_chain_and_support_virtual_parents() {
        let base = test_placement(1, 1, 5, 10, (0, 0), 0, 0, false);
        let child = test_placement(2, 2, 0, 0, (1, 1), 2, 3, false);
        let grandchild = test_placement(3, 3, 0, 0, (2, 2), -1, 1, false);
        let placements = vec![&base, &child, &grandchild];
        let origins = HashMap::new();
        assert_eq!(
            resolve_placement_origin(&base, &placements, &origins, 0),
            Some((10, 5))
        );
        assert_eq!(
            resolve_placement_origin(&child, &placements, &origins, 0),
            Some((13, 7))
        );
        assert_eq!(
            resolve_placement_origin(&grandchild, &placements, &origins, 0),
            Some((14, 6))
        );

        let virtual_parent = test_placement(4, 4, 9, 99, (0, 0), 0, 0, true);
        let virtual_child = test_placement(5, 5, 0, 0, (4, 4), 1, 2, false);
        let placements = vec![&virtual_parent, &virtual_child];
        let mut origins = HashMap::new();
        origins.insert((4, 4), (20, 2));
        assert_eq!(
            resolve_placement_origin(&virtual_child, &placements, &origins, 0),
            Some((22, 3))
        );

        let orphan = test_placement(6, 6, 0, 0, (1, 9), 0, 0, false);
        let placements = vec![&base, &orphan];
        assert_eq!(
            resolve_placement_origin(&orphan, &placements, &HashMap::new(), 0),
            None
        );
    }

    #[test]
    fn collect_placeholders_decodes_and_inherits_diacritics() {
        let mut term = Terminal::new(8, 4, 10);
        term.feed(b"\x1b[38;5;77;58;5;5m");
        term.feed("\u{10EEEE}\u{0305}\u{0305}\u{10EEEE}".as_bytes());
        term.feed(b"\x1b[0m");
        let (groups, origins) = collect_placeholders(&term, 0, 4, 0);
        let cells = groups.get(&(77, 5)).expect("placeholder group");
        assert_eq!(cells.len(), 2);
        assert_eq!((cells[0].0, cells[0].1), (0, 0));
        assert_eq!((cells[0].2.row, cells[0].2.col), (0, 0));
        assert_eq!((cells[1].0, cells[1].1), (0, 1));
        assert_eq!((cells[1].2.row, cells[1].2.col), (0, 1));
        assert_eq!(origins.get(&(77, 5)), Some(&(0, 0)));
    }
    #[test]
    fn prompt_gutter_maps_exit_codes_and_running_state() {
        let marks = vec![
            ShellMark {
                kind: 'A',
                abs_row: 1,
                exit_code: None,
            },
            ShellMark {
                kind: 'D',
                abs_row: 2,
                exit_code: Some(0),
            },
            ShellMark {
                kind: 'A',
                abs_row: 3,
                exit_code: None,
            },
            ShellMark {
                kind: 'D',
                abs_row: 4,
                exit_code: Some(2),
            },
            ShellMark {
                kind: 'A',
                abs_row: 5,
                exit_code: None,
            },
            ShellMark {
                kind: 'D',
                abs_row: 6,
                exit_code: None,
            },
            ShellMark {
                kind: 'A',
                abs_row: 7,
                exit_code: None,
            },
        ];
        assert_eq!(prompt_gutter_state(&marks, 0), PromptGutter::Success);
        assert_eq!(prompt_gutter_state(&marks, 2), PromptGutter::Failure);
        // `D` without a code counts as finished successfully.
        assert_eq!(prompt_gutter_state(&marks, 4), PromptGutter::Success);
        // No following D mark means the command is still running.
        assert_eq!(prompt_gutter_state(&marks, 6), PromptGutter::Running);

        let accent = [148, 185, 248];
        let green = prompt_gutter_color(PromptGutter::Success, accent);
        let red = prompt_gutter_color(PromptGutter::Failure, accent);
        let running = prompt_gutter_color(PromptGutter::Running, accent);
        assert!(green[1] > green[0] && green[1] > green[2]);
        assert!(red[0] > red[1] && red[0] > red[2]);
        assert_eq!(
            running[..3],
            col(accent, 1.0)[..3],
            "running uses the theme accent"
        );
    }

    fn headless_layout(width: f32, height: f32) -> Layout {
        let topbar_h = 74.0;
        Layout {
            scale: 1.0,
            width,
            height,
            insets: Insets::default(),
            topbar_h,
            titlebar_h: 34.0,
            toolbar_h: 40.0,
            settings_overlay: false,
            panel: None,
            term: Rect::new(0.0, topbar_h, width, (height - topbar_h).max(1.0)),
            font_px: 14.0,
            pad: 8.0,
            cell_w: 8.0,
            cell_h: 16.0,
            rtl: false,
            corner_radius: 0.0,
            bg_alpha: 1.0,
            mobile: false,
            keybar: Rect::new(0.0, height, width, 0.0),
        }
    }

    fn empty_overlays<'a>() -> FrameOverlays<'a> {
        FrameOverlays {
            search: None,
            palette: None,
            paste_confirm: false,
            clipboard_read_confirm: false,
            zmodem_confirm: None,
            search_matches: &[],
            search_current: None,
            split_handles: &[],
            selection: None,
            selection_extras: &[],
            hints: None,
            list: None,
            broadcast: false,
            zoomed: false,
        }
    }

    fn scene_text(items: &[TextItem], needle: &str) -> bool {
        items.iter().any(|item| {
            let joined: String = item.spans.iter().map(|span| span.text.as_str()).collect();
            joined.contains(needle)
        })
    }

    #[test]
    fn overlay_settings_hides_terminal_so_no_clipped_fragments_remain() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut term = Terminal::new(40, 5, 10);
        term.feed(b"UNIQUE_OVERLAY_SENTINEL");
        let tabs = [TabInfo {
            title: "tab",
            cwd: "/tmp",
            tab_color: None,
            read_only: false,
            has_bell_badge: false,
            has_unread_activity: false,
            silence_alert: false,
        }];

        // Overlay settings panel: terminal content must be skipped entirely.
        let mut layout = headless_layout(400.0, 700.0);
        layout.settings_overlay = true;
        layout.panel = Some(Rect::new(0.0, 74.0, 360.0, 626.0));
        let panes = [PaneView {
            tab_id: 1,
            term: &term,
            rect: layout.term,
            selection: None,
            focused: true,
            broadcast: false,
            flow_paused: false,
        }];
        let mut ui = UiState {
            settings_open: true,
            ..Default::default()
        };
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::Fa,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            0,
            &panes,
            true,
            empty_overlays(),
        );
        builder.build();
        assert!(
            !scene_text(&scene.texts, "UNIQUE_OVERLAY_SENTINEL"),
            "overlay settings must not draw clipped terminal text"
        );

        // Normal layout still renders the terminal content.
        let mut layout = headless_layout(900.0, 700.0);
        layout.panel = None;
        layout.settings_overlay = false;
        let panes = [PaneView {
            tab_id: 1,
            term: &term,
            rect: layout.term,
            selection: None,
            focused: true,
            broadcast: false,
            flow_paused: false,
        }];
        let mut ui = UiState::default();
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            0,
            &panes,
            true,
            empty_overlays(),
        );
        builder.build();
        assert!(scene_text(&scene.texts, "UNIQUE_OVERLAY_SENTINEL"));
    }

    #[test]
    fn overlay_modals_toast_and_palette_render_in_overlay_layer() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(900.0, 700.0);
        layout.panel = Some(Rect::new(580.0, 74.0, 320.0, 626.0));
        layout.settings_overlay = false;
        let mut ui = UiState {
            settings_open: true,
            toast: Some(("toast-visible-unique".to_string(), false)),
            ..Default::default()
        };
        let mut overlays = empty_overlays();
        overlays.palette = Some(PaletteOverlay {
            query: "palette-query-unique".to_string(),
            items: vec!["palette-item".to_string()],
            selected: 0,
            rename: false,
        });
        overlays.paste_confirm = true;
        let tabs = [TabInfo {
            title: "tab",
            cwd: "/tmp",
            tab_color: None,
            read_only: false,
            has_bell_badge: false,
            has_unread_activity: false,
            silence_alert: false,
        }];
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            0,
            &[],
            false,
            overlays,
        );
        builder.build();

        let paste_title = messages(Lang::En).paste_title;
        assert!(scene_text(&scene.overlay_texts, "toast-visible-unique"));
        assert!(scene_text(&scene.overlay_texts, "palette-query-unique"));
        assert!(scene_text(&scene.overlay_texts, paste_title));
        assert!(!scene_text(&scene.ui_texts, "toast-visible-unique"));
        assert!(!scene_text(&scene.ui_texts, "palette-query-unique"));
        assert!(!scene_text(&scene.ui_texts, paste_title));
        // The confirm modal's full-screen dim backdrop must be in the overlay
        // quad buffer, never in the base UI quad buffer.
        let is_backdrop = |quad: &Quad| {
            (quad.w - 900.0).abs() < 0.01
                && (quad.h - 700.0).abs() < 0.01
                && (quad.color[3] - 0.45).abs() < 0.01
        };
        assert!(scene.overlays.iter().any(is_backdrop));
        assert!(!scene.ui_quads.iter().any(is_backdrop));
    }

    #[test]
    fn ime_preedit_routes_to_search_overlay_not_terminal() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let layout = headless_layout(400.0, 500.0);
        let term = Terminal::new(20, 5, 10);
        let pane_rect = layout.term;
        let panes = [PaneView {
            tab_id: 1,
            term: &term,
            rect: pane_rect,
            selection: None,
            focused: true,
            broadcast: false,
            flow_paused: false,
        }];
        let mut ui = UiState {
            preedit: "تست".to_string(),
            ..Default::default()
        };
        let mut overlays = empty_overlays();
        overlays.search = Some(SearchOverlay {
            query: "abc".to_string(),
            case_sensitive: false,
            regex: false,
            whole_word: false,
            count: 1,
            current: 0,
        });
        let tabs = [TabInfo {
            title: "tab",
            cwd: "/tmp",
            tab_color: None,
            read_only: false,
            has_bell_badge: false,
            has_unread_activity: false,
            silence_alert: false,
        }];
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            1,
            &panes,
            false,
            overlays,
        );
        assert!(builder.has_text_input_overlay());
        builder.build();

        assert!(scene_text(&scene.ui_texts, "تست"));
        assert!(scene_text(&scene.ui_texts, "abc"));
        assert!(!scene_text(&scene.texts, "تست"));
    }

    #[test]
    fn confirm_modal_respects_safe_area_insets() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(400.0, 800.0);
        layout.insets.bottom = 400.0;
        let mut ui = UiState::default();
        let mut overlays = empty_overlays();
        overlays.paste_confirm = true;
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let mut builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &[],
            false,
            overlays,
        );
        let safe = builder.modal_safe_rect();
        assert!(safe.y + safe.h <= 400.0 + 0.001);
        builder.draw_paste_modal();
        for action in [HitAction::PasteConfirm, HitAction::PasteCancel] {
            let hit = builder
                .new_hits
                .iter()
                .find(|hit| std::mem::discriminant(&hit.action) == std::mem::discriminant(&action))
                .expect("modal button hit");
            assert!(
                hit.rect.y + hit.rect.h <= 400.0,
                "modal button must stay above the keyboard inset"
            );
        }
        // Backdrop still covers the full physical screen.
        assert!(builder
            .scene
            .quads
            .iter()
            .any(|quad| (quad.w - 400.0).abs() < 0.01 && (quad.h - 800.0).abs() < 0.01));
    }

    #[test]
    fn selection_toolbar_clears_selection_handle_hit_area_below_selection() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(400.0, 800.0);
        layout.mobile = true;
        layout.keybar = Rect::new(0.0, 720.0, 400.0, 80.0);
        let mut ui = UiState {
            grid: Some(GridGeom {
                origin_x: 8.0,
                origin_y: 82.0,
                cell_w: 8.0,
                cell_h: 16.0,
                cols: 40,
                rows: 30,
                clip: Rect::new(0.0, 74.0, 400.0, 600.0),
            }),
            ..Default::default()
        };
        let overlays = empty_overlays();
        let selection = SelectionOverlay {
            selection: Selection {
                anchor: (0, 0),
                head: (0, 0),
                mode: SelectionMode::Linear,
            },
            start_visible: true,
            end_visible: true,
        };
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let mut builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &[],
            false,
            overlays,
        );
        builder.ui_layer = true;
        builder.draw_selection_overlay(selection);
        let handle_bottom = builder
            .new_hits
            .iter()
            .filter(|hit| matches!(hit.action, HitAction::SelectionHandle(_)))
            .map(|hit| hit.rect.y + hit.rect.h)
            .fold(f32::MIN, f32::max);
        assert!(handle_bottom.is_finite());
        let toolbar = builder
            .new_hits
            .iter()
            .find(|hit| matches!(hit.action, HitAction::CopySelection))
            .expect("selection toolbar button");
        assert!(
            toolbar.rect.y > handle_bottom,
            "toolbar y {} must clear handle hit bottom {}",
            toolbar.rect.y,
            handle_bottom
        );
    }
}
