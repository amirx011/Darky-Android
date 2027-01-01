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
    display_geometry, hex_to_rgb, procedural_glyph, rgba, undercurl_pattern, Config,
    DisplayViewport, FontFamily, ImageDraw, PresetFile, ProceduralKind, Quad, Renderer, Scene,
    TextItem, TextSpan, ThemeDef, DISPLAY_IMAGE_ID,
};
use darky_term::{
    decode_placeholder_cell_in_run, Color, CursorShape, LineSize, PlaceholderCell, PlaceholderInfo,
    Placement, ShellMark, Terminal,
};
use std::collections::HashMap;
use unicode_segmentation::UnicodeSegmentation;

mod bidi;
mod hosts;
mod layout;
mod overlays;
mod settings;
mod terminal_view;
mod toolbar;

pub(crate) use bidi::*;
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

    /// Top of the Android bottom chrome (keybar when visible, otherwise the
    /// dock). Used to keep overlays and toasts above the navigation dock.
    pub(crate) fn bottom_chrome_limit(&self) -> f32 {
        if !self.layout.mobile {
            return self.layout.height;
        }
        let safe_bottom = (self.layout.height - self.layout.insets.bottom).max(0.0);
        let chrome_top = if self.layout.keybar.h > 0.0 {
            self.layout.keybar.y.max(0.0)
        } else if self.layout.dock.h > 0.0 {
            self.layout.dock.y.max(0.0)
        } else {
            self.layout.height
        };
        chrome_top.min(safe_bottom)
    }

    pub(crate) fn has_text_input_overlay(&self) -> bool {
        self.overlays.search.is_some()
            || self.overlays.palette.is_some()
            || self.overlays.list.is_some()
            || self.overlays.rdp_credential.is_some()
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
        self.ui.hosts_panel_rect = None;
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
            if pane.kind.is_display() {
                self.draw_display_pane(pane);
            } else {
                self.draw_terminal(pane.tab_id, pane.rect, pane.term, pane.selection, false);
            }
        }
        for pane in panes.iter().filter(|pane| pane.focused) {
            if pane.kind.is_display() {
                self.draw_display_pane(pane);
            } else {
                self.draw_terminal(pane.tab_id, pane.rect, pane.term, pane.selection, true);
            }
        }
        self.ui_layer = true;
        self.draw_split_handles();
        self.draw_pane_chromes();
        self.draw_scrollback_indicators();
        if self.layout.mobile {
            self.draw_display_bar();
            self.draw_keybar();
            self.draw_dock();
        }
        if let Some(selection) = self.overlays.selection {
            self.draw_selection_overlay(selection);
        }
        if self.overlays.hints.is_some() {
            self.draw_hints_overlay();
        }
        if let Some(panel) = self.layout.panel {
            if self.overlays.hosts.is_some() {
                self.draw_hosts(panel);
            } else {
                self.draw_settings(panel);
            }
        }
        if self
            .overlays
            .hosts
            .as_ref()
            .is_some_and(|overlay| overlay.editor.is_some())
        {
            self.with_overlay_layer(|fb| fb.draw_hosts_editor_overlay());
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
        if let Some(tofu) = self.overlays.rdp_tofu.take() {
            self.with_overlay_layer(|fb| fb.draw_rdp_tofu_modal(tofu));
        }
        if let Some(prompt) = self.overlays.rdp_credential.take() {
            self.with_overlay_layer(|fb| fb.draw_rdp_credential_modal(prompt));
        }
        if self.ui.android_help {
            self.with_overlay_layer(|fb| fb.draw_android_help_modal(full));
        }
        #[cfg(target_os = "android")]
        let guest_setup = crate::android::guest_setup_view();
        #[cfg(target_os = "android")]
        let guest_setup_active = guest_setup.active || guest_setup.error.is_some();
        #[cfg(not(target_os = "android"))]
        let guest_setup_active = false;
        // The storage dialog yields to the first-run guest setup prompt. Drawing
        // both at once stacked two cards on top of each other on first launch.
        if self.ui.android_storage_prompt && !guest_setup_active {
            self.with_overlay_layer(|fb| fb.draw_android_storage_modal());
        }
        #[cfg(target_os = "android")]
        if guest_setup_active {
            self.with_overlay_layer(|fb| fb.draw_guest_setup_modal(full, guest_setup));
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
mod tests;
