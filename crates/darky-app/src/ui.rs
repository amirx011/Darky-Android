//! Scene construction for the native Darky UI and terminal viewport.

use crate::i18n::{
    fmt_arg, fmt_percent, fmt_px, fmt_ratio, look_label, messages, theme_label, Lang,
};
use crate::icons::{
    ICON_FLAG_CLOSE, ICON_FLAG_MAX, ICON_FLAG_MIN, ICON_FLAG_RESTORE, LOGO_SMALL_ID,
    WIN_CLOSE_HOVER_ID, WIN_CLOSE_ID, WIN_MAX_HOVER_ID, WIN_MAX_ID, WIN_MIN_HOVER_ID, WIN_MIN_ID,
    WIN_RESTORE_HOVER_ID, WIN_RESTORE_ID,
};
use crate::integrations::{palette_short, shell_display_name, shell_id_from_config};
use crate::{cell_in_selection, Selection, SelectionMode, TabInfo};
use darky_render::theme::{theme_for_color, COLOR_THEMES, MODES, STARSHIP_THEMES};
use darky_render::{
    hex_to_rgb, procedural_glyph, rgba, undercurl_pattern, Config, FontFamily, ImageDraw,
    PresetFile, ProceduralKind, Quad, Renderer, Scene, TextItem, TextSpan, ThemeDef,
};
use darky_term::{
    Color, CursorShape, LineSize, Placement, PlaceholderCell, PlaceholderInfo, ShellMark,
    Terminal, decode_placeholder_cell_in_run,
};
use std::collections::HashMap;
use unicode_bidi::{BidiClass, BidiInfo};

/// Archived desktop edition of Darky, linked from settings.
pub const LEGACY_REPO_URL: &str = "https://github.com/amirx011/Darky-legacy";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center_x(&self) -> f32 {
        self.x + self.w * 0.5
    }
    pub fn center_y(&self) -> f32 {
        self.y + self.h * 0.5
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.right() && py >= self.y && py <= self.bottom()
    }
    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.right()
            && self.right() > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }
    pub fn intersect(&self, other: &Rect) -> Option<Rect> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let r = self.right().min(other.right());
        let b = self.bottom().min(other.bottom());
        if r > x && b > y {
            Some(Rect::new(x, y, r - x, b - y))
        } else {
            None
        }
    }
    pub fn tuple(&self) -> (f32, f32, f32, f32) {
        (self.x, self.y, self.right(), self.bottom())
    }
    pub fn inset(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(
            self.x + dx,
            self.y + dy,
            self.w - 2.0 * dx,
            self.h - 2.0 * dy,
        )
    }
}

/// Resolve a placement's absolute grid origin (row, column) in cells.
/// Relative placements (`P`/`Q` + `H`/`V`) are chained back to their root;
/// virtual placeholder parents use the top-left placeholder cell.
fn resolve_placement_origin(
    placement: &Placement,
    placements: &[&Placement],
    placeholder_origins: &HashMap<(u32, u32), (u64, usize)>,
    depth: usize,
) -> Option<(i64, i64)> {
    if placement.parent_image_id == 0 && placement.parent_placement_id == 0 {
        return Some((placement.abs_row as i64, placement.cell_x as i64));
    }
    if depth >= 64 {
        return None;
    }
    let parent = placements.iter().rev().find(|p| {
        p.image_id == placement.parent_image_id
            && p.placement_id == placement.parent_placement_id
    })?;
    let (row, col) = if parent.virtual_placeholder {
        placeholder_origins
            .get(&(parent.image_id, parent.placement_id))
            .map(|&(r, c)| (r as i64, c as i64))?
    } else {
        resolve_placement_origin(parent, placements, placeholder_origins, depth + 1)?
    };
    Some((
        row + placement.rel_row_offset as i64,
        col + placement.rel_col_offset as i64,
    ))
}

/// Decode `U+10EEEE` placeholder cells on the visible screen and group them
/// by `(image_id, placement_id)`. Also returns the top-left placeholder cell
/// of each virtual placement for relative-child resolution.
fn collect_placeholders(
    term: &Terminal,
    top_abs: i64,
    rows: usize,
    scroll: usize,
) -> (
    HashMap<(u32, u32), Vec<(u64, usize, PlaceholderInfo)>>,
    HashMap<(u32, u32), (u64, usize)>,
) {
    let mut groups: HashMap<(u32, u32), Vec<(u64, usize, PlaceholderInfo)>> = HashMap::new();
    let mut origins: HashMap<(u32, u32), (u64, usize)> = HashMap::new();
    for row in 0..rows {
        let Some(line) = term.view_line(row, scroll) else {
            continue;
        };
        let abs_row = top_abs.saturating_add(row as i64);
        if abs_row < 0 {
            continue;
        }
        let abs_row = abs_row as u64;
        let mut prev: Option<PlaceholderCell> = None;
        for (col, cell) in line.cells.iter().enumerate() {
            if cell.ch != '\u{10EEEE}' {
                prev = None;
                continue;
            }
            let Some(decoded) = decode_placeholder_cell_in_run(cell, prev.as_ref()) else {
                prev = None;
                continue;
            };
            let key = (decoded.info.image_id, decoded.info.placement_id);
            groups
                .entry(key)
                .or_default()
                .push((abs_row, col, decoded.info));
            origins
                .entry(key)
                .and_modify(|origin| {
                    if (abs_row, col) < *origin {
                        *origin = (abs_row, col);
                    }
                })
                .or_insert((abs_row, col));
            prev = Some(decoded);
        }
    }
    (groups, origins)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderKind {
    Opacity,
    BackgroundBlur,
    FontSize,
    LineHeight,
    Padding,
}

impl SliderKind {
    pub fn range(self) -> (f32, f32) {
        match self {
            SliderKind::Opacity => (0.6, 1.0),
            SliderKind::BackgroundBlur => (0.0, 1.0),
            SliderKind::FontSize => (10.0, 22.0),
            SliderKind::LineHeight => (1.0, 1.6),
            SliderKind::Padding => (0.0, 28.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionHandle {
    Start,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobileKey {
    Esc,
    Ctrl,
    Alt,
    Super,
    Tab,
    Left,
    Up,
    Down,
    Right,
    Home,
    End,
    PgUp,
    PgDn,
    Delete,
    Insert,
    Copy,
    Paste,
    Keyboard,
    Pipe,
    Slash,
    Tilde,
    Minus,
    More,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    Hints,
    Zoom,
    Broadcast,
    ReadOnly,
}

#[derive(Clone, Debug)]
pub enum HitAction {
    NewTab,
    CloseTab(usize),
    SelectTab(usize),
    SettingsToggle,
    SettingsClose,
    RestoreSessionToggle,
    WinMin,
    WinMax,
    WinClose,
    Theme(String),
    ThemeMenuToggle,
    Mode(String),
    OpenLink(String),
    StarshipPick(String),
    StarshipMenuToggle,
    Look(String),
    Slider(SliderKind),
    FontFamily,
    ShellSelect(String),
    ShellInstallConfirm,
    ShellInstallCancel,
    Noop,
    Reset,
    PaletteItem(usize),
    PasteConfirm,
    PasteCancel,
    ClipboardReadConfirm,
    ClipboardReadCancel,
    SearchBar,
    SearchCase,
    SearchRegex,
    SearchWholeWord,
    SearchPrev,
    SearchNext,
    SearchClose,
    CursorStyle(String),
    CursorBlinkToggle,
    CloseOnExitToggle,
    ConfirmPasteToggle,
    AllowOsc52Toggle,
    Osc52ReadPolicyToggle,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidGuide,
    AndroidGuideClose,
    AndroidOpenAppSettings,
    AndroidOpenDeveloperSettings,
    AndroidAllowNotifications,
    CopySelection,
    SelectAll,
    SearchToggle,
    PaletteToggle,
    SelectionHandle(SelectionHandle),
    SelectionBlockToggle,
    MobileKey(MobileKey),
    BroadcastToggle,
    ZoomToggle,
    FlowResume,
    PaletteCommand(String),
    HintPick(usize),
    HintOpen(usize),
    HintCopy(usize),
    HintPaste(usize),
    HintClose,
    OverlayItem(usize),
    OverlayClose,
    KeybarPage(u8),
    SelectionOpenUrl(String),
    SelectionOutputBlock,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    SelectionShare,
}

#[derive(Clone, Debug)]
pub struct HitBox {
    pub rect: Rect,
    pub action: HitAction,
    pub clip: Option<Rect>,
}

#[derive(Clone, Copy, Debug)]
pub struct GridGeom {
    pub origin_x: f32,
    pub origin_y: f32,
    pub cell_w: f32,
    pub cell_h: f32,
    pub cols: usize,
    pub rows: usize,
    pub clip: Rect,
}

#[derive(Default)]
pub struct UiState {
    pub settings_open: bool,
    pub settings_scroll: f32,
    pub max_settings_scroll: f32,
    pub theme_menu_open: bool,
    pub starship_menu_open: bool,
    /// Shell waiting for the user's install permission.
    pub shell_pending: Option<String>,
    /// Shell currently being installed in the background.
    pub shell_installing: Option<String>,
    /// Small status line at the bottom of the settings body: (text, is_error).
    pub settings_notice: Option<(String, bool)>,
    pub android_help: bool,
    pub hits: Vec<HitBox>,
    pub hover: Option<(f32, f32)>,
    pub drag_slider: Option<SliderKind>,
    pub grid: Option<GridGeom>,
    pub panel_rect: Option<Rect>,
    pub term_rect: Option<Rect>,
    pub topbar_rect: Option<Rect>,
    pub hover_tab: Option<usize>,
    pub tooltip_rect: Option<Rect>,
    pub tooltip_text: Option<(String, Rect)>,
    pub tooltip_above: bool,
    pub preedit: String,
    /// Whether the window is currently maximized (swaps maximize for restore).
    pub maximized: bool,
    /// Bitmask of window-control glyphs loaded from the system icon theme.
    pub window_icons: u8,
    /// Sticky on-screen modifiers for the Android key bar.
    pub mobile_ctrl: bool,
    pub mobile_alt: bool,
    pub mobile_ctrl_sticky: bool,
    pub mobile_alt_sticky: bool,
    pub mobile_super: bool,
    /// Current page (0..=2) of the Android key bar.
    pub mobile_keybar_page: u8,
    /// Last-drawn key bar rect (used for swipe gestures).
    pub keybar_rect: Option<Rect>,
    /// Whether the Android soft keyboard is currently requested.
    pub mobile_keyboard: bool,
    /// Whether the current surface actually supports transparency.
    pub transparent: bool,
    /// Short-lived status message: `(text, is_error)`.
    pub toast: Option<(String, bool)>,
}

impl UiState {
    pub fn hit_at(&self, x: f32, y: f32) -> Option<&HitBox> {
        self.hits
            .iter()
            .rev()
            .find(|hit| hit.rect.contains(x, y) && hit.clip.is_none_or(|clip| clip.contains(x, y)))
    }
}

#[derive(Default)]
pub struct MeasureCache {
    widths: HashMap<(String, u8, String, i32), f32>,
}

const MAX_MEASURE_CACHE: usize = 4096;

impl MeasureCache {
    pub fn width(
        &mut self,
        renderer: &mut Renderer,
        text: &str,
        family: FontFamily,
        size: f32,
    ) -> f32 {
        let (fam, font_name) = match family {
            FontFamily::Mono => (1u8, renderer.mono_family.clone()),
            FontFamily::Ui => (0u8, renderer.ui_family.clone()),
        };
        let key = (
            text.to_string(),
            fam,
            font_name,
            (size * 10.0).round() as i32,
        );
        if let Some(w) = self.widths.get(&key) {
            return *w;
        }
        let w = renderer.measure_text(text, family, size);
        if self.widths.len() >= MAX_MEASURE_CACHE {
            self.widths.clear();
        }
        self.widths.insert(key, w);
        w
    }
}

/// Space reserved for system bars / display cutouts around the surface.
#[derive(Clone, Copy, Debug, Default)]
pub struct Insets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

pub struct Layout {
    pub scale: f32,
    pub width: f32,
    pub height: f32,
    pub insets: Insets,
    /// Total height of the title bar plus the toolbar.
    pub topbar_h: f32,
    pub titlebar_h: f32,
    pub toolbar_h: f32,
    pub settings_overlay: bool,
    pub panel: Option<Rect>,
    pub term: Rect,
    pub font_px: f32,
    pub pad: f32,
    pub cell_w: f32,
    pub cell_h: f32,
    pub rtl: bool,
    pub corner_radius: f32,
    pub bg_alpha: f32,
    pub mobile: bool,
    /// Rect of the Android on-screen key bar (empty on desktop).
    pub keybar: Rect,
}

impl Layout {
    pub fn content_x(&self) -> f32 {
        self.insets.left
    }

    pub fn content_w(&self) -> f32 {
        (self.width - self.insets.left - self.insets.right).max(1.0)
    }
}

pub const TITLEBAR_BASE_H: f32 = 34.0;
pub const TOOLBAR_BASE_H: f32 = 40.0;
pub const KEYBAR_BASE_H: f32 = 44.0;

/// Heights of the two top bars: the window title bar (same colour as the page)
/// and the slightly lighter toolbar carrying tabs, new-tab and settings.
/// Android is fullscreen so it keeps only the toolbar row.
pub fn topbar_heights(scale: f32) -> (f32, f32) {
    if cfg!(target_os = "android") {
        (0.0, TOOLBAR_BASE_H * scale)
    } else {
        (TITLEBAR_BASE_H * scale, TOOLBAR_BASE_H * scale)
    }
}

fn titlebar_logo_rect(
    content_x: f32,
    content_w: f32,
    top: f32,
    title_h: f32,
    margin: f32,
    scale: f32,
    rtl: bool,
) -> Rect {
    let logo_sz = (title_h - 6.0 * scale).clamp(22.0 * scale, 30.0 * scale);
    let x = content_x
        + if rtl {
            content_w - margin - logo_sz
        } else {
            margin
        };
    let y = top + (title_h - logo_sz) * 0.5;
    Rect::new(x, y, logo_sz, logo_sz)
}

fn panel_and_term_rects(
    width: f32,
    height: f32,
    scale: f32,
    settings_open: bool,
    rtl: bool,
    insets: Insets,
) -> (bool, Option<Rect>, Rect) {
    let (title_h, tool_h) = topbar_heights(scale);
    let topbar_h = title_h + tool_h;
    let keybar_h = if cfg!(target_os = "android") {
        KEYBAR_BASE_H * scale
    } else {
        0.0
    };
    let content_x = insets.left;
    let content_w = (width - insets.left - insets.right).max(1.0);
    let top = insets.top + topbar_h;
    let body_h = (height - top - keybar_h - insets.bottom).max(1.0);
    let settings_w = (340.0 * scale).min(content_w * 0.92);
    let settings_overlay = content_w < 760.0 * scale;
    let panel = if settings_open {
        let x = content_x + if rtl { 0.0 } else { content_w - settings_w };
        Some(Rect::new(x, top, settings_w, body_h))
    } else {
        None
    };
    let term_w = if settings_open && !settings_overlay {
        content_w - settings_w
    } else {
        content_w
    };
    let term_x = if rtl && settings_open && !settings_overlay {
        content_x + settings_w
    } else {
        content_x
    };
    let term = Rect::new(term_x, top, term_w, body_h);
    (settings_overlay, panel, term)
}

/// Snap the layout font size and cell height to physical pixels so glyphs
/// and cell backgrounds share one crisp grid at every DPI scale.
fn snapped_layout_metrics(font_size: f32, scale: f32, line_height: f32) -> (f32, f32) {
    let font_px = (font_size * scale).round().max(6.0);
    let cell_h = (font_px * line_height).round().max(font_px);
    (font_px, cell_h)
}

/// Snap the measured monospace advance to the same integer pixel advance
/// that hinted shaping uses. `ceil()` would leave a one pixel gap per glyph
/// whenever the fractional advance is below .5 (for example 14px -> 8.4),
/// making ASCII runs drift out of their cells.
fn snapped_cell_width(probe: f32, font_px: f32) -> f32 {
    if probe.is_finite() && probe > 0.0 {
        probe.round().max(1.0)
    } else {
        (font_px * 0.6).round().max(1.0)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn compute_layout(
    renderer: &mut Renderer,
    width: f32,
    height: f32,
    scale: f32,
    config: &Config,
    settings_open: bool,
    rtl: bool,
    insets: Insets,
) -> Layout {
    let (titlebar_h, toolbar_h) = topbar_heights(scale);
    let topbar_h = titlebar_h + toolbar_h;
    let (font_px, cell_h) = snapped_layout_metrics(config.font_size, scale, config.line_height);
    let probe = renderer.measure_text("M", FontFamily::Mono, font_px);
    let cell_w = snapped_cell_width(probe, font_px);
    let pad = config.padding * scale;
    let (settings_overlay, panel, term) =
        panel_and_term_rects(width, height, scale, settings_open, rtl, insets);
    let mobile = cfg!(target_os = "android");
    let keybar_h = if mobile { KEYBAR_BASE_H * scale } else { 0.0 };
    let content_x = insets.left;
    let content_w = (width - insets.left - insets.right).max(1.0);
    Layout {
        scale,
        width,
        height,
        insets,
        topbar_h,
        titlebar_h,
        toolbar_h,
        settings_overlay,
        panel,
        term,
        font_px,
        pad,
        cell_w,
        cell_h,
        rtl,
        corner_radius: 12.0 * scale,
        bg_alpha: 1.0,
        mobile,
        keybar: Rect::new(
            content_x,
            height - insets.bottom - keybar_h,
            content_w,
            keybar_h,
        ),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

fn rgb_f32(rgb: [u8; 3]) -> [f32; 3] {
    [
        rgb[0] as f32 / 255.0,
        rgb[1] as f32 / 255.0,
        rgb[2] as f32 / 255.0,
    ]
}

pub fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
    ]
}

fn col(rgb: [u8; 3], alpha: f32) -> [f32; 4] {
    let c = rgb_f32(rgb);
    [c[0], c[1], c[2], alpha]
}

fn selection_colors(theme: &ThemeDef) -> ([u8; 3], [u8; 3]) {
    (
        hex_to_rgb(&theme.selection_background),
        hex_to_rgb(&theme.selection_foreground),
    )
}

#[derive(Clone, Copy)]
struct Colors {
    bg: [u8; 3],
    fg: [u8; 3],
    accent: [u8; 3],
    light: bool,
    panel_bg: [u8; 3],
    border: [f32; 4],
    control_bg: [f32; 4],
    control_bg_hover: [f32; 4],
    control_border: [f32; 4],
    track: [f32; 4],
    muted: [f32; 4],
    accent_bg: [f32; 4],
    window_border: [f32; 4],
}

impl Colors {
    fn new(theme: &ThemeDef) -> Self {
        let bg = hex_to_rgb(&theme.background);
        let fg = hex_to_rgb(&theme.foreground);
        let accent = hex_to_rgb(&theme.accent);
        let light = theme.light;
        let panel_bg = if light {
            mix_rgb(bg, [0, 0, 0], 0.045)
        } else {
            mix_rgb(bg, [0, 0, 0], 0.22)
        };
        Self {
            bg,
            fg,
            accent,
            light,
            panel_bg,
            border: if light {
                col([0, 0, 0], 0.10)
            } else {
                col([255, 255, 255], 0.10)
            },
            control_bg: if light {
                col([0, 0, 0], 0.045)
            } else {
                col([255, 255, 255], 0.04)
            },
            control_bg_hover: if light {
                col([0, 0, 0], 0.08)
            } else {
                col([255, 255, 255], 0.075)
            },
            control_border: if light {
                col([0, 0, 0], 0.13)
            } else {
                col([255, 255, 255], 0.11)
            },
            track: if light {
                col([0, 0, 0], 0.15)
            } else {
                col([255, 255, 255], 0.16)
            },
            muted: col(fg, 0.64),
            accent_bg: col(accent, 0.14),
            window_border: if light {
                col([0, 0, 0], 0.14)
            } else {
                col([255, 255, 255], 0.14)
            },
        }
    }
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

/// Draw the prompt separator lines and exit-code gutter pills in the left
/// padding next to each OSC 133 `A` prompt currently in view.
fn draw_prompt_gutter(
    builder: &mut FrameBuilder<'_>,
    term: &Terminal,
    ox: f32,
    oy: f32,
    term_rect: Rect,
    cols: usize,
    rows: usize,
    cell_w: f32,
    cell_h: f32,
    pad: f32,
    top_i64: i64,
    clip: Rect,
) {
    let marks = term.shell_marks();
    if marks.is_empty() {
        return;
    }
    let s = builder.s();
    let sep_h = (1.0 * s).max(1.0);
    let sep_color = col(builder.colors.fg, 0.10);
    let pill_w = (3.0 * s).max(1.0);
    let gutter_x = term_rect.x + (pad - pill_w).max(0.0) * 0.5;
    let pill_h = (cell_h - 4.0 * s).max(2.0);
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
        let sep_y = row_y - sep_h;
        if sep_y + sep_h >= clip.y && sep_y <= clip.bottom() {
            builder.quad(ox, sep_y, cols as f32 * cell_w, sep_h, sep_color);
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
enum RunKind {
    Ascii,
    Cell,
    Rtl,
}

struct TermRun {
    start: usize,
    end: usize,
    kind: RunKind,
    text: String,
    color: [f32; 4],
    bold: bool,
    italic: bool,
}

/// Arabic, Hebrew, Syriac, Thaana, NKo and the Arabic presentation forms.
fn is_rtl_char(ch: char) -> bool {
    matches!(ch as u32,
        0x0590..=0x08FF
        | 0xFB1D..=0xFDFF
        | 0xFE70..=0xFEFF
        | 0x10800..=0x10FFF
        | 0x1E800..=0x1EFFF)
}

/// Compute a per-column mask for RTL paragraph runs on one terminal line.
///
/// Terminal cells store text in logical order. `unicode-bidi` resolves the
/// direction of spaces and punctuation, and everything between the first and
/// last RTL letter of a phrase is shaped as one RTL run so words, digits and
/// spaces reorder together. Leading/trailing blank grid cells stay excluded
/// so they cannot shift the phrase or extend the clip rectangle across the row.
fn rtl_run_mask(cells: &[Option<char>]) -> Vec<bool> {
    let mut mask = vec![false; cells.len()];
    let mut text = String::new();
    let mut offsets: Vec<Option<usize>> = vec![None; cells.len()];
    for (idx, cell) in cells.iter().enumerate() {
        if let Some(ch) = cell {
            offsets[idx] = Some(text.len());
            text.push(*ch);
        }
    }
    let mut first = None;
    let mut last = None;
    for (idx, cell) in cells.iter().enumerate() {
        if cell.is_some_and(is_rtl_char) {
            first.get_or_insert(idx);
            last = Some(idx);
        }
    }
    let (Some(first), Some(last)) = (first, last) else {
        return mask;
    };
    for slot in mask.iter_mut().take(last + 1).skip(first) {
        *slot = true;
    }
    // A strong LTR letter ends the mixed phrase; digits, punctuation and
    // non-RTL letters such as Arabic numerals stay attached to the RTL run.
    // Whitespace is only included when it sits between two included cells.
    let bidi = BidiInfo::new(&text, None);
    let strong_ltr = |idx: usize| -> bool {
        offsets[idx]
            .and_then(|offset| bidi.original_classes.get(offset))
            .is_some_and(|class| *class == BidiClass::L)
    };
    let attaches = |idx: usize| -> bool {
        cells[idx].is_some_and(|ch| ch != ' ') && !strong_ltr(idx)
    };
    let mut right = last;
    loop {
        let mut probe = right + 1;
        while probe < cells.len() && cells[probe] == Some(' ') {
            probe += 1;
        }
        if probe < cells.len() && attaches(probe) {
            for slot in mask.iter_mut().take(probe + 1).skip(right + 1) {
                *slot = true;
            }
            right = probe;
        } else {
            break;
        }
    }
    let mut left = first;
    loop {
        let mut probe = left;
        while probe > 0 && cells[probe - 1] == Some(' ') {
            probe -= 1;
        }
        if probe > 0 && attaches(probe - 1) {
            for slot in mask.iter_mut().take(left).skip(probe - 1) {
                *slot = true;
            }
            left = probe - 1;
        } else {
            break;
        }
    }
    mask
}

#[derive(Clone, Copy, Debug)]
pub struct SearchMatch {
    pub abs_row: u64,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy)]
pub struct PaneView<'a> {
    pub tab_id: usize,
    pub term: &'a Terminal,
    pub rect: Rect,
    pub selection: Option<Selection>,
    pub focused: bool,
    pub broadcast: bool,
    pub flow_paused: bool,
    pub bell_flash: bool,
}

#[derive(Clone, Debug)]
pub struct SplitHandleUi {
    pub path: Vec<bool>,
    pub columns: bool,
    pub area: Rect,
    pub rect: Rect,
}

pub struct SearchOverlay {
    pub query: String,
    pub case_sensitive: bool,
    pub regex: bool,
    pub whole_word: bool,
    pub count: usize,
    pub current: usize,
}

pub struct PaletteOverlay {
    pub query: String,
    pub items: Vec<String>,
    pub selected: usize,
    pub rename: bool,
}

#[derive(Clone, Debug)]
pub struct HintBadge {
    pub label: String,
    pub row: usize,
    pub col: usize,
}

pub struct HintsOverlay {
    pub badges: Vec<HintBadge>,
    pub filter: String,
    pub picked: Option<usize>,
}

pub struct ListOverlayItem {
    pub label: String,
    pub sub: String,
}

pub struct ListOverlay {
    pub title: String,
    pub query: String,
    pub placeholder: String,
    pub items: Vec<ListOverlayItem>,
    pub selected: usize,
}

#[derive(Clone, Debug)]
struct DropdownItem {
    id: String,
    label: String,
    sub: String,
    swatches: [String; 4],
}

/// Place a dropdown menu below its button, flipping above when the body is
/// too short, and keep it inside the scrollable body rect.
fn dropdown_menu_rect(button: Rect, item_count: usize, body: Rect, s: f32) -> Rect {
    let pad = 4.0 * s;
    let item_h = 30.0 * s;
    let menu_h = item_count as f32 * item_h + pad * 2.0;
    let gap = 4.0 * s;
    let bounds = body.inset(0.0, 4.0 * s);
    let below = button.bottom() + gap;
    let above = button.y - gap - menu_h;
    let top = if below + menu_h <= bounds.bottom() {
        below
    } else if above >= bounds.y {
        above
    } else {
        (bounds.bottom() - menu_h).max(bounds.y)
    };
    Rect::new(button.x, top, button.w, menu_h)
}

pub struct FrameOverlays<'a> {
    pub search: Option<SearchOverlay>,
    pub palette: Option<PaletteOverlay>,
    pub paste_confirm: bool,
    pub clipboard_read_confirm: bool,
    pub search_matches: &'a [SearchMatch],
    pub search_current: Option<usize>,
    pub split_handles: &'a [SplitHandleUi],
    /// Visible selection of the focused pane, relative to the viewport.
    pub selection: Option<Selection>,
    pub selection_extras: &'a [(String, HitAction)],
    pub hints: Option<HintsOverlay>,
    pub list: Option<ListOverlay>,
    pub broadcast: bool,
    pub zoomed: bool,
}

pub struct FrameBuilder<'a> {
    pub renderer: &'a mut Renderer,
    pub scene: &'a mut Scene,
    pub measure: &'a mut MeasureCache,
    pub layout: Layout,
    pub lang: Lang,
    pub config: &'a Config,
    pub presets: &'a PresetFile,
    pub theme: &'a ThemeDef,
    pub ui: &'a mut UiState,
    pub tabs: &'a [TabInfo<'a>],
    pub active: usize,
    pub panes: &'a [PaneView<'a>],
    pub blink_on: bool,
    pub overlays: FrameOverlays<'a>,
    colors: Colors,
    new_hits: Vec<HitBox>,
    quad_clip: Option<Rect>,
    ui_layer: bool,
    /// When true, quads/text go to the top-most overlay pass so dropdowns and
    /// modals cover the UI text painted underneath them.
    overlay_layer: bool,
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

    fn s(&self) -> f32 {
        self.layout.scale
    }

    fn msg(&self) -> &'static crate::i18n::Msg {
        messages(self.lang)
    }

    fn measure_w(&mut self, text: &str, family: FontFamily, size: f32) -> f32 {
        self.measure.width(self.renderer, text, family, size)
    }

    fn elide(&mut self, text: &str, family: FontFamily, size: f32, max_w: f32) -> String {
        if max_w <= 0.0 {
            return String::new();
        }
        if self.measure_w(text, family, size) <= max_w {
            return text.to_string();
        }
        let mut out = String::new();
        for ch in text.chars() {
            let mut candidate = out.clone();
            candidate.push(ch);
            candidate.push('…');
            if self.measure_w(&candidate, family, size) > max_w {
                break;
            }
            out.push(ch);
        }
        out.push('…');
        out
    }

    fn wrap_text(
        &mut self,
        text: &str,
        family: FontFamily,
        size: f32,
        max_w: f32,
    ) -> Vec<String> {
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
            self.draw_palette();
        }
        if self.overlays.list.is_some() {
            self.draw_list_overlay();
        }
        if self.overlays.paste_confirm {
            self.draw_paste_modal();
        }
        if self.overlays.clipboard_read_confirm {
            self.draw_clipboard_read_modal();
        }
        if self.ui.shell_pending.is_some() || self.ui.shell_installing.is_some() {
            self.overlay_layer = true;
            self.draw_shell_modal(full);
            self.overlay_layer = false;
        }
        if self.ui.android_help {
            self.overlay_layer = true;
            self.draw_android_help_modal(full);
            self.overlay_layer = false;
        }
        self.draw_tooltip();
        self.draw_toast();
        self.ui_layer = false;
        // Rounded window outline.
        let border_w = 1.0 * self.s();
        let radius = self.layout.corner_radius;
        self.scene.overlay(
            Quad::rect(0.0, 0.0, self.layout.width, self.layout.height, [0.0; 4])
                .rounded(radius)
                .bordered(border_w, self.colors.window_border),
        );
        self.ui.hits = std::mem::take(&mut self.new_hits);
    }

    fn draw_topbar(&mut self) {
        let s = self.s();
        let ox = self.layout.content_x();
        let w = self.layout.content_w();
        let title_h = self.layout.titlebar_h;
        let top = self.layout.insets.top;
        let tool_y = top + title_h;
        let tool_h = self.layout.toolbar_h;
        let h = self.layout.topbar_h;
        let c = self.colors;
        let rtl = self.layout.rtl;

        let mobile = self.layout.mobile;
        self.ui.topbar_rect = Some(Rect::new(ox, top, w, h));
        // First bar: the window title bar shares the terminal page colour.
        if !mobile {
            self.quad(ox, top, w, title_h, col(c.bg, self.layout.bg_alpha));
        }
        // Second bar: tools, settings and tabs sit on a slightly lighter strip.
        let tool_bg = if c.light {
            mix_rgb(c.bg, [255, 255, 255], 0.35)
        } else {
            mix_rgb(c.bg, [255, 255, 255], 0.075)
        };
        self.quad(ox, tool_y, w, tool_h, col(tool_bg, self.layout.bg_alpha));
        self.quad(ox, top + h - 1.0 * s, w, 1.0 * s, c.control_border);

        let margin = 10.0 * s;

        // ── Title bar: icon mark + window controls ──────
        if !mobile {
            let logo = titlebar_logo_rect(ox, w, top, title_h, margin, s, rtl);
            self.scene.images.push(ImageDraw {
                image_id: LOGO_SMALL_ID as u64,
                x: logo.x,
                y: logo.y,
                w: logo.w,
                h: logo.h,
                uv: [0.0, 0.0, 1.0, 1.0],
                alpha: 1.0,
                clip: [0.0, 0.0, self.layout.width, self.layout.height],
            });

            // Window controls match the desktop: KDE decorations paint their
            // own Breeze/Vinyl vector buttons (Aurorae assets load as images),
            // while GTK/GNOME desktops use the active icon theme. The 20-unit
            // button, 4-unit gap and 4-unit edge margin match the Breeze/Vinyl
            // titlebar metrics; hover paints the themed circle (red for close)
            // and swaps in the knocked-out glyph.
            let ctrl_sz = 20.0 * s;
            let ctrl_gap = 4.0 * s;
            let controls_w = ctrl_sz * 3.0 + ctrl_gap * 2.0;
            let controls_x = ox
                + if rtl {
                    4.0 * s
                } else {
                    w - 4.0 * s - controls_w
                };
            let ctrl_y = top + (title_h - ctrl_sz) * 0.5;
            let unit = ctrl_sz / 20.0;
            let stroke = 1.01 * unit;
            let maximized = self.ui.maximized;
            let icon_flags = self.ui.window_icons;
            let msg = self.msg();
            let actions = [HitAction::WinMin, HitAction::WinMax, HitAction::WinClose];
            for (i, action) in actions.iter().enumerate() {
                let bx = controls_x + i as f32 * (ctrl_sz + ctrl_gap);
                let rect = Rect::new(bx, ctrl_y, ctrl_sz, ctrl_sz);
                let is_close = i == 2;
                let hovered = self.hovered(&rect);
                let label = match i {
                    0 => msg.minimize,
                    1 if maximized => msg.restore,
                    1 => msg.maximize,
                    _ => msg.close,
                };
                if hovered {
                    self.tooltip_under(rect, label);
                }
                let (img_id, hover_id, has_icon) = match (i, maximized) {
                    (0, _) => (
                        WIN_MIN_ID,
                        WIN_MIN_HOVER_ID,
                        icon_flags & ICON_FLAG_MIN != 0,
                    ),
                    (1, true) => (
                        WIN_RESTORE_ID,
                        WIN_RESTORE_HOVER_ID,
                        icon_flags & ICON_FLAG_RESTORE != 0,
                    ),
                    (1, false) => (
                        WIN_MAX_ID,
                        WIN_MAX_HOVER_ID,
                        icon_flags & ICON_FLAG_MAX != 0,
                    ),
                    _ => (
                        WIN_CLOSE_ID,
                        WIN_CLOSE_HOVER_ID,
                        icon_flags & ICON_FLAG_CLOSE != 0,
                    ),
                };
                let (glyph, fill) = if hovered {
                    let fill = if is_close {
                        [218.0 / 255.0, 68.0 / 255.0, 83.0 / 255.0, 1.0]
                    } else {
                        col(self.colors.fg, 1.0)
                    };
                    (col(self.colors.bg, 1.0), Some(fill))
                } else {
                    (col(self.colors.fg, 0.9), None)
                };
                let cx = rect.center_x();
                let cy = rect.center_y();
                let radius = 9.0 * unit;
                if let Some(fill) = fill {
                    self.rounded(
                        cx - radius,
                        cy - radius,
                        radius * 2.0,
                        radius * 2.0,
                        radius,
                        fill,
                    );
                }
                if has_icon {
                    self.scene.images.push(ImageDraw {
                        image_id: if hovered { hover_id } else { img_id } as u64,
                        x: rect.x,
                        y: rect.y,
                        w: rect.w,
                        h: rect.h,
                        uv: [0.0, 0.0, 1.0, 1.0],
                        alpha: 1.0,
                        clip: [0.0, 0.0, self.layout.width, self.layout.height],
                    });
                } else {
                    // Breeze's 0..18 symbol coordinates map onto the centre.
                    let pt = |px: f32, py: f32| (cx + (px - 9.0) * unit, cy + (py - 9.0) * unit);
                    let mut seg = |a: (f32, f32), b: (f32, f32)| {
                        let (x1, y1) = pt(a.0, a.1);
                        let (x2, y2) = pt(b.0, b.1);
                        self.line(x1, y1, x2, y2, stroke, glyph);
                    };
                    match i {
                        0 => {
                            seg((4.0, 7.0), (9.0, 12.0));
                            seg((9.0, 12.0), (14.0, 7.0));
                        }
                        1 if maximized => {
                            for (a, b) in [
                                ((4.0, 9.0), (9.0, 4.0)),
                                ((9.0, 4.0), (14.0, 9.0)),
                                ((14.0, 9.0), (9.0, 14.0)),
                                ((9.0, 14.0), (4.0, 9.0)),
                            ] {
                                seg(a, b);
                            }
                        }
                        1 => {
                            seg((4.0, 11.0), (9.0, 6.0));
                            seg((9.0, 6.0), (14.0, 11.0));
                        }
                        _ => {
                            seg((5.0, 5.0), (13.0, 13.0));
                            seg((13.0, 5.0), (5.0, 13.0));
                        }
                    }
                }
                self.register(rect, action.clone(), None);
            }
        }

        // ── Toolbar: settings, new tab and tabs ─────
        let icon_btn = (tool_h - 6.0 * s).clamp(22.0 * s, 30.0 * s);
        let btn_y = tool_y + (tool_h - icon_btn) * 0.5;

        // Settings toggle.
        let settings_x = ox + if rtl { margin } else { w - margin - icon_btn };
        let settings_rect = Rect::new(settings_x, btn_y, icon_btn, icon_btn);
        let settings_hover = self.hovered(&settings_rect);
        if self.ui.settings_open {
            self.rounded(
                settings_rect.x,
                settings_rect.y,
                settings_rect.w,
                settings_rect.h,
                8.0 * s,
                self.colors.accent_bg,
            );
        } else if settings_hover {
            self.rounded(
                settings_rect.x,
                settings_rect.y,
                settings_rect.w,
                settings_rect.h,
                8.0 * s,
                self.colors.control_bg_hover,
            );
        }
        let icon_color = if self.ui.settings_open {
            col(self.colors.accent, 1.0)
        } else if settings_hover {
            col(self.colors.fg, 1.0)
        } else {
            self.colors.muted
        };
        // Sliders icon: three lines with knobs.
        let cx = settings_rect.center_x();
        let cy = settings_rect.center_y();
        let line_w = 13.0 * s;
        let knobs = [-3.0f32, 2.0, -1.0];
        for (i, k) in knobs.iter().enumerate() {
            let ly = cy - 4.5 * s + i as f32 * 4.5 * s;
            self.rounded(
                cx - line_w * 0.5,
                ly - 0.75 * s,
                line_w,
                1.5 * s,
                0.75 * s,
                icon_color,
            );
            let kx = cx + *k * s;
            self.rounded(
                kx - 2.0 * s,
                ly - 2.0 * s,
                4.0 * s,
                4.0 * s,
                2.0 * s,
                icon_color,
            );
        }
        if settings_hover {
            let label = self.msg().settings;
            self.tooltip_under(settings_rect, label);
        }
        self.register(settings_rect, HitAction::SettingsToggle, None);

        // New tab button.
        let new_x = if rtl {
            settings_x + icon_btn + 4.0 * s
        } else {
            settings_x - 4.0 * s - icon_btn
        };
        let new_rect = Rect::new(new_x, btn_y, icon_btn, icon_btn);
        let new_hover = self.hovered(&new_rect);
        if new_hover {
            self.rounded(
                new_rect.x,
                new_rect.y,
                new_rect.w,
                new_rect.h,
                8.0 * s,
                self.colors.control_bg_hover,
            );
        }
        let plus_color = if new_hover {
            col(self.colors.fg, 1.0)
        } else {
            self.colors.muted
        };
        let pcx = new_rect.center_x();
        let pcy = new_rect.center_y();
        self.rounded(
            pcx - 6.0 * s,
            pcy - 0.9 * s,
            12.0 * s,
            1.8 * s,
            0.9 * s,
            plus_color,
        );
        self.rounded(
            pcx - 0.9 * s,
            pcy - 6.0 * s,
            1.8 * s,
            12.0 * s,
            0.9 * s,
            plus_color,
        );
        if new_hover {
            let label = self.msg().new_tab;
            self.tooltip_under(new_rect, label);
        }
        self.register(new_rect, HitAction::NewTab, None);

        // Android has no hardware shortcuts, so give touch users direct access
        // to scrollback search and the command palette in the toolbar.
        let mut last_icon_x = new_x;
        if mobile {
            let btn_gap = 4.0 * s;
            let search_x = if rtl {
                last_icon_x + icon_btn + btn_gap
            } else {
                last_icon_x - btn_gap - icon_btn
            };
            let search_rect = Rect::new(search_x, btn_y, icon_btn, icon_btn);
            let search_hover = self.hovered(&search_rect);
            if self.overlays.search.is_some() {
                self.rounded(
                    search_rect.x,
                    search_rect.y,
                    search_rect.w,
                    search_rect.h,
                    8.0 * s,
                    self.colors.accent_bg,
                );
            } else if search_hover {
                self.rounded(
                    search_rect.x,
                    search_rect.y,
                    search_rect.w,
                    search_rect.h,
                    8.0 * s,
                    self.colors.control_bg_hover,
                );
            }
            let color = if self.overlays.search.is_some() {
                col(self.colors.accent, 1.0)
            } else if search_hover {
                col(self.colors.fg, 1.0)
            } else {
                self.colors.muted
            };
            let cx = search_rect.center_x() - 1.5 * s;
            let cy = search_rect.center_y() - 1.5 * s;
            let radius = 4.6 * s;
            self.bordered(
                cx - radius,
                cy - radius,
                radius * 2.0,
                radius * 2.0,
                radius,
                [0.0, 0.0, 0.0, 0.0],
                1.7 * s,
                color,
            );
            self.line(
                cx + radius * 0.72,
                cy + radius * 0.72,
                cx + radius * 1.75 + 1.6 * s,
                cy + radius * 1.75 + 1.6 * s,
                1.7 * s,
                color,
            );
            self.register(search_rect, HitAction::SearchToggle, None);
            last_icon_x = search_x;

            let palette_x = if rtl {
                last_icon_x + icon_btn + btn_gap
            } else {
                last_icon_x - btn_gap - icon_btn
            };
            let palette_rect = Rect::new(palette_x, btn_y, icon_btn, icon_btn);
            let palette_hover = self.hovered(&palette_rect);
            if self.overlays.palette.is_some() {
                self.rounded(
                    palette_rect.x,
                    palette_rect.y,
                    palette_rect.w,
                    palette_rect.h,
                    8.0 * s,
                    self.colors.accent_bg,
                );
            } else if palette_hover {
                self.rounded(
                    palette_rect.x,
                    palette_rect.y,
                    palette_rect.w,
                    palette_rect.h,
                    8.0 * s,
                    self.colors.control_bg_hover,
                );
            }
            let color = if self.overlays.palette.is_some() {
                col(self.colors.accent, 1.0)
            } else if palette_hover {
                col(self.colors.fg, 1.0)
            } else {
                self.colors.muted
            };
            let lw = 13.0 * s;
            let lx = palette_rect.center_x() - lw * 0.5;
            for i in 0..3 {
                let ly = palette_rect.center_y() - 4.5 * s + i as f32 * 4.5 * s;
                self.rounded(lx, ly - 1.0 * s, lw, 2.0 * s, 1.0 * s, color);
            }
            self.register(palette_rect, HitAction::PaletteToggle, None);
            last_icon_x = palette_x;
        }

        // Broadcast / zoom status pills sit beside the tab strip and shrink
        // the strip so long tab titles do not collide with them.
        let mut tabs_left = if rtl {
            last_icon_x + icon_btn + 8.0 * s
        } else {
            ox + margin
        };
        let mut tabs_right = if rtl {
            ox + w - margin
        } else {
            last_icon_x - 8.0 * s
        };
        {
            let mut pills: Vec<(String, [u8; 3], HitAction)> = Vec::new();
            if self.overlays.broadcast {
                pills.push((
                    self.msg().broadcast_label.to_string(),
                    [245, 158, 11],
                    HitAction::BroadcastToggle,
                ));
            }
            if self.overlays.zoomed {
                pills.push((
                    "ZOOM".to_string(),
                    self.colors.accent,
                    HitAction::ZoomToggle,
                ));
            }
            let pill_h = 24.0 * s;
            let pill_y = tool_y + (tool_h - pill_h) * 0.5;
            let pill_font = 10.5 * s;
            let pill_gap = 6.0 * s;
            for (label, rgb, action) in pills {
                let tw = self.measure_w(&label, FontFamily::Ui, pill_font);
                let pw = tw + 16.0 * s;
                let px = if rtl {
                    tabs_right - pw
                } else {
                    tabs_left
                };
                self.bordered(
                    px,
                    pill_y,
                    pw,
                    pill_h,
                    6.0 * s,
                    col(rgb, 0.18),
                    1.0 * s,
                    col(rgb, 0.85),
                );
                self.text(
                    px + 8.0 * s,
                    pill_y + (pill_h - pill_font * 1.35) * 0.5,
                    pill_font,
                    col(rgb, 1.0),
                    FontFamily::Ui,
                    &label,
                    true,
                    Some((px, pill_y, px + pw, pill_y + pill_h)),
                );
                self.register(Rect::new(px, pill_y, pw, pill_h), action, None);
                if rtl {
                    tabs_right -= pw + pill_gap;
                } else {
                    tabs_left += pw + pill_gap;
                }
            }
        }
        let tabs_region = Rect::new(tabs_left, tool_y, (tabs_right - tabs_left).max(0.0), tool_h);
        self.draw_tabs(tabs_region);
    }

    fn draw_tabs(&mut self, region: Rect) {
        let s = self.s();
        let n = self.tabs.len();
        if n == 0 || region.w <= 0.0 {
            self.ui.hover_tab = None;
            return;
        }
        let gap = 4.0 * s;
        let title_size = 12.0 * s;
        let close_w = 17.0 * s;
        let pad_l = 9.0 * s;
        let pad_r = 6.0 * s;
        let icon_w = 14.0 * s;
        let icon_gap = 6.0 * s;
        let max_w = 190.0 * s;
        let mut natural: Vec<f32> = Vec::with_capacity(n);
        for tab in self.tabs {
            let tw = self.measure_w(tab.title, FontFamily::Ui, title_size);
            let mut status_w = 0.0;
            if tab.has_bell_badge {
                status_w += 9.0 * s;
            }
            if tab.has_unread_activity {
                status_w += 9.0 * s;
            }
            if tab.silence_alert {
                status_w += 9.0 * s;
            }
            if tab.read_only {
                status_w += 13.0 * s;
            }
            let w = (pad_l
                + icon_w
                + icon_gap
                + tw
                + status_w
                + 4.0 * s
                + close_w
                + pad_r)
                .clamp(84.0 * s, max_w);
            natural.push(w);
        }
        let total_gap = gap * (n.saturating_sub(1)) as f32;
        let avail = (region.w - total_gap).max(0.0);
        let natural_sum: f32 = natural.iter().sum();
        let tab_w = if natural_sum <= avail {
            None
        } else {
            Some((avail / n as f32).max(56.0 * s))
        };

        let tab_h = 30.0 * s;
        let ty = region.y + (region.h - tab_h) * 0.5;
        let mut x = region.x;
        let mut hover_tab = None;
        for i in 0..n {
            let w = tab_w.unwrap_or(natural[i]).min(max_w);
            if x + w > region.right() + 0.5 {
                break;
            }
            let rect = Rect::new(x, ty, w, tab_h);
            let active = i == self.active;
            let hovered = self.hovered(&rect);
            if hovered {
                hover_tab = Some(i);
            }
            let c = self.colors;
            if active {
                let bg = c.accent_bg;
                let border = col(c.accent, 0.27);
                self.bordered(rect.x, rect.y, rect.w, rect.h, 9.0 * s, bg, 1.0 * s, border);
            } else if hovered {
                let bg = c.control_bg_hover;
                self.rounded(rect.x, rect.y, rect.w, rect.h, 9.0 * s, bg);
            }
            let fg = if active {
                col(self.colors.fg, 1.0)
            } else if hovered {
                col(self.colors.fg, 0.9)
            } else {
                self.colors.muted
            };
            if let Some(rgb) = self.tabs[i].tab_color {
                self.rounded(
                    rect.x + 3.0 * s,
                    rect.y + 6.0 * s,
                    3.0 * s,
                    (rect.h - 12.0 * s).max(4.0 * s),
                    1.5 * s,
                    col(rgb, 0.95),
                );
            }
            let mut status_w = 0.0;
            if self.tabs[i].has_bell_badge {
                status_w += 9.0 * s;
            }
            if self.tabs[i].has_unread_activity {
                status_w += 9.0 * s;
            }
            if self.tabs[i].silence_alert {
                status_w += 9.0 * s;
            }
            if self.tabs[i].read_only {
                status_w += 13.0 * s;
            }
            // Folder icon.
            let fx = rect.x + pad_l;
            let fy = rect.center_y() - 5.0 * s;
            let folder = if active {
                col(self.colors.accent, 0.95)
            } else {
                col(self.colors.fg, 0.62)
            };
            self.rounded(fx + 5.0 * s, fy, 6.0 * s, 3.0 * s, 1.0 * s, folder);
            self.rounded(fx, fy + 2.0 * s, 13.0 * s, 8.0 * s, 2.0 * s, folder);
            // Title.
            let tx = fx + icon_w + icon_gap;
            let title_avail =
                (rect.right() - close_w - pad_r - 2.0 * s - status_w - tx).max(0.0);
            let clip = Rect::new(tx - 1.0, rect.y, title_avail + 2.0, rect.h);
            let _ = title_avail;
            let fallback = self.msg().default_tab;
            let title = if self.tabs[i].title.is_empty() {
                fallback
            } else {
                self.tabs[i].title
            };
            let text_y = rect.y + (tab_h - title_size * 1.35) * 0.5;
            self.text(
                tx,
                text_y,
                title_size,
                fg,
                FontFamily::Ui,
                title,
                active,
                Some(clip.tuple()),
            );
            // Status dots sit between the title and the close button.
            let mut dot_x = rect.right() - pad_r - close_w - 4.0 * s;
            let dot_cy = rect.center_y();
            let dot_r = 3.0 * s;
            let status = [
                (self.tabs[i].has_bell_badge, [245, 158, 11]),
                (self.tabs[i].has_unread_activity, [96, 165, 250]),
                (self.tabs[i].silence_alert, [192, 132, 252]),
            ];
            for (shown, rgb) in status {
                if !shown {
                    continue;
                }
                dot_x -= dot_r;
                self.rounded(
                    dot_x - dot_r,
                    dot_cy - dot_r,
                    dot_r * 2.0,
                    dot_r * 2.0,
                    dot_r,
                    col(rgb, 0.98),
                );
                dot_x -= dot_r + 2.0 * s;
            }
            if self.tabs[i].read_only {
                let lw = 8.0 * s;
                let lx = dot_x - lw;
                let ly = rect.center_y() - 5.0 * s;
                let lock_col = col(self.colors.fg, 0.8);
                self.bordered(
                    lx + 1.5 * s,
                    ly,
                    lw - 3.0 * s,
                    5.0 * s,
                    2.0 * s,
                    [0.0, 0.0, 0.0, 0.0],
                    1.3 * s,
                    lock_col,
                );
                self.rounded(lx, ly + 3.5 * s, lw, 5.5 * s, 1.3 * s, lock_col);
            }
            // Close button.
            let close_rect = Rect::new(
                rect.right() - pad_r - close_w,
                rect.center_y() - close_w * 0.5,
                close_w,
                close_w,
            );
            let close_hover = self.hovered(&close_rect);
            if close_hover {
                self.rounded(
                    close_rect.x,
                    close_rect.y,
                    close_rect.w,
                    close_rect.h,
                    5.0 * s,
                    col(self.colors.accent, 0.2),
                );
            }
            let close_color = if close_hover || active || hovered {
                col(self.colors.fg, 0.9)
            } else {
                col(self.colors.fg, 0.5)
            };
            self.text_aligned(
                close_rect,
                "×",
                12.0 * s,
                close_color,
                FontFamily::Ui,
                false,
                Align::Center,
                None,
            );
            if close_hover {
                let label = self.msg().close_tab;
                self.tooltip_under(close_rect, label);
            }
            self.register(rect, HitAction::SelectTab(i), Some(region));
            self.register(close_rect, HitAction::CloseTab(i), Some(region));
            x += w + gap;
        }
        self.ui.hover_tab = hover_tab;
        if let Some(i) = hover_tab {
            if let Some(tab) = self.tabs.get(i) {
                let path = tab.cwd;
                let close_under = self
                    .ui
                    .tooltip_text
                    .as_ref()
                    .is_some_and(|(label, _)| *label == self.msg().close_tab);
                if !path.is_empty() && !close_under {
                    // Compute rect position again.
                    let mut tx = region.x;
                    for natural_w in natural.iter().take(i) {
                        let w = tab_w.unwrap_or(*natural_w).min(max_w);
                        tx += w + gap;
                    }
                    let tw = self.measure_w(path, FontFamily::Ui, 11.0 * s);
                    let max_tw = 420.0 * s;
                    let label = if tw > max_tw {
                        let mut clipped = path.to_string();
                        while !clipped.is_empty()
                            && self.measure_w(&clipped, FontFamily::Ui, 11.0 * s) > max_tw
                        {
                            clipped.remove(0);
                        }
                        format!("…{}", clipped)
                    } else {
                        path.to_string()
                    };
                    let lw = self.measure_w(&label, FontFamily::Ui, 11.0 * s);
                    let tip_w = lw + 18.0 * s;
                    let tip_h = 24.0 * s;
                    let mut tip_x = tx;
                    if tip_x + tip_w > self.layout.width - 6.0 * s {
                        tip_x = (self.layout.width - 6.0 * s - tip_w).max(6.0 * s);
                    }
                    let tip = Rect::new(
                        tip_x,
                        self.layout.insets.top + self.layout.topbar_h + 6.0 * s,
                        tip_w,
                        tip_h,
                    );
                    self.ui.tooltip_rect = Some(tip);
                    self.ui.tooltip_above = false;
                    self.ui.tooltip_text = Some((label, tip));
                }
            }
        }
    }

    fn tooltip_under(&mut self, anchor: Rect, label: &str) {
        self.ui.tooltip_above = false;
        self.show_tooltip(anchor, label);
    }

    fn show_tooltip(&mut self, anchor: Rect, label: &str) {
        let s = self.s();
        let size = 11.0 * s;
        let max_w = 420.0 * s;
        let w = self.measure_w(label, FontFamily::Ui, size);
        let shown = if w > max_w {
            let mut clipped = label.to_string();
            while !clipped.is_empty() && self.measure_w(&clipped, FontFamily::Ui, size) > max_w {
                let mut chars = clipped.chars();
                chars.next();
                clipped = chars.as_str().to_string();
            }
            format!("…{}", clipped)
        } else {
            label.to_string()
        };
        let lw = self.measure_w(&shown, FontFamily::Ui, size);
        let tip_w = lw + 18.0 * s;
        let tip_h = 24.0 * s;
        let tip_x = (anchor.x + anchor.w * 0.5 - tip_w * 0.5)
            .clamp(6.0 * s, (self.layout.width - 6.0 * s - tip_w).max(6.0 * s));
        let tip_y = if self.ui.tooltip_above {
            (anchor.y - tip_h - 6.0 * s).max(6.0 * s)
        } else {
            anchor.bottom() + 6.0 * s
        };
        let tip = Rect::new(tip_x, tip_y, tip_w, tip_h);
        self.ui.tooltip_rect = Some(tip);
        self.ui.tooltip_text = Some((shown, tip));
    }

    fn draw_tooltip(&mut self) {
        let Some((label, rect)) = self.ui.tooltip_text.take() else {
            return;
        };
        let s = self.s();
        let tip_bg = if self.colors.light {
            [238.0 / 255.0, 242.0 / 255.0, 248.0 / 255.0, 1.0]
        } else {
            [18.0 / 255.0, 26.0 / 255.0, 36.0 / 255.0, 0.98]
        };
        self.bordered(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            7.0 * s,
            tip_bg,
            1.0 * s,
            self.colors.control_border,
        );
        let size = 11.0 * s;
        let text_y = rect.y + (rect.h - size * 1.35) * 0.5;
        let clip = rect.inset(4.0 * s, 0.0);
        self.text(
            rect.x + 9.0 * s,
            text_y,
            size,
            col(self.colors.fg, 0.92),
            FontFamily::Ui,
            &label,
            false,
            Some(clip.tuple()),
        );
    }

    /// Android bottom accessory row: sticky modifiers, arrows and clipboard.
    fn draw_keybar(&mut self) {
        let s = self.s();
        let bar = self.layout.keybar;
        if bar.h <= 0.0 {
            return;
        }
        let c = self.colors;
        let tool_bg = if c.light {
            mix_rgb(c.bg, [255, 255, 255], 0.35)
        } else {
            mix_rgb(c.bg, [255, 255, 255], 0.06)
        };
        self.quad(bar.x, bar.y, bar.w, bar.h, col(tool_bg, 1.0));
        self.quad(bar.x, bar.y, bar.w, 1.0 * s, c.control_border);

        let msg = self.msg();
        let page = self.ui.mobile_keybar_page % 3;
        let keys: Vec<(MobileKey, &str)> = match page {
            0 => vec![
                (MobileKey::Esc, "Esc"),
                (MobileKey::Ctrl, "Ctrl"),
                (MobileKey::Alt, "Alt"),
                (MobileKey::Tab, "Tab"),
                (MobileKey::Left, "\u{2190}"),
                (MobileKey::Up, "\u{2191}"),
                (MobileKey::Down, "\u{2193}"),
                (MobileKey::Right, "\u{2192}"),
                (MobileKey::Copy, msg.copy_action),
                (MobileKey::Paste, msg.paste_action),
                (MobileKey::Keyboard, "Kbd"),
            ],
            1 => vec![
                (MobileKey::Home, "Home"),
                (MobileKey::End, "End"),
                (MobileKey::PgUp, "PgUp"),
                (MobileKey::PgDn, "PgDn"),
                (MobileKey::Delete, "Del"),
                (MobileKey::Insert, "Ins"),
                (MobileKey::Pipe, "|"),
                (MobileKey::Slash, "/"),
                (MobileKey::Tilde, "~"),
                (MobileKey::Minus, "-"),
                (MobileKey::More, "\u{2022}\u{2022}\u{2022}"),
            ],
            _ => vec![
                (MobileKey::F1, "F1"),
                (MobileKey::F2, "F2"),
                (MobileKey::F3, "F3"),
                (MobileKey::F4, "F4"),
                (MobileKey::F5, "F5"),
                (MobileKey::F6, "F6"),
                (MobileKey::Super, "Super"),
                (MobileKey::Hints, "Hints"),
                (MobileKey::Zoom, "Zoom"),
                (MobileKey::Broadcast, "Bcast"),
                (MobileKey::ReadOnly, "RO"),
            ],
        };
        let margin = 5.0 * s;
        let gap = 3.0 * s;
        let slot_count = keys.len() + 1;
        let n = slot_count as f32;
        let bw = ((bar.w - 2.0 * margin - gap * (n - 1.0)) / n).max(1.0);
        let bh = (bar.h - 10.0 * s).max(1.0);
        let by = bar.y + 5.0 * s;
        let font = 11.0 * s;
        let rtl = self.layout.rtl;
        let slot_x = |index: usize| {
            bar.x
                + if rtl {
                    bar.w - margin - bw - index as f32 * (bw + gap)
                } else {
                    margin + index as f32 * (bw + gap)
                }
        };
        for (i, (key, label)) in keys.iter().enumerate() {
            let bx = slot_x(i);
            let rect = Rect::new(bx, by, bw, bh);
            let active = match key {
                MobileKey::Ctrl => self.ui.mobile_ctrl,
                MobileKey::Alt => self.ui.mobile_alt,
                MobileKey::Super => self.ui.mobile_super,
                MobileKey::Keyboard => self.ui.mobile_keyboard,
                _ => false,
            };
            let sticky = match key {
                MobileKey::Ctrl => self.ui.mobile_ctrl_sticky,
                MobileKey::Alt => self.ui.mobile_alt_sticky,
                _ => false,
            };
            let hovered = self.hovered(&rect);
            let fill = if active {
                self.colors.accent_bg
            } else if hovered {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            };
            self.rounded(rect.x, rect.y, rect.w, rect.h, 7.0 * s, fill);
            if sticky {
                self.quad(
                    rect.x + 4.0 * s,
                    rect.bottom() - 3.0 * s,
                    rect.w - 8.0 * s,
                    1.5 * s,
                    col(c.accent, 1.0),
                );
            }
            let text_color = if active {
                col(c.accent, 1.0)
            } else {
                col(c.fg, 0.92)
            };
            let family = match key {
                MobileKey::Left
                | MobileKey::Up
                | MobileKey::Down
                | MobileKey::Right
                | MobileKey::Pipe
                | MobileKey::Slash
                | MobileKey::Tilde
                | MobileKey::Minus => FontFamily::Mono,
                _ => FontFamily::Ui,
            };
            let tw = self.measure_w(label, family, font);
            let line_h = font * 1.35;
            self.text(
                rect.x + (rect.w - tw) * 0.5,
                rect.y + (rect.h - line_h) * 0.5,
                font,
                text_color,
                family,
                label,
                active,
                None,
            );
            self.register(rect, HitAction::MobileKey(*key), None);
        }
        // Small page switcher: cycles through the three keybar pages.
        let px = slot_x(keys.len());
        let page_rect = Rect::new(px, by, bw, bh);
        let hovered = self.hovered(&page_rect);
        self.rounded(
            page_rect.x,
            page_rect.y,
            page_rect.w,
            page_rect.h,
            7.0 * s,
            if hovered {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            },
        );
        let page_label = format!("{}/3", page + 1);
        let tw = self.measure_w(&page_label, FontFamily::Ui, font);
        let line_h = font * 1.35;
        self.text(
            page_rect.x + (page_rect.w - tw) * 0.5,
            page_rect.y + (page_rect.h - line_h) * 0.5,
            font,
            col(c.fg, 0.78),
            FontFamily::Ui,
            &page_label,
            false,
            None,
        );
        self.register(
            page_rect,
            HitAction::KeybarPage((page + 1) % 3),
            None,
        );
    }

    fn draw_terminal(
        &mut self,
        tab_id: usize,
        term_rect: Rect,
        term: &Terminal,
        selection: Option<Selection>,
        focused: bool,
    ) {
        let s = self.s();
        let c_bg = term.theme_default_bg();
        self.quad(
            term_rect.x,
            term_rect.y,
            term_rect.w,
            term_rect.h,
            col(c_bg, self.layout.bg_alpha),
        );

        let pad = self.layout.pad;
        let cell_w = self.layout.cell_w;
        let cell_h = self.layout.cell_h;
        let font_px = self.layout.font_px;
        let ox = term_rect.x + pad;
        let oy = term_rect.y + pad;
        let cols = term.cols;
        let rows = term.rows;
        let clip = term_rect;
        let grid = GridGeom {
            origin_x: ox,
            origin_y: oy,
            cell_w,
            cell_h,
            cols,
            rows,
            clip,
        };

        // Region that stays visible if the settings panel overlays the terminal.
        let mut var_clip = clip;
        if let Some(panel) = self.layout.panel {
            if self.layout.settings_overlay {
                var_clip = if self.layout.rtl {
                    if let Some(inter) = var_clip.intersect(&Rect::new(
                        panel.right(),
                        panel.y,
                        var_clip.right() - panel.right(),
                        var_clip.h,
                    )) {
                        inter
                    } else {
                        var_clip
                    }
                } else if let Some(inter) = var_clip.intersect(&Rect::new(
                    var_clip.x,
                    panel.y,
                    panel.x - var_clip.x,
                    var_clip.h,
                )) {
                    inter
                } else {
                    var_clip
                };
            }
        }
        if focused {
            let mut grid = grid;
            grid.clip = var_clip;
            self.ui.grid = Some(grid);
            self.ui.term_rect = Some(term_rect);
        }
        let sel = selection;
        let scroll = term.scroll_offset;
        let cursor = term.cursor_position();
        let cursor_color = term.theme_cursor();
        let (theme_sel_bg, theme_sel_fg) = selection_colors(self.theme);
        let sel_bg = term.selection_bg.unwrap_or(theme_sel_bg);
        let sel_fg = term.selection_fg.unwrap_or(theme_sel_fg);

        // Kitty graphics placements belong to the screen that created them.
        let top_i64 = term.scrolled_lines as i64 - term.scroll_offset as i64;
        draw_prompt_gutter(
            self, term, ox, oy, term_rect, cols, rows, cell_w, cell_h, pad, top_i64, var_clip,
        );
        let (placeholder_groups, placeholder_origins) =
            collect_placeholders(term, top_i64, rows, scroll);
        let mut placements: Vec<_> = term
            .graphics
            .placements
            .iter()
            .filter(|p| p.alt_screen == term.alt_active())
            .collect();
        placements.sort_by_key(|p| p.z_index);
        for placement in placements.iter().copied() {
            if placement.virtual_placeholder {
                continue;
            }
            let Some(image) = term.graphics.images.get(&placement.image_id) else {
                continue;
            };
            if image.width == 0 || image.height == 0 {
                continue;
            }
            let Some((origin_row, origin_col)) =
                resolve_placement_origin(placement, &placements, &placeholder_origins, 0)
            else {
                continue;
            };
            let px = ox + origin_col as f32 * cell_w + placement.x_offset as f32;
            let row = origin_row - top_i64;
            let py = oy + row as f32 * cell_h + placement.y_offset as f32;
            let (dw, dh) = if placement.cols > 0 && placement.rows > 0 {
                (
                    placement.cols as f32 * cell_w,
                    placement.rows as f32 * cell_h,
                )
            } else if placement.cols > 0 {
                let w = placement.cols as f32 * cell_w;
                (w, w * image.height as f32 / image.width as f32)
            } else if placement.rows > 0 {
                let h = placement.rows as f32 * cell_h;
                (h * image.width as f32 / image.height as f32, h)
            } else {
                (image.width as f32, image.height as f32)
            };
            let src_x = placement.src_x.min(image.width) as f32 / image.width as f32;
            let src_y = placement.src_y.min(image.height) as f32 / image.height as f32;
            let src_w = if placement.src_w == 0 {
                1.0 - src_x
            } else {
                (placement.src_w as f32 / image.width as f32).min(1.0 - src_x)
            };
            let src_h = if placement.src_h == 0 {
                1.0 - src_y
            } else {
                (placement.src_h as f32 / image.height as f32).min(1.0 - src_y)
            };
            let dst = Rect::new(px, py, dw, dh);
            if !dst.intersects(&var_clip) {
                continue;
            }
            let draw = ImageDraw {
                image_id: ((tab_id as u64) << 32) | image.id as u64,
                x: px,
                y: py,
                w: dw,
                h: dh,
                uv: [src_x, src_y, src_x + src_w, src_y + src_h],
                alpha: 1.0,
                clip: var_clip.tuple().into(),
            };
            if placement.z_index < 0 {
                self.scene.images_below.push(draw);
            } else {
                self.scene.images.push(draw);
            }
        }

        // Kitty Unicode placeholders (`U+10EEEE` + combining diacritics) pair
        // with virtual placements (`U=1`) and draw merged contiguous strips.
        for ((image_id, placement_id), mut cells) in placeholder_groups {
            let Some(image) = term.graphics.images.get(&image_id) else {
                continue;
            };
            if image.width == 0 || image.height == 0 {
                continue;
            }
            let virtual_placement = placements
                .iter()
                .copied()
                .find(|p| {
                    p.virtual_placeholder
                        && p.image_id == image_id
                        && p.placement_id == placement_id
                })
                .or_else(|| {
                    if placement_id == 0 {
                        placements.iter().copied().find(|p| {
                            p.virtual_placeholder && p.image_id == image_id
                        })
                    } else {
                        None
                    }
                });
            let Some(vp) = virtual_placement else {
                continue;
            };
            cells.sort_by_key(|(row, col, _)| (*row, *col));
            let grid_cols = if vp.cols > 0 {
                vp.cols
            } else {
                image.width.div_ceil(cell_w.max(1.0) as u32).max(1)
            } as f32;
            let grid_rows = if vp.rows > 0 {
                vp.rows
            } else {
                image.height.div_ceil(cell_h.max(1.0) as u32).max(1)
            } as f32;
            let image_w = image.width as f32;
            let image_h = image.height as f32;
            let src_x0 = vp.src_x.min(image.width) as f32 / image_w;
            let src_y0 = vp.src_y.min(image.height) as f32 / image_h;
            let src_w = if vp.src_w == 0 {
                image.width.saturating_sub(vp.src_x.min(image.width)) as f32 / image_w
            } else {
                vp.src_w
                    .min(image.width.saturating_sub(vp.src_x.min(image.width)))
                    as f32
                    / image_w
            };
            let src_h = if vp.src_h == 0 {
                image.height.saturating_sub(vp.src_y.min(image.height)) as f32 / image_h
            } else {
                vp.src_h
                    .min(image.height.saturating_sub(vp.src_y.min(image.height)))
                    as f32
                    / image_h
            };
            let mut idx = 0usize;
            while idx < cells.len() {
                let (abs_row, start_col, start_info) = cells[idx];
                let mut end = idx + 1;
                while end < cells.len() {
                    let (next_row, next_col, next_info) = cells[end];
                    let (prev_row, prev_col, prev_info) = cells[end - 1];
                    let contiguous = next_row == abs_row
                        && next_row == prev_row
                        && next_col == prev_col + 1
                        && next_info.row == prev_info.row
                        && next_info.col == prev_info.col + 1;
                    if !contiguous {
                        break;
                    }
                    end += 1;
                }
                let view_row = abs_row as i64 - top_i64;
                let last_info = cells[end - 1].2;
                let x = ox + start_col as f32 * cell_w;
                let y = oy + view_row as f32 * cell_h;
                let w = (end - idx) as f32 * cell_w;
                let dst = Rect::new(x, y, w, cell_h);
                if view_row >= 0 && view_row < rows as i64 && dst.intersects(&var_clip) {
                    let u0 = src_x0 + (start_info.col as f32 / grid_cols) * src_w;
                    let u1 = src_x0 + ((last_info.col + 1) as f32 / grid_cols) * src_w;
                    let v0 = src_y0 + (start_info.row as f32 / grid_rows) * src_h;
                    let v1 = src_y0 + ((last_info.row + 1) as f32 / grid_rows) * src_h;
                    let draw = ImageDraw {
                        image_id: ((tab_id as u64) << 32) | image.id as u64,
                        x,
                        y,
                        w,
                        h: cell_h,
                        uv: [
                            u0.min(u1).clamp(0.0, 1.0),
                            v0.min(v1).clamp(0.0, 1.0),
                            u0.max(u1).clamp(0.0, 1.0),
                            v0.max(v1).clamp(0.0, 1.0),
                        ],
                        alpha: 1.0,
                        clip: var_clip.tuple().into(),
                    };
                    if vp.z_index < 0 {
                        self.scene.images_below.push(draw);
                    } else {
                        self.scene.images.push(draw);
                    }
                }
                idx = end;
            }
        }

        let mut run: Option<TermRun> = None;
        let flush_run = |scene: &mut Scene,
                         run: &mut Option<TermRun>,
                         draw_y: f32,
                         row_y: f32,
                         ox: f32,
                         advance: f32,
                         font_px: f32,
                         line_height: f32,
                         clip: Rect,
                         cell_h: f32| {
            let Some(run) = run.take() else { return };
            if run.text.is_empty() {
                return;
            }
            let x = ox + run.start as f32 * advance;
            let w = run.end.saturating_sub(run.start).max(1) as f32 * advance;
            // Glyphs from fallback fonts (Persian, CJK, emoji, Nerd Icons) do
            // not have a monospace advance equal to `cell_w`. Clip every
            // non-ASCII run to its own cells so one glyph can never shift the
            // rest of the row.
            let clip_rect = if run.kind == RunKind::Ascii {
                Some(clip)
            } else {
                clip.intersect(&Rect::new(x, row_y, w, cell_h))
            };
            let Some(clip_rect) = clip_rect else { return };
            scene.text(TextItem {
                x,
                y: draw_y,
                font_size: font_px,
                line_height,
                family: FontFamily::Mono,
                spans: vec![TextSpan {
                    text: run.text,
                    color: run.color,
                    bold: run.bold,
                    italic: run.italic,
                }],
                width: None,
                clip: Some(clip_rect.tuple()),
            });
        };

        for row in 0..rows {
            let row_y = oy + row as f32 * cell_h;
            if row_y + cell_h < var_clip.y || row_y > var_clip.bottom() {
                continue;
            }
            let Some(line) = term.view_line(row, scroll) else {
                continue;
            };
            let row_rtl_mask: Vec<bool> = if line
                .cells
                .iter()
                .take(cols)
                .any(|cell| !cell.is_spacer() && is_rtl_char(cell.ch))
            {
                let cells: Vec<Option<char>> = (0..cols)
                    .map(|idx| {
                        line.cells.get(idx).and_then(|cell| {
                            (!cell.is_spacer()).then_some(cell.ch)
                        })
                    })
                    .collect();
                rtl_run_mask(&cells)
            } else {
                Vec::new()
            };
            let doubled = line.size_attr != LineSize::Normal;
            let advance = if doubled { cell_w * 2.0 } else { cell_w };
            let glyph_px = if doubled { font_px * 2.0 } else { font_px };
            let (draw_y, line_height, row_clip) = match line.size_attr {
                LineSize::Normal | LineSize::DoubleWidth => {
                    (row_y, cell_h, var_clip)
                }
                LineSize::DoubleHeightTop => {
                    let Some(clip) = var_clip.intersect(&Rect::new(
                        var_clip.x,
                        row_y,
                        var_clip.w,
                        cell_h,
                    )) else {
                        continue;
                    };
                    (row_y, cell_h * 2.0, clip)
                }
                LineSize::DoubleHeightBottom => {
                    let Some(clip) = var_clip.intersect(&Rect::new(
                        var_clip.x,
                        row_y,
                        var_clip.w,
                        cell_h,
                    )) else {
                        continue;
                    };
                    (row_y - cell_h, cell_h * 2.0, clip)
                }
            };
            for col_i in 0..cols {
                let Some(cell) = line.cells.get(col_i) else {
                    break;
                };
                if cell.is_spacer() {
                    continue;
                }
                let span = if cell.width >= 2 { 2 } else { 1 };
                let x = ox + col_i as f32 * advance;
                let cw = advance * span as f32;
                if x + cw <= var_clip.x || x >= var_clip.right() {
                    flush_run(
                        self.scene,
                        &mut run,
                        draw_y,
                        row_y,
                        ox,
                        advance,
                        glyph_px,
                        line_height,
                        row_clip,
                        cell_h,
                    );
                    continue;
                }
                // Selection test.
                let selected = sel.is_some_and(|rect| cell_in_selection(rect, row, col_i));
                let mut fg_rgb = term.rgb_for(cell.fg);
                let mut bg_rgb = term.bg_rgb_for(cell.bg);
                let attrs = cell.attrs;
                if attrs.reverse {
                    std::mem::swap(&mut fg_rgb, &mut bg_rgb);
                }
                if attrs.dim {
                    fg_rgb = mix_rgb(fg_rgb, bg_rgb, 0.45);
                }
                if selected {
                    fg_rgb = sel_fg;
                }
                // Background.
                if bg_rgb != c_bg {
                    self.quad(x, row_y, cw, cell_h, col(bg_rgb, 1.0));
                }
                if selected {
                    self.quad(x, row_y, cw, cell_h, col(sel_bg, 1.0));
                }
                // Scrollback search highlights (current match is warmer).
                if focused && !self.overlays.search_matches.is_empty() {
                    let abs_row = if term.alt_active() {
                        term.scrolled_lines + row as u64
                    } else {
                        term.scrolled_lines.saturating_sub(scroll as u64) + row as u64
                    };
                    let matches = self.overlays.search_matches;
                    let row_start = matches.partition_point(|m| m.abs_row < abs_row);
                    let row_end =
                        row_start + matches[row_start..].partition_point(|m| m.abs_row <= abs_row);
                    for (offset, m) in matches[row_start..row_end].iter().enumerate() {
                        if col_i >= m.start && col_i < m.end {
                            let mi = row_start + offset;
                            let current = self.overlays.search_current == Some(mi);
                            let color = if current {
                                [1.0, 0.62, 0.12, 0.48]
                            } else {
                                [1.0, 0.86, 0.25, 0.28]
                            };
                            self.quad(x, row_y, cw, cell_h, color);
                            break;
                        }
                    }
                }

                // Kitty OSC 66 scaled text: the origin cell draws its glyph
                // run at the requested scale clipped to the multi-cell block.
                if let Some(meta) = cell.scale_meta.as_deref() {
                    if meta.is_origin {
                        flush_run(
                            self.scene,
                            &mut run,
                            draw_y,
                            row_y,
                            ox,
                            advance,
                            glyph_px,
                            line_height,
                            row_clip,
                            cell_h,
                        );
                        let block_w = meta.span_cols.max(1) as f32 * advance;
                        let block_h = meta.span_rows.max(1) as f32 * cell_h;
                        let block = Rect::new(x, row_y, block_w, block_h);
                        if let Some(clip_rect) = var_clip.intersect(&block) {
                            if bg_rgb != c_bg {
                                self.quad(
                                    block.x,
                                    block.y,
                                    block.w,
                                    block.h,
                                    col(bg_rgb, 1.0),
                                );
                            }
                            if !attrs.hidden {
                                let factor = (meta.scale as f32 * meta.num as f32
                                    / meta.den.max(1) as f32)
                                    .max(1.0);
                                let scaled_font = glyph_px * factor;
                                let line_h = scaled_font * 1.35;
                                let text_w =
                                    self.measure_w(&meta.text, FontFamily::Mono, scaled_font);
                                let tx = match meta.halign {
                                    1 => block.x + (block.w - text_w) * 0.5,
                                    2 => block.right() - text_w,
                                    _ => block.x,
                                };
                                let ty = match meta.valign {
                                    1 => block.y + (block.h - line_h) * 0.5,
                                    2 => block.bottom() - line_h,
                                    _ => block.y,
                                };
                                let text_color = col(fg_rgb, 1.0);
                                self.scene.text(TextItem {
                                    x: tx,
                                    y: ty,
                                    font_size: scaled_font,
                                    line_height: line_h,
                                    family: FontFamily::Mono,
                                    spans: vec![TextSpan {
                                        text: meta.text.clone(),
                                        color: text_color,
                                        bold: attrs.bold,
                                        italic: attrs.italic,
                                    }],
                                    width: None,
                                    clip: Some(clip_rect.tuple()),
                                });
                            }
                        }
                    }
                    continue;
                }

                // Kitty Unicode placeholder cells are painted by the virtual
                // image pass above; never render the placeholder glyph itself.
                if cell.ch == '\u{10EEEE}' {
                    flush_run(
                        self.scene,
                        &mut run,
                        draw_y,
                        row_y,
                        ox,
                        advance,
                        glyph_px,
                        line_height,
                        row_clip,
                        cell_h,
                    );
                    continue;
                }

                // Decorations.
                let deco_color = if cell.underline_color != Color::Default {
                    col(term.rgb_for(cell.underline_color), 1.0)
                } else {
                    col(fg_rgb, 1.0)
                };
                if (attrs.underline != darky_term::UnderlineStyle::None || cell.hyperlink.is_some())
                    && !attrs.hidden
                {
                    use darky_term::UnderlineStyle;
                    let thickness = if attrs.underline == UnderlineStyle::Double {
                        2.0 * s
                    } else {
                        (1.0 * s).max(1.0)
                    };
                    let uy = row_y + cell_h - thickness - 1.0 * s;
                    match attrs.underline {
                        UnderlineStyle::Double => {
                            self.quad(x, uy, cw, thickness, deco_color);
                            self.quad(x, uy - 2.0 * s, cw, thickness, deco_color);
                        }
                        UnderlineStyle::Dotted => {
                            let dot = thickness.max(1.0);
                            let step = (4.0 * s).max(dot * 2.0);
                            let mut dx = 0.0;
                            while dx < cw {
                                self.quad(x + dx, uy, (dot).min(cw - dx), thickness, deco_color);
                                dx += step;
                            }
                        }
                        UnderlineStyle::Dashed => {
                            let dash = (cw * 0.55).max(2.0 * s);
                            self.quad(x, uy, dash.min(cw), thickness, deco_color);
                        }
                        UnderlineStyle::Curly => {
                            let amp = (1.2 * s).max(1.0);
                            let thick = thickness.max(1.0);
                            let bottom = row_y + cell_h - 1.0 * s;
                            let band_h = amp * 2.0 + thick;
                            self.push_quad(
                                Quad::rect(x, bottom - band_h, cw, band_h, deco_color)
                                    .procedural(
                                        ProceduralKind::Undercurl,
                                        undercurl_pattern(amp, thick),
                                    )
                                    .clipped(row_clip.tuple()),
                            );
                        }
                        _ => self.quad(x, uy, cw, thickness, deco_color),
                    }
                }
                if attrs.strike && !attrs.hidden {
                    let thickness = (1.0 * s).max(1.0);
                    self.quad(
                        x,
                        row_y + cell_h * 0.5 - thickness * 0.5,
                        cw,
                        thickness,
                        deco_color,
                    );
                }
                if attrs.overline && !attrs.hidden {
                    let thickness = (1.0 * s).max(1.0);
                    self.quad(x, row_y + 1.0 * s, cw, thickness, deco_color);
                }

                // Text.
                if attrs.hidden {
                    flush_run(
                        self.scene,
                        &mut run,
                        draw_y,
                        row_y,
                        ox,
                        advance,
                        glyph_px,
                        line_height,
                        row_clip,
                        cell_h,
                    );
                    continue;
                }
                let ch = cell.ch;
                let is_blank = ch == ' ' && cell.extra.is_none();
                if is_blank {
                    if row_rtl_mask.get(col_i).copied().unwrap_or(false) {
                        if let Some(prev) = &mut run {
                            if prev.kind == RunKind::Rtl {
                                prev.text.push(' ');
                                prev.end = col_i + span;
                                continue;
                            }
                        }
                    }
                    flush_run(
                        self.scene,
                        &mut run,
                        draw_y,
                        row_y,
                        ox,
                        advance,
                        glyph_px,
                        line_height,
                        row_clip,
                        cell_h,
                    );
                    continue;
                }
                let mut text_color = col(fg_rgb, 1.0);
                // Block cursor inverts the glyph on the cursor cell.
                let cursor_here = block_cursor_cell(
                    focused,
                    scroll,
                    term.cursor_visible,
                    row,
                    col_i,
                    cursor,
                    term.cursor_shape,
                );
                if cursor_here && self.blink_on {
                    text_color = col(c_bg, 1.0);
                }
                if cell.extra.is_none() {
                    if let Some(shape) = procedural_glyph(ch) {
                        flush_run(
                            self.scene,
                            &mut run,
                            draw_y,
                            row_y,
                            ox,
                            advance,
                            glyph_px,
                            line_height,
                            row_clip,
                            cell_h,
                        );
                        let line = (1.0 * s).max(1.0);
                        self.push_quad(
                            Quad::rect(x, row_y, cw, cell_h, text_color)
                                .procedural(shape.kind, shape.pattern(line))
                                .clipped(row_clip.tuple()),
                        );
                        continue;
                    }
                }
                let bold = attrs.bold;
                let italic = attrs.italic;
                let mut glyph = String::new();
                glyph.push(ch);
                if let Some(extra) = &cell.extra {
                    glyph.push_str(extra);
                }
                // ASCII rows shape as one run (fast path). Everything else is
                // laid out against its own cell: right-to-left scripts keep
                // their bidi order, wide/emoji/icon glyphs cannot push their
                // neighbours out of the grid. Cells inside a line-level RTL
                // run (including spaces, punctuation and digits between RTL
                // words) join that run so cosmic-text reorders the phrase.
                let kind = if row_rtl_mask.get(col_i).copied().unwrap_or(false) {
                    RunKind::Rtl
                } else if cell.extra.is_some() || !ch.is_ascii() {
                    if is_rtl_char(ch) {
                        RunKind::Rtl
                    } else {
                        RunKind::Cell
                    }
                } else {
                    RunKind::Ascii
                };
                let same = match &run {
                    Some(prev) => {
                        kind != RunKind::Cell
                            && prev.kind == kind
                            && prev.color == text_color
                            && prev.bold == bold
                            && prev.italic == italic
                    }
                    None => false,
                };
                if !same {
                    flush_run(
                        self.scene,
                        &mut run,
                        draw_y,
                        row_y,
                        ox,
                        advance,
                        glyph_px,
                        line_height,
                        row_clip,
                        cell_h,
                    );
                    run = Some(TermRun {
                        start: col_i,
                        end: col_i + span,
                        kind,
                        text: glyph,
                        color: text_color,
                        bold,
                        italic,
                    });
                } else if let Some(prev) = &mut run {
                    prev.text.push_str(&glyph);
                    prev.end = col_i + span;
                }
            }
            flush_run(
                self.scene,
                &mut run,
                draw_y,
                row_y,
                ox,
                advance,
                glyph_px,
                line_height,
                row_clip,
                cell_h,
            );
        }

        if !focused {
            return;
        }
        // IME preedit sits on top of the cursor cell until committed.
        if !self.ui.preedit.is_empty() {
            let cx = ox + cursor.0 as f32 * cell_w;
            let cy = oy + cursor.1 as f32 * cell_h;
            let w = (self.ui.preedit.chars().count() as f32 * cell_w)
                .max(cell_w)
                .min((cols as f32 - cursor.0 as f32).max(1.0) * cell_w);
            self.quad(cx, cy, w, cell_h, col(c_bg, 1.0));
            self.quad(
                cx,
                cy + cell_h - 2.0 * s,
                w,
                2.0 * s,
                col(cursor_color, 1.0),
            );
            let preedit = self.ui.preedit.clone();
            self.text(
                cx,
                cy,
                font_px,
                col(term.theme_default_fg(), 1.0),
                FontFamily::Mono,
                &preedit,
                false,
                Some(var_clip.tuple()),
            );
        }

        // Cursor.
        if scroll == 0 && term.cursor_visible && self.blink_on {
            let cx = ox + cursor.0 as f32 * cell_w;
            let cy = oy + cursor.1 as f32 * cell_h;
            let cursor_span = term
                .view_line(cursor.1, scroll)
                .and_then(|line| line.cells.get(cursor.0))
                .map(|c| if c.width >= 2 { 2.0 } else { 1.0 })
                .unwrap_or(1.0);
            let cursor_w = cell_w * cursor_span;
            let rect = Rect::new(cx, cy, cursor_w, cell_h);
            let visible = rect.intersects(&var_clip);
            if visible && cursor.0 < cols && cursor.1 < rows {
                let cursor_col = col(cursor_color, 0.9);
                match term.cursor_shape {
                    CursorShape::Block => {
                        // Quads are drawn before glyphs, so the cell text is
                        // rendered in the background color on top of this block.
                        self.quad(cx, cy, cursor_w, cell_h, col(cursor_color, 1.0));
                    }
                    CursorShape::Bar => {
                        let w = 2.0 * self.s();
                        self.quad(cx, cy, w, cell_h, cursor_col);
                    }
                    CursorShape::Underline => {
                        let h = (2.0 * self.s()).max(2.0);
                        self.quad(cx, cy + cell_h - h, cell_w, h, cursor_col);
                    }
                }
            }
        }
    }

    fn draw_selection_overlay(&mut self, selection: Selection) {
        if !self.layout.mobile
            || self.ui.settings_open
            || self.overlays.paste_confirm
            || self.overlays.clipboard_read_confirm
            || self.overlays.palette.is_some()
        {
            return;
        }
        let Some(grid) = self.ui.grid else {
            return;
        };
        if grid.cols == 0 || grid.rows == 0 {
            return;
        }
        let (start, end) = selection.normalized();
        if start.0 >= grid.rows || end.0 >= grid.rows {
            return;
        }
        let s = self.s();
        let accent = self.colors.accent;
        let ox = grid.origin_x;
        let oy = grid.origin_y;
        let cw = grid.cell_w;
        let ch = grid.cell_h;
        let start_col = start.1.min(grid.cols.saturating_sub(1)) as f32;
        let end_col = end.1.min(grid.cols.saturating_sub(1)) as f32;
        let start_cell_x = ox + start_col * cw;
        let end_cell_x = ox + (end_col + 1.0) * cw;
        let start_bottom = oy + (start.0 as f32 + 1.0) * ch;
        let end_bottom = oy + (end.0 as f32 + 1.0) * ch;
        let radius = 7.0 * s;
        let stem = 8.0 * s;
        let margin = radius + 2.0 * s;
        let clamp_x = |x: f32| {
            x.clamp(
                grid.clip.x + margin,
                (grid.clip.right() - margin).max(grid.clip.x + margin),
            )
        };
        let clamp_y = |y: f32| {
            y.clamp(
                grid.clip.y + margin,
                (grid.clip.bottom() - margin).max(grid.clip.y + margin),
            )
        };
        let start_knob = (clamp_x(start_cell_x), clamp_y(start_bottom + stem));
        let end_knob = (clamp_x(end_cell_x), clamp_y(end_bottom + stem));

        // Draw the stems first so the round handles sit on top.
        let stem_w = 2.5 * s;
        for (cell_bottom, knob) in [(start_bottom, start_knob), (end_bottom, end_knob)] {
            if knob.1 > cell_bottom + 1.0 {
                let h = knob.1 - cell_bottom + 0.5 * s;
                self.quad(
                    knob.0 - stem_w * 0.5,
                    cell_bottom - 0.5 * s,
                    stem_w,
                    h,
                    col(accent, 0.95),
                );
            }
        }
        let hit = radius + 8.0 * s;
        for (knob, kind) in [
            (start_knob, SelectionHandle::Start),
            (end_knob, SelectionHandle::End),
        ] {
            self.bordered(
                knob.0 - radius,
                knob.1 - radius,
                radius * 2.0,
                radius * 2.0,
                radius,
                col(accent, 1.0),
                1.5 * s,
                col(self.colors.bg, 0.9),
            );
            self.register(
                Rect::new(knob.0 - hit, knob.1 - hit, hit * 2.0, hit * 2.0),
                HitAction::SelectionHandle(kind),
                None,
            );
        }

        let msg = self.msg();
        let block_active = selection.mode == SelectionMode::Block;
        let block_label = if block_active { "Block \u{2713}" } else { "Block" };
        let mut items: Vec<(String, HitAction, bool)> = vec![
            (msg.copy_action.to_string(), HitAction::CopySelection, true),
            (msg.select_all.to_string(), HitAction::SelectAll, false),
            (block_label.to_string(), HitAction::SelectionBlockToggle, block_active),
        ];
        for (label, action) in self.overlays.selection_extras {
            items.push((label.clone(), action.clone(), false));
        }
        if self.layout.rtl {
            items.reverse();
        }
        let font = 12.0 * s;
        let pad_x = 14.0 * s;
        let gap = 4.0 * s;
        let btn_h = 32.0 * s;
        let container_pad = 4.0 * s;
        let widths: Vec<f32> = items
            .iter()
            .map(|(label, _, _)| self.measure_w(label, FontFamily::Ui, font) + 2.0 * pad_x)
            .collect();
        let max_row_w = (grid.clip.w - 12.0 * s).max(120.0 * s) - 2.0 * container_pad;
        let mut rows: Vec<Vec<usize>> = Vec::new();
        let mut row: Vec<usize> = Vec::new();
        let mut row_w = 0.0;
        for (index, width) in widths.iter().copied().enumerate() {
            let next_w = if row.is_empty() {
                width
            } else {
                row_w + gap + width
            };
            if !row.is_empty() && next_w > max_row_w {
                rows.push(std::mem::take(&mut row));
                row_w = width;
            } else {
                row_w = next_w;
            }
            row.push(index);
        }
        if !row.is_empty() {
            rows.push(row);
        }
        let row_widths: Vec<f32> = rows
            .iter()
            .map(|row| {
                row.iter().map(|&index| widths[index]).sum::<f32>()
                    + gap * row.len().saturating_sub(1) as f32
            })
            .collect();
        let tb_w = row_widths.iter().copied().fold(0.0_f32, f32::max) + 2.0 * container_pad;
        let row_count = rows.len().max(1);
        let tb_h = btn_h * row_count as f32
            + gap * row_count.saturating_sub(1) as f32
            + 2.0 * container_pad;
        let min_y = grid.clip.y + 4.0 * s;
        let max_y = (grid.clip.bottom() - tb_h - 4.0 * s).max(min_y);
        let sel_top = oy + start.0 as f32 * ch;
        let sel_bottom = oy + (end.0 as f32 + 1.0) * ch;
        let above = sel_top - tb_h - 12.0 * s;
        let below = sel_bottom + 14.0 * s;
        let ty = if above >= min_y {
            above.min(max_y).max(min_y)
        } else if below <= max_y {
            below.max(min_y)
        } else {
            below.clamp(min_y, max_y)
        };
        let cx = if start.0 == end.0 {
            (start_cell_x + end_cell_x) * 0.5
        } else {
            grid.clip.center_x()
        };
        let tx = (cx - tb_w * 0.5).clamp(
            grid.clip.x + 6.0 * s,
            (grid.clip.right() - tb_w - 6.0 * s).max(grid.clip.x + 6.0 * s),
        );
        self.bordered(
            tx,
            ty,
            tb_w,
            tb_h,
            11.0 * s,
            col(self.colors.panel_bg, 0.98),
            1.0 * s,
            self.colors.control_border,
        );
        let inner_w = tb_w - 2.0 * container_pad;
        let mut by = ty + container_pad;
        for (row_index, row) in rows.iter().enumerate() {
            let mut bx = tx + container_pad + (inner_w - row_widths[row_index]).max(0.0) * 0.5;
            for &index in row {
                let (label, action, emphasized) = &items[index];
                let label = label.as_str();
                let emphasized = *emphasized;
                let rect = Rect::new(bx, by, widths[index], btn_h);
                let hovered = self.hovered(&rect);
                let fill = if emphasized {
                    if hovered {
                        col(accent, 0.30)
                    } else {
                        col(accent, 0.20)
                    }
                } else if hovered {
                    self.colors.control_bg_hover
                } else {
                    self.colors.control_bg
                };
                self.rounded(rect.x, rect.y, rect.w, rect.h, 8.0 * s, fill);
                let text_color = if emphasized {
                    col(accent, 1.0)
                } else {
                    col(self.colors.fg, 0.95)
                };
                let tw = self.measure_w(label, FontFamily::Ui, font);
                let line_h = font * 1.35;
                self.text(
                    rect.x + (rect.w - tw) * 0.5,
                    rect.y + (rect.h - line_h) * 0.5,
                    font,
                    text_color,
                    FontFamily::Ui,
                    label,
                    emphasized,
                    None,
                );
                self.register(rect, action.clone(), None);
                bx += widths[index] + gap;
            }
            by += btn_h + gap;
        }
    }

    fn draw_hints_overlay(&mut self) {
        let Some(hints) = self.overlays.hints.as_ref() else {
            return;
        };
        let Some(grid) = self.ui.grid else {
            return;
        };
        if grid.cols == 0 || grid.rows == 0 {
            return;
        }
        let badges = hints.badges.clone();
        let filter = hints.filter.clone();
        let picked = hints.picked;
        self.register(
            Rect::new(grid.clip.x, grid.clip.y, grid.clip.w, grid.clip.h),
            HitAction::HintClose,
            None,
        );
        let s = self.s();
        let c = self.colors;
        let badge_h = 16.0 * s;
        let font = 10.5 * s;
        let clip = grid.clip;
        for (index, badge) in badges.iter().enumerate() {
            if badge.row >= grid.rows || badge.col >= grid.cols {
                continue;
            }
            let matches_filter = filter.is_empty() || badge.label.starts_with(filter.as_str());
            if !matches_filter {
                continue;
            }
            let bx = grid.origin_x + badge.col as f32 * grid.cell_w;
            let by = (grid.origin_y + badge.row as f32 * grid.cell_h - badge_h * 0.35)
                .max(clip.y + 1.0 * s);
            let bw = (self.measure_w(&badge.label, FontFamily::Mono, font) + 10.0 * s).max(18.0 * s);
            let rect = Rect::new(bx, by, bw, badge_h);
            let selected = picked == Some(index);
            let (fill, border, fg) = if selected {
                (col(c.accent, 1.0), col(c.bg, 1.0), col(c.bg, 1.0))
            } else {
                (
                    [0.98, 0.84, 0.25, 0.96],
                    [0.12, 0.10, 0.04, 0.95],
                    [0.08, 0.07, 0.03, 1.0],
                )
            };
            self.bordered(
                rect.x, rect.y, rect.w, rect.h, 4.5 * s, fill, 1.0 * s, border,
            );
            let tw = self.measure_w(&badge.label, FontFamily::Mono, font);
            let line_h = font * 1.35;
            self.text(
                rect.x + (rect.w - tw) * 0.5,
                rect.y + (rect.h - line_h) * 0.5,
                font,
                fg,
                FontFamily::Mono,
                &badge.label,
                true,
                Some(clip.tuple()),
            );
            self.register(
                Rect::new(bx, by, bw.max(22.0 * s), badge_h.max(24.0 * s)),
                HitAction::HintPick(index),
                None,
            );
        }
        if let Some(index) = picked {
            let Some(badge) = badges.get(index) else {
                return;
            };
            let labels = [
                ("Open", HitAction::HintOpen(index), true),
                ("Copy", HitAction::HintCopy(index), false),
                ("Paste", HitAction::HintPaste(index), false),
                ("Close", HitAction::HintClose, false),
            ];
            let font = 12.0 * s;
            let pad_x = 12.0 * s;
            let gap = 4.0 * s;
            let btn_h = 30.0 * s;
            let container_pad = 4.0 * s;
            let widths: Vec<f32> = labels
                .iter()
                .map(|(label, _, _)| self.measure_w(label, FontFamily::Ui, font) + 2.0 * pad_x)
                .collect();
            let tb_w = widths.iter().sum::<f32>()
                + gap * (labels.len().saturating_sub(1)) as f32
                + 2.0 * container_pad;
            let tb_h = btn_h + 2.0 * container_pad;
            let cx = grid.origin_x + (badge.col as f32 + 0.5) * grid.cell_w;
            let cy = grid.origin_y + badge.row as f32 * grid.cell_h;
            let tx = (cx - tb_w * 0.5).clamp(
                clip.x + 6.0 * s,
                (clip.right() - tb_w - 6.0 * s).max(clip.x + 6.0 * s),
            );
            let ty = if cy - tb_h - 22.0 * s >= clip.y + 4.0 * s {
                cy - tb_h - 22.0 * s
            } else {
                (cy + grid.cell_h + 20.0 * s)
                    .min((clip.bottom() - tb_h - 4.0 * s).max(clip.y + 4.0 * s))
            };
            self.bordered(
                tx,
                ty,
                tb_w,
                tb_h,
                11.0 * s,
                col(self.colors.panel_bg, 0.98),
                1.0 * s,
                self.colors.control_border,
            );
            let mut bx = tx + container_pad;
            for (i, (label, action, emphasized)) in labels.into_iter().enumerate() {
                let rect = Rect::new(bx, ty + container_pad, widths[i], btn_h);
                let hovered = self.hovered(&rect);
                let fill = if emphasized {
                    col(c.accent, if hovered { 0.30 } else { 0.20 })
                } else if hovered {
                    c.control_bg_hover
                } else {
                    c.control_bg
                };
                self.rounded(rect.x, rect.y, rect.w, rect.h, 8.0 * s, fill);
                let tw = self.measure_w(label, FontFamily::Ui, font);
                let line_h = font * 1.35;
                self.text(
                    rect.x + (rect.w - tw) * 0.5,
                    rect.y + (rect.h - line_h) * 0.5,
                    font,
                    if emphasized {
                        col(c.accent, 1.0)
                    } else {
                        col(c.fg, 0.95)
                    },
                    FontFamily::Ui,
                    label,
                    emphasized,
                    None,
                );
                self.register(rect, action, None);
                bx += widths[i] + gap;
            }
        }
    }

    fn draw_list_overlay(&mut self) {
        let Some(list) = self.overlays.list.as_ref() else {
            return;
        };
        let s = self.s();
        let query = list.query.clone();
        let title = list.title.clone();
        let placeholder = list.placeholder.clone();
        let selected = list.selected;
        let items: Vec<(String, String)> = list
            .items
            .iter()
            .map(|item| (item.label.clone(), item.sub.clone()))
            .collect();
        let area = Rect::new(0.0, 0.0, self.layout.width, self.layout.height);
        self.quad(area.x, area.y, area.w, area.h, [0.0, 0.0, 0.0, 0.35]);
        self.register(area, HitAction::OverlayClose, None);
        let w = (560.0 * s).min((self.layout.width - 32.0 * s).max(200.0));
        let row_h = 40.0 * s;
        let max_rows = items.len().clamp(1, 8);
        let h = 82.0 * s + max_rows as f32 * row_h + 26.0 * s;
        let x = (self.layout.width - w) * 0.5;
        let y = (self.layout.height * 0.14).max(24.0 * s);
        self.bordered(
            x,
            y,
            w,
            h,
            12.0 * s,
            col(self.colors.panel_bg, 0.98),
            1.0 * s,
            self.colors.control_border,
        );
        let pad = 16.0 * s;
        let font = 13.0 * s;
        let clip = Some((x + pad, y, x + w - pad, y + h));
        self.text(
            x + pad,
            y + 10.0 * s,
            14.0 * s,
            col(self.colors.fg, 0.98),
            FontFamily::Ui,
            &title,
            true,
            clip,
        );
        let shown = if query.is_empty() {
            placeholder.as_str()
        } else {
            query.as_str()
        };
        self.text(
            x + pad,
            y + 34.0 * s,
            font,
            if query.is_empty() {
                self.colors.muted
            } else {
                col(self.colors.fg, 0.98)
            },
            FontFamily::Ui,
            shown,
            false,
            clip,
        );
        let divider_y = y + 62.0 * s;
        self.quad(
            x + pad,
            divider_y,
            w - 2.0 * pad,
            1.0 * s,
            self.colors.border,
        );
        if items.is_empty() {
            self.text(
                x + pad,
                divider_y + 12.0 * s,
                font,
                self.colors.muted,
                FontFamily::Ui,
                self.msg().palette_empty,
                false,
                clip,
            );
            return;
        }
        let first = if selected >= 8 { selected + 1 - 8 } else { 0 };
        let visible = items.len().saturating_sub(first).min(8);
        for row in 0..visible {
            let index = first + row;
            let (label, sub) = &items[index];
            let ry = divider_y + 6.0 * s + row as f32 * row_h;
            let rect = Rect::new(x + 8.0 * s, ry, w - 16.0 * s, row_h);
            if index == selected {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    7.0 * s,
                    self.colors.accent_bg,
                );
            }
            let label_y = ry + 4.0 * s;
            self.text(
                rect.x + 10.0 * s,
                label_y,
                font,
                col(self.colors.fg, 0.97),
                FontFamily::Ui,
                label,
                false,
                Some((x + pad, ry, x + w - pad, ry + row_h)),
            );
            if !sub.is_empty() {
                self.text(
                    rect.x + 10.0 * s,
                    label_y + 16.0 * s,
                    11.0 * s,
                    self.colors.muted,
                    FontFamily::Mono,
                    sub,
                    false,
                    Some((x + pad, ry, x + w - pad, ry + row_h)),
                );
            }
            self.register(rect, HitAction::OverlayItem(index), None);
        }
        if items.len() > 8 {
            let status = format!(
                "{} / {}   {}",
                selected + 1,
                items.len(),
                self.msg().palette_hint
            );
            self.text(
                x + pad,
                y + h - 20.0 * s,
                11.0 * s,
                self.colors.muted,
                FontFamily::Ui,
                &status,
                false,
                clip,
            );
        }
    }

    fn draw_toast(&mut self) {
        let Some((text, is_error)) = self.ui.toast.clone() else {
            return;
        };
        let s = self.s();
        let font = 12.5 * s;
        let max_w = (self.layout.width - 32.0 * s).max(80.0);
        let shown = self.elide(&text, FontFamily::Ui, font, max_w);
        let tw = self.measure_w(&shown, FontFamily::Ui, font);
        let pad_x = 16.0 * s;
        let h = 36.0 * s;
        let w = (tw + 2.0 * pad_x)
            .min(self.layout.width - 16.0 * s)
            .max(48.0 * s);
        let x = (self.layout.width - w) * 0.5;
        let bottom_limit = if self.layout.mobile {
            self.layout.keybar.y
        } else {
            self.layout.height
        };
        let y = (bottom_limit - h - 14.0 * s).max(self.layout.insets.top + 8.0 * s);
        let border = if is_error {
            [0.95, 0.45, 0.45, 0.85]
        } else {
            self.colors.control_border
        };
        self.bordered(
            x,
            y,
            w,
            h,
            10.0 * s,
            col(self.colors.panel_bg, 0.98),
            1.0 * s,
            border,
        );
        let color = if is_error {
            [1.0, 0.68, 0.68, 1.0]
        } else {
            col(self.colors.fg, 0.96)
        };
        let line_h = font * 1.35;
        self.text(
            x + (w - tw) * 0.5,
            y + (h - line_h) * 0.5,
            font,
            color,
            FontFamily::Ui,
            &shown,
            false,
            Some((x + 8.0 * s, y, x + w - 8.0 * s, y + h)),
        );
    }

    fn draw_pane_chromes(&mut self) {
        let s = self.s();
        let panes = self.panes;
        let msg = self.msg();
        let amber = col([245, 158, 11], 1.0);
        for pane in panes {
            let r = pane.rect;
            if pane.bell_flash {
                self.quad(r.x, r.y, r.w, r.h, col(self.colors.accent, 0.12));
            }
            if pane.broadcast {
                let t = (2.0 * s).max(1.0);
                self.quad(r.x, r.y, r.w, t, amber);
                self.quad(r.x, r.bottom() - t, r.w, t, amber);
                self.quad(r.x, r.y, t, r.h, amber);
                self.quad(r.right() - t, r.y, t, r.h, amber);
            }
            if pane.flow_paused {
                let bar_h = 26.0 * s;
                let bar_w = (r.w - 16.0 * s).max(40.0 * s);
                let bx = r.x + 8.0 * s;
                let by = r.y + 8.0 * s;
                let border = col([245, 158, 11], 0.85);
                self.bordered(
                    bx,
                    by,
                    bar_w,
                    bar_h,
                    7.0 * s,
                    col(self.colors.panel_bg, 0.96),
                    1.0 * s,
                    border,
                );
                let font = 11.5 * s;
                let clip = Some((bx + 8.0 * s, by, bx + bar_w - 8.0 * s, by + bar_h));
                self.text(
                    bx + 8.0 * s,
                    by + (bar_h - font * 1.35) * 0.5,
                    font,
                    col([245, 158, 11], 1.0),
                    FontFamily::Ui,
                    msg.flow_paused_banner,
                    false,
                    clip,
                );
                self.register(
                    Rect::new(bx, by, bar_w, bar_h),
                    HitAction::FlowResume,
                    None,
                );
            }
        }
    }

    fn draw_split_handles(&mut self) {
        let handles = self.overlays.split_handles.to_vec();
        for handle in handles {
            let thickness = (2.0 * self.s()).max(1.0);
            let (x, y, w, h) = if handle.columns {
                (
                    handle.rect.x - thickness,
                    handle.rect.y,
                    thickness * 2.0,
                    handle.rect.h,
                )
            } else {
                (
                    handle.rect.x,
                    handle.rect.y - thickness,
                    handle.rect.w,
                    thickness * 2.0,
                )
            };
            self.quad(x, y, w, h, self.colors.border);
        }
    }

    fn draw_search_bar(&mut self) {
        let Some(search) = self.overlays.search.as_ref() else {
            return;
        };
        let s = self.s();
        let query = search.query.clone();
        let (case_sensitive, regex, whole_word, count, current) = (
            search.case_sensitive,
            search.regex,
            search.whole_word,
            search.count,
            search.current,
        );
        let area = self.layout.term;
        let w = (430.0 * s).min((area.w - 24.0 * s).max(120.0));
        let h = 40.0 * s;
        let x = area.right() - w - 12.0 * s;
        let y = area.y + 10.0 * s;
        let bar = Rect::new(x, y, w, h);
        self.bordered(
            x,
            y,
            w,
            h,
            9.0 * s,
            col(self.colors.panel_bg, 0.97),
            1.0 * s,
            self.colors.control_border,
        );
        self.register(bar, HitAction::SearchBar, None);
        let counter = if query.is_empty() {
            String::new()
        } else if count == 0 {
            "0/0".to_string()
        } else {
            format!("{}/{}", current + 1, count)
        };
        let pad = 12.0 * s;
        let font = 13.0 * s;
        let small = font * 0.88;
        let text_color = col(self.colors.fg, 0.96);
        let msg = self.msg();
        let shown = if query.is_empty() {
            msg.search_placeholder.to_string()
        } else {
            query.clone()
        };
        let color = if query.is_empty() {
            self.colors.muted
        } else {
            text_color
        };

        // Reserve the right side for the case/regex toggles and match counter
        // so the query text never draws underneath them.
        let counter_w = if counter.is_empty() {
            0.0
        } else {
            self.measure_w(&counter, FontFamily::Ui, small)
        };
        let btn_h = (h - 8.0 * s).max(12.0 * s);
        let btn_pad = 5.0 * s;
        let case_w = self.measure_w("Aa", FontFamily::Ui, small) + btn_pad * 2.0;
        let regex_w = self.measure_w(".*", FontFamily::Ui, small) + btn_pad * 2.0;
        let word_w = self.measure_w("W", FontFamily::Ui, small) + btn_pad * 2.0;
        let nav_w = self.measure_w("↑", FontFamily::Ui, small).max(self.measure_w("↓", FontFamily::Ui, small)) + btn_pad * 2.0;
        let close_w = self.measure_w("×", FontFamily::Ui, small) + btn_pad * 2.0;
        let mut right = x + w - pad;
        let close_rect = Rect::new(right - close_w, y + 4.0 * s, close_w, btn_h);
        right = close_rect.x - 3.0 * s;
        let next_rect = Rect::new(right - nav_w, y + 4.0 * s, nav_w, btn_h);
        right = next_rect.x - 3.0 * s;
        let prev_rect = Rect::new(right - nav_w, y + 4.0 * s, nav_w, btn_h);
        right = prev_rect.x - 6.0 * s;
        if counter_w > 0.0 {
            right -= counter_w;
            self.text(
                right,
                y + (h - small * 1.35) * 0.5,
                small,
                self.colors.muted,
                FontFamily::Ui,
                &counter,
                false,
                Some(bar.tuple()),
            );
            right -= 6.0 * s;
        }
        let regex_rect = Rect::new(right - regex_w, y + 4.0 * s, regex_w, btn_h);
        let word_rect = Rect::new(regex_rect.x - 3.0 * s - word_w, y + 4.0 * s, word_w, btn_h);
        let case_rect = Rect::new(word_rect.x - 3.0 * s - case_w, y + 4.0 * s, case_w, btn_h);
        let input_right = (case_rect.x - 6.0 * s).max(x + pad);
        let input_clip = Some((x + pad, y, input_right, y + h));
        self.text(
            x + pad,
            y + (h - font * 1.35) * 0.5,
            font,
            color,
            FontFamily::Ui,
            &shown,
            false,
            input_clip,
        );
        for (rect, label, active, action) in [
            (case_rect, "Aa", case_sensitive, HitAction::SearchCase),
            (regex_rect, ".*", regex, HitAction::SearchRegex),
            (word_rect, "W", whole_word, HitAction::SearchWholeWord),
            (prev_rect, "↑", false, HitAction::SearchPrev),
            (next_rect, "↓", false, HitAction::SearchNext),
            (close_rect, "×", false, HitAction::SearchClose),
        ] {
            if active || self.hovered(&rect) {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    5.0 * s,
                    if active {
                        self.colors.accent_bg
                    } else {
                        self.colors.control_bg_hover
                    },
                );
            }
            self.text(
                rect.x + btn_pad,
                y + (h - small * 1.35) * 0.5,
                small,
                if active {
                    col(self.colors.accent, 1.0)
                } else {
                    self.colors.muted
                },
                FontFamily::Ui,
                label,
                active,
                Some(bar.tuple()),
            );
            self.register(rect, action, Some(bar));
        }
    }

    fn draw_palette(&mut self) {
        let Some(palette) = self.overlays.palette.as_ref() else {
            return;
        };
        let s = self.s();
        let query = palette.query.clone();
        let items = palette.items.clone();
        let selected = palette.selected;
        let rename = palette.rename;
        let area = Rect::new(0.0, 0.0, self.layout.width, self.layout.height);
        self.quad(area.x, area.y, area.w, area.h, [0.0, 0.0, 0.0, 0.35]);
        let w = (560.0 * s).min((self.layout.width - 32.0 * s).max(200.0));
        let row_h = 32.0 * s;
        let max_rows = items.len().clamp(1, 8);
        let h = 52.0 * s + max_rows as f32 * row_h + 10.0 * s;
        let x = (self.layout.width - w) * 0.5;
        let y = (self.layout.height * 0.18).max(24.0 * s);
        self.bordered(
            x,
            y,
            w,
            h,
            12.0 * s,
            col(self.colors.panel_bg, 0.98),
            1.0 * s,
            self.colors.control_border,
        );
        let pad = 16.0 * s;
        let font = 14.0 * s;
        let msg = self.msg();
        let shown = if query.is_empty() {
            if rename {
                msg.rename_tab_placeholder.to_string()
            } else {
                msg.palette_placeholder.to_string()
            }
        } else {
            query.clone()
        };
        let clip = Some((x + pad, y, x + w - pad, y + h));
        self.text(
            x + pad,
            y + 10.0 * s,
            font,
            if query.is_empty() {
                self.colors.muted
            } else {
                col(self.colors.fg, 0.98)
            },
            FontFamily::Ui,
            &shown,
            false,
            clip,
        );
        let divider_y = y + 50.0 * s;
        self.quad(
            x + pad,
            divider_y,
            w - 2.0 * pad,
            1.0 * self.s(),
            self.colors.border,
        );
        if items.is_empty() {
            if rename {
                return;
            }
            self.text(
                x + pad,
                divider_y + 10.0 * s,
                13.0 * s,
                self.colors.muted,
                FontFamily::Ui,
                msg.palette_empty,
                false,
                clip,
            );
            return;
        }
        let first = if selected >= 8 { selected + 1 - 8 } else { 0 };
        let visible = items.len().saturating_sub(first).min(8);
        for row in 0..visible {
            let index = first + row;
            let label = items[index].clone();
            let ry = divider_y + 6.0 * s + row as f32 * row_h;
            let rect = Rect::new(x + 8.0 * s, ry, w - 16.0 * s, row_h);
            if index == selected {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    7.0 * s,
                    self.colors.accent_bg,
                );
            }
            let text_y = ry + (row_h - 13.0 * s * 1.35) * 0.5;
            self.text(
                rect.x + 10.0 * s,
                text_y,
                13.0 * s,
                col(self.colors.fg, 0.97),
                FontFamily::Ui,
                &label,
                false,
                Some((x + pad, ry, x + w - pad, ry + row_h)),
            );
            self.register(rect, HitAction::PaletteItem(index), None);
        }
        if items.len() > 8 {
            let status = format!(
                "{} / {}   {}",
                selected + 1,
                items.len(),
                self.msg().palette_hint
            );
            self.text(
                x + pad,
                y + h - 20.0 * s,
                11.0 * s,
                self.colors.muted,
                FontFamily::Ui,
                &status,
                false,
                clip,
            );
        }
    }

    fn draw_paste_modal(&mut self) {
        let s = self.s();
        let area = Rect::new(0.0, 0.0, self.layout.width, self.layout.height);
        self.quad(area.x, area.y, area.w, area.h, [0.0, 0.0, 0.0, 0.45]);
        let w = (430.0 * s).min((self.layout.width - 28.0 * s).max(200.0));
        let h = 176.0 * s;
        let x = (self.layout.width - w) * 0.5;
        let y = (self.layout.height - h) * 0.5;
        self.bordered(
            x,
            y,
            w,
            h,
            12.0 * s,
            col(self.colors.panel_bg, 0.99),
            1.0 * s,
            self.colors.control_border,
        );
        let pad = 18.0 * s;
        let clip = Some((x + pad, y, x + w - pad, y + h));
        let msg = self.msg();
        self.text(
            x + pad,
            y + 16.0 * s,
            15.0 * s,
            col(self.colors.fg, 0.98),
            FontFamily::Ui,
            msg.paste_title,
            true,
            clip,
        );
        self.text(
            x + pad,
            y + 44.0 * s,
            12.5 * s,
            self.colors.muted,
            FontFamily::Ui,
            msg.paste_line1,
            false,
            clip,
        );
        self.text(
            x + pad,
            y + 62.0 * s,
            12.5 * s,
            self.colors.muted,
            FontFamily::Ui,
            msg.paste_line2,
            false,
            clip,
        );
        let btn_w = (w - 2.0 * pad - 10.0 * s) * 0.5;
        let btn_h = 34.0 * s;
        let btn_y = y + h - btn_h - 16.0 * s;
        let paste_rect = Rect::new(x + pad, btn_y, btn_w, btn_h);
        let cancel_rect = Rect::new(x + pad + btn_w + 10.0 * s, btn_y, btn_w, btn_h);
        let hover_paste = self.hovered(&paste_rect);
        self.rounded(
            paste_rect.x,
            paste_rect.y,
            paste_rect.w,
            paste_rect.h,
            8.0 * s,
            if hover_paste {
                self.colors.accent_bg
            } else {
                self.colors.control_bg
            },
        );
        self.text(
            paste_rect.x + 14.0 * s,
            paste_rect.y + (btn_h - 13.0 * s * 1.35) * 0.5,
            13.0 * s,
            col(self.colors.fg, 0.98),
            FontFamily::Ui,
            msg.paste_confirm,
            false,
            clip,
        );
        self.register(paste_rect, HitAction::PasteConfirm, None);
        let hover_cancel = self.hovered(&cancel_rect);
        self.rounded(
            cancel_rect.x,
            cancel_rect.y,
            cancel_rect.w,
            cancel_rect.h,
            8.0 * s,
            if hover_cancel {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            },
        );
        self.text(
            cancel_rect.x + 14.0 * s,
            cancel_rect.y + (btn_h - 13.0 * s * 1.35) * 0.5,
            13.0 * s,
            col(self.colors.fg, 0.96),
            FontFamily::Ui,
            msg.paste_cancel,
            false,
            clip,
        );
        self.register(cancel_rect, HitAction::PasteCancel, None);
    }

    fn draw_clipboard_read_modal(&mut self) {
        let s = self.s();
        let area = Rect::new(0.0, 0.0, self.layout.width, self.layout.height);
        self.quad(area.x, area.y, area.w, area.h, [0.0, 0.0, 0.0, 0.45]);
        let w = (430.0 * s).min((self.layout.width - 28.0 * s).max(200.0));
        let h = 176.0 * s;
        let x = (self.layout.width - w) * 0.5;
        let y = (self.layout.height - h) * 0.5;
        self.bordered(
            x,
            y,
            w,
            h,
            12.0 * s,
            col(self.colors.panel_bg, 0.99),
            1.0 * s,
            self.colors.control_border,
        );
        let pad = 18.0 * s;
        let clip = Some((x + pad, y, x + w - pad, y + h));
        let msg = self.msg();
        self.text(
            x + pad,
            y + 16.0 * s,
            15.0 * s,
            col(self.colors.fg, 0.98),
            FontFamily::Ui,
            msg.clipboard_read_title,
            true,
            clip,
        );
        self.text(
            x + pad,
            y + 44.0 * s,
            12.5 * s,
            self.colors.muted,
            FontFamily::Ui,
            msg.clipboard_read_line1,
            false,
            clip,
        );
        self.text(
            x + pad,
            y + 62.0 * s,
            12.5 * s,
            self.colors.muted,
            FontFamily::Ui,
            msg.clipboard_read_line2,
            false,
            clip,
        );
        let btn_w = (w - 2.0 * pad - 10.0 * s) * 0.5;
        let btn_h = 34.0 * s;
        let btn_y = y + h - btn_h - 16.0 * s;
        let confirm_rect = Rect::new(x + pad, btn_y, btn_w, btn_h);
        let cancel_rect = Rect::new(x + pad + btn_w + 10.0 * s, btn_y, btn_w, btn_h);
        let hover_confirm = self.hovered(&confirm_rect);
        self.rounded(
            confirm_rect.x,
            confirm_rect.y,
            confirm_rect.w,
            confirm_rect.h,
            8.0 * s,
            if hover_confirm {
                self.colors.accent_bg
            } else {
                self.colors.control_bg
            },
        );
        self.text(
            confirm_rect.x + 12.0 * s,
            confirm_rect.y + (btn_h - 13.0 * s * 1.35) * 0.5,
            12.5 * s,
            col(self.colors.fg, 0.98),
            FontFamily::Ui,
            msg.clipboard_read_confirm,
            false,
            clip,
        );
        self.register(confirm_rect, HitAction::ClipboardReadConfirm, None);
        let hover_cancel = self.hovered(&cancel_rect);
        self.rounded(
            cancel_rect.x,
            cancel_rect.y,
            cancel_rect.w,
            cancel_rect.h,
            8.0 * s,
            if hover_cancel {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            },
        );
        self.text(
            cancel_rect.x + 12.0 * s,
            cancel_rect.y + (btn_h - 13.0 * s * 1.35) * 0.5,
            12.5 * s,
            col(self.colors.fg, 0.96),
            FontFamily::Ui,
            msg.clipboard_read_cancel,
            false,
            clip,
        );
        self.register(cancel_rect, HitAction::ClipboardReadCancel, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_toggle_row(
        &mut self,
        y: f32,
        inner_x: f32,
        inner_w: f32,
        label_x: f32,
        rtl: bool,
        label: &str,
        on: bool,
        action: HitAction,
        clip: Rect,
        row_h: f32,
    ) {
        let s = self.s();
        let body_size = 11.5 * s;
        let small_size = 9.5 * s;
        let fg = col(self.colors.fg, 1.0);
        let accent = self.colors.accent;
        let rect = Rect::new(inner_x, y, inner_w, row_h);
        if self.hovered(&rect) {
            self.rounded(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                7.0 * s,
                self.colors.control_bg_hover,
            );
        }
        self.row_label(
            y,
            label_x,
            rtl,
            label,
            body_size,
            fg,
            small_size,
            clip,
            row_h,
        );
        let sw_w = 36.0 * s;
        let sw_h = 20.0 * s;
        let sw_x = if rtl {
            inner_x
        } else {
            inner_x + inner_w - sw_w
        };
        let sw_y = y + (row_h - sw_h) * 0.5;
        let sw_bg = if on {
            col(accent, 0.85)
        } else {
            self.colors.control_bg
        };
        self.bordered(
            sw_x,
            sw_y,
            sw_w,
            sw_h,
            10.0 * s,
            sw_bg,
            1.0 * s,
            if on {
                col(accent, 0.9)
            } else {
                self.colors.control_border
            },
        );
        let knob = 14.0 * s;
        let knob_x = if on {
            sw_x + sw_w - knob - 3.0 * s
        } else {
            sw_x + 3.0 * s
        };
        self.rounded(
            knob_x,
            sw_y + 3.0 * s,
            knob,
            knob,
            knob * 0.5,
            col([255, 255, 255], 0.95),
        );
        self.register(rect, action, Some(clip));
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_cycle_row(
        &mut self,
        y: f32,
        inner_x: f32,
        inner_w: f32,
        label_x: f32,
        rtl: bool,
        label: &str,
        value: &str,
        action: HitAction,
        clip: Rect,
        row_h: f32,
    ) {
        let s = self.s();
        let body_size = 11.5 * s;
        let small_size = 9.5 * s;
        let fg = col(self.colors.fg, 1.0);
        let rect = Rect::new(inner_x, y, inner_w, row_h);
        if self.hovered(&rect) {
            self.rounded(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                7.0 * s,
                self.colors.control_bg_hover,
            );
        }
        self.row_label(
            y,
            label_x,
            rtl,
            label,
            body_size,
            fg,
            small_size,
            clip,
            row_h,
        );
        let pill_w = 68.0 * s;
        let pill_h = 22.0 * s;
        let pill_x = if rtl {
            inner_x
        } else {
            inner_x + inner_w - pill_w
        };
        let pill_y = y + (row_h - pill_h) * 0.5;
        let pill = Rect::new(pill_x, pill_y, pill_w, pill_h);
        self.bordered(
            pill.x,
            pill.y,
            pill.w,
            pill.h,
            8.0 * s,
            self.colors.control_bg,
            1.0 * s,
            self.colors.control_border,
        );
        let shown = self.elide(value, FontFamily::Ui, 10.0 * s, (pill_w - 10.0 * s).max(8.0));
        self.text_aligned(
            pill,
            &shown,
            10.0 * s,
            fg,
            FontFamily::Ui,
            false,
            Align::Center,
            Some(clip.tuple()),
        );
        self.register(rect, action, Some(clip));
    }

    fn draw_settings(&mut self, panel: Rect) {
        let s = self.s();
        let c_bg = self.colors.panel_bg;
        let panel_alpha = if self.colors.light { 0.90 } else { 0.86 };
        self.quad_clip = None;
        self.quad(panel.x, panel.y, panel.w, panel.h, col(c_bg, panel_alpha));
        let border_x = if self.layout.rtl {
            panel.right() - 1.0 * s
        } else {
            panel.x
        };
        self.quad(border_x, panel.y, 1.0 * s, panel.h, self.colors.border);
        self.ui.panel_rect = Some(panel);

        let rtl = self.layout.rtl;
        let lang = self.lang;
        let msg = self.msg();
        let heading_size = 10.0 * s;
        let body_size = 11.5 * s;
        let small_size = 9.5 * s;
        let fg = col(self.colors.fg, 1.0);
        let muted = self.colors.muted;
        let accent = self.colors.accent;

        let pad = 16.0 * s;
        let inner_x = panel.x + pad;
        let inner_w = (panel.w - 2.0 * pad - 4.0 * s).max(10.0);
        let label_x = if rtl { inner_x + inner_w } else { inner_x };

        // Build dropdown data before mutating the frame builder. Colour
        // families are separate from the appearance mode: each swatch shows
        // that family's table for the currently resolved light/dark mode.
        let light = self.theme.light;
        let theme_items: Vec<DropdownItem> = COLOR_THEMES
            .iter()
            .filter_map(|id| {
                let theme = theme_for_color(self.presets, id, light)?;
                Some(DropdownItem {
                    id: (*id).to_string(),
                    label: theme_label(lang, id, &theme.name),
                    sub: if theme.light {
                        msg.theme_light.to_string()
                    } else {
                        msg.theme_dark.to_string()
                    },
                    swatches: [
                        theme.background.clone(),
                        theme.accent.clone(),
                        theme
                            .palette
                            .get(2)
                            .cloned()
                            .unwrap_or_else(|| theme.foreground.clone()),
                        theme.foreground.clone(),
                    ],
                })
            })
            .collect();
        let starship_items: Vec<DropdownItem> = STARSHIP_THEMES
            .iter()
            .filter_map(|palette_id| {
                let short = palette_short(palette_id);
                let theme = self.presets.themes.get(short)?;
                Some(DropdownItem {
                    id: (*palette_id).to_string(),
                    label: theme_label(lang, short, &theme.name),
                    sub: if theme.light {
                        msg.theme_light.to_string()
                    } else {
                        msg.theme_dark.to_string()
                    },
                    swatches: [
                        theme.background.clone(),
                        theme.accent.clone(),
                        theme
                            .palette
                            .get(2)
                            .cloned()
                            .unwrap_or_else(|| theme.foreground.clone()),
                        theme.foreground.clone(),
                    ],
                })
            })
            .collect();
        let current_theme_label = theme_label(lang, &self.config.theme, &self.theme.name);
        let current_theme_sub = if self.theme.light {
            msg.theme_light
        } else {
            msg.theme_dark
        };
        let current_theme_swatches = [
            self.theme.background.clone(),
            self.theme.accent.clone(),
            self.theme
                .palette
                .get(2)
                .cloned()
                .unwrap_or_else(|| self.theme.foreground.clone()),
            self.theme.foreground.clone(),
        ];
        let starship_current = starship_items
            .iter()
            .find(|item| item.id == self.config.starship_theme)
            .or_else(|| starship_items.first());
        let (starship_label, starship_sub, starship_swatches) = match starship_current {
            Some(item) => (item.label.clone(), item.sub.clone(), item.swatches.clone()),
            None => (
                "Darky Blue".to_string(),
                msg.theme_dark.to_string(),
                [
                    "#10161D".to_string(),
                    "#94B9F8".to_string(),
                    "#8CD2A0".to_string(),
                    "#F3F7FD".to_string(),
                ],
            ),
        };
        let active_shell = shell_id_from_config(&self.config.shell);

        // Fixed header; only the body below scrolls.
        let header_h = 62.0 * s;
        let header_clip = Rect::new(panel.x, panel.y, panel.w, header_h);
        let body = Rect::new(
            panel.x,
            panel.y + header_h,
            panel.w,
            (panel.h - header_h).max(1.0),
        );
        let clip = body;
        self.quad_clip = Some(body);

        let mut y = body.y + 18.0 * s - self.ui.settings_scroll;

        // ── Appearance mode (segmented control) ──────
        self.section_heading(
            y,
            label_x,
            inner_w,
            rtl,
            msg.appearance_mode,
            heading_size,
            clip,
        );
        y += 18.0 * s;
        let mode_gap = 4.0 * s;
        let mode_w = (inner_w - 2.0 * mode_gap) / 3.0;
        let mode_h = 32.0 * s;
        for (idx, id) in MODES.iter().enumerate() {
            let mx = if rtl {
                inner_x + inner_w - (idx as f32 + 1.0) * mode_w - idx as f32 * mode_gap
            } else {
                inner_x + idx as f32 * (mode_w + mode_gap)
            };
            let rect = Rect::new(mx, y, mode_w, mode_h);
            let active = self.config.mode == *id;
            let hovered = self.hovered(&rect);
            let bg = if active {
                col(accent, 0.18)
            } else if hovered {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            };
            let border = if active {
                col(accent, 0.6)
            } else {
                self.colors.control_border
            };
            self.bordered(rect.x, rect.y, rect.w, rect.h, 8.0 * s, bg, 1.0 * s, border);
            let label = match *id {
                "light" => msg.mode_light,
                "dark" => msg.mode_dark,
                _ => msg.mode_system,
            };
            let shown = self.elide(
                label,
                FontFamily::Ui,
                10.5 * s,
                (mode_w - 8.0 * s).max(10.0),
            );
            self.text_aligned(
                rect,
                &shown,
                10.5 * s,
                if active { col(accent, 1.0) } else { fg },
                FontFamily::Ui,
                active,
                Align::Center,
                Some(clip.tuple()),
            );
            self.register(rect, HitAction::Mode((*id).to_string()), Some(clip));
        }
        y += mode_h + 6.0 * s;
        let mode_hint = self.elide(msg.mode_hint, FontFamily::Ui, small_size, inner_w);
        let mode_hint_w = self.measure_w(&mode_hint, FontFamily::Ui, small_size);
        let mode_hint_x = if rtl { label_x - mode_hint_w } else { inner_x };
        self.text(
            mode_hint_x,
            y,
            small_size,
            muted,
            FontFamily::Ui,
            &mode_hint,
            false,
            Some(clip.tuple()),
        );
        y += small_size * 1.35 + 10.0 * s;
        y = self.section_divider(y, 12.0 * s, inner_x, inner_w, s);

        // ── Color theme (dropdown) ───────────────────
        self.section_heading(
            y,
            label_x,
            inner_w,
            rtl,
            msg.color_theme,
            heading_size,
            clip,
        );
        y += 18.0 * s;
        let btn_h = 34.0 * s;
        let theme_btn = Rect::new(inner_x, y, inner_w, btn_h);
        let theme_open = self.ui.theme_menu_open;
        self.draw_select_button(
            theme_btn,
            &current_theme_label,
            current_theme_sub,
            &current_theme_swatches,
            theme_open,
            clip,
            HitAction::ThemeMenuToggle,
        );
        y += btn_h + 14.0 * s;
        y = self.section_divider(y, 12.0 * s, inner_x, inner_w, s);

        // ── Surface ─────────────────────────────────
        self.section_heading(y, label_x, inner_w, rtl, msg.surface, heading_size, clip);
        y += 18.0 * s;
        let look_ids = ["glass", "matte", "solid"];
        let look_gap = 6.0 * s;
        let look_w = (inner_w - 2.0 * look_gap) / 3.0;
        let look_h = 40.0 * s;
        for (idx, id) in look_ids.iter().enumerate() {
            let Some(look) = self.presets.looks.get(*id) else {
                continue;
            };
            let lx = if rtl {
                inner_x + inner_w - (idx as f32 + 1.0) * look_w - idx as f32 * look_gap
            } else {
                inner_x + idx as f32 * (look_w + look_gap)
            };
            let rect = Rect::new(lx, y, look_w, look_h);
            self.draw_look_card(rect, id, look, clip, inner_x, inner_w, lang, msg);
        }
        y += look_h + 12.0 * s;

        let opacity = self.config.opacity;
        self.slider(
            &mut y,
            inner_x,
            inner_w,
            label_x,
            rtl,
            msg.opacity,
            &fmt_percent(lang, opacity),
            SliderKind::Opacity,
            opacity,
            clip,
            panel,
        );
        if !self.ui.transparent {
            let hint = self.elide(msg.opacity_unavailable, FontFamily::Ui, small_size, inner_w);
            let hint_w = self.measure_w(&hint, FontFamily::Ui, small_size);
            let hint_x = if rtl { label_x - hint_w } else { inner_x };
            self.text(
                hint_x,
                y - 6.0 * s,
                small_size,
                muted,
                FontFamily::Ui,
                &hint,
                false,
                Some(clip.tuple()),
            );
            y += small_size * 1.35 + 4.0 * s;
        }
        if !self.config.background_image.trim().is_empty() {
            let blur = self.config.background_blur.clamp(0.0, 1.0);
            self.slider(
                &mut y,
                inner_x,
                inner_w,
                label_x,
                rtl,
                msg.background_blur,
                &fmt_percent(lang, blur),
                SliderKind::BackgroundBlur,
                blur,
                clip,
                panel,
            );
        }
        y = self.section_divider(y, 10.0 * s, inner_x, inner_w, s);

        // ── Typography ──────────────────────────────
        self.section_heading(y, label_x, inner_w, rtl, msg.typography, heading_size, clip);
        y += 18.0 * s;
        let row_h = 32.0 * s;
        let label_w = 120.0 * s;
        if !cfg!(target_os = "android") {
            let font_label = msg.font_family;
            self.row_label(
                y, label_x, rtl, font_label, body_size, fg, small_size, clip, row_h,
            );
            let btn_w = (inner_w - label_w).max(80.0 * s);
            let btn_x = if rtl {
                inner_x
            } else {
                inner_x + inner_w - btn_w
            };
            let ff_rect = Rect::new(btn_x, y, btn_w, row_h);
            let ff_raw = if self.config.font_family == "monospace" {
                msg.font_system.to_string()
            } else {
                self.config.font_family.clone()
            };
            let ff_text = self.elide(
                &ff_raw,
                FontFamily::Ui,
                11.0 * s,
                (btn_w - 34.0 * s).max(10.0),
            );
            let ff_hover = self.hovered(&ff_rect);
            self.bordered(
                ff_rect.x,
                ff_rect.y,
                ff_rect.w,
                ff_rect.h,
                8.0 * s,
                if ff_hover {
                    self.colors.control_bg_hover
                } else {
                    self.colors.control_bg
                },
                1.0 * s,
                self.colors.control_border,
            );
            let ff_inner = ff_rect.inset(9.0 * s, 0.0);
            let ff_clip = ff_rect.inset(4.0 * s, 0.0);
            self.text_aligned(
                ff_inner,
                &ff_text,
                11.0 * s,
                fg,
                FontFamily::Ui,
                false,
                if rtl { Align::End } else { Align::Start },
                Some(ff_clip.tuple()),
            );
            self.text_aligned(
                ff_rect,
                "▾",
                10.0 * s,
                muted,
                FontFamily::Ui,
                false,
                if rtl { Align::Start } else { Align::End },
                Some(ff_clip.tuple()),
            );
            self.register(ff_rect, HitAction::FontFamily, Some(clip));
            y += row_h + 6.0 * s;
        }

        self.slider(
            &mut y,
            inner_x,
            inner_w,
            label_x,
            rtl,
            msg.font_size,
            &fmt_px(lang, self.config.font_size),
            SliderKind::FontSize,
            self.config.font_size,
            clip,
            panel,
        );
        self.slider(
            &mut y,
            inner_x,
            inner_w,
            label_x,
            rtl,
            msg.line_height,
            &fmt_ratio(lang, self.config.line_height),
            SliderKind::LineHeight,
            self.config.line_height,
            clip,
            panel,
        );
        self.slider(
            &mut y,
            inner_x,
            inner_w,
            label_x,
            rtl,
            msg.padding,
            &fmt_px(lang, self.config.padding),
            SliderKind::Padding,
            self.config.padding,
            clip,
            panel,
        );
        y = self.section_divider(y, 12.0 * s, inner_x, inner_w, s);

        // ── Terminal behaviour ──────────────────────
        self.section_heading(
            y,
            label_x,
            inner_w,
            rtl,
            msg.terminal_section,
            heading_size,
            clip,
        );
        y += 18.0 * s;
        let row_h = 32.0 * s;
        self.row_label(
            y,
            label_x,
            rtl,
            msg.cursor_style,
            body_size,
            fg,
            small_size,
            clip,
            row_h,
        );
        y += row_h;
        let style_gap = 4.0 * s;
        let style_w = (inner_w - style_gap * 2.0) / 3.0;
        let style_h = 30.0 * s;
        for (idx, (id, label)) in [
            ("block", msg.cursor_block),
            ("bar", msg.cursor_bar),
            ("underline", msg.cursor_underline),
        ]
        .iter()
        .enumerate()
        {
            let bx = if rtl {
                inner_x + inner_w - (idx as f32 + 1.0) * style_w - idx as f32 * style_gap
            } else {
                inner_x + idx as f32 * (style_w + style_gap)
            };
            let rect = Rect::new(bx, y, style_w, style_h);
            let active = self.config.cursor_style == *id;
            let hovered = self.hovered(&rect);
            let bg = if active {
                col(accent, 0.16)
            } else if hovered {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            };
            let border = if active {
                col(accent, 0.55)
            } else {
                self.colors.control_border
            };
            self.bordered(rect.x, rect.y, rect.w, rect.h, 7.0 * s, bg, 1.0 * s, border);
            let shown = self.elide(label, FontFamily::Ui, 10.0 * s, (style_w - 8.0 * s).max(10.0));
            self.text_aligned(
                rect,
                &shown,
                10.0 * s,
                if active { col(accent, 1.0) } else { fg },
                FontFamily::Ui,
                active,
                Align::Center,
                Some(clip.tuple()),
            );
            self.register(
                rect,
                HitAction::CursorStyle((*id).to_string()),
                Some(clip),
            );
        }
        y += style_h + 8.0 * s;
        self.draw_toggle_row(
            y,
            inner_x,
            inner_w,
            label_x,
            rtl,
            msg.cursor_blink,
            self.config.cursor_blink,
            HitAction::CursorBlinkToggle,
            clip,
            row_h,
        );
        y += row_h + 2.0 * s;
        self.draw_toggle_row(
            y,
            inner_x,
            inner_w,
            label_x,
            rtl,
            msg.close_on_exit,
            self.config.close_on_exit,
            HitAction::CloseOnExitToggle,
            clip,
            row_h,
        );
        y += row_h + 2.0 * s;
        self.draw_toggle_row(
            y,
            inner_x,
            inner_w,
            label_x,
            rtl,
            msg.confirm_paste,
            self.config.confirm_paste,
            HitAction::ConfirmPasteToggle,
            clip,
            row_h,
        );
        y += row_h + 2.0 * s;
        self.draw_toggle_row(
            y,
            inner_x,
            inner_w,
            label_x,
            rtl,
            msg.allow_osc52,
            self.config.allow_osc52,
            HitAction::AllowOsc52Toggle,
            clip,
            row_h,
        );
        y += row_h + 8.0 * s;
        let policy_label = match self.config.osc52_read_policy.as_str() {
            "ask" => msg.osc52_read_ask,
            "on" => msg.osc52_read_on,
            _ => msg.osc52_read_off,
        };
        self.draw_cycle_row(
            y,
            inner_x,
            inner_w,
            label_x,
            rtl,
            msg.osc52_read_policy,
            policy_label,
            HitAction::Osc52ReadPolicyToggle,
            clip,
            row_h,
        );
        y += row_h + 8.0 * s;
        y = self.section_divider(y, 12.0 * s, inner_x, inner_w, s);

        // ── Shell selector ──────────────────────────
        self.section_heading(y, label_x, inner_w, rtl, msg.shell, heading_size, clip);
        y += 18.0 * s;
        let shell_gap = 4.0 * s;
        let shell_ids = ["system", "bash", "zsh", "fish"];
        let shell_w = (inner_w - shell_gap * 3.0) / 4.0;
        let shell_h = 30.0 * s;
        for (idx, id) in shell_ids.iter().enumerate() {
            let bx = if rtl {
                inner_x + inner_w - (idx as f32 + 1.0) * shell_w - idx as f32 * shell_gap
            } else {
                inner_x + idx as f32 * (shell_w + shell_gap)
            };
            let rect = Rect::new(bx, y, shell_w, shell_h);
            let active = active_shell == Some(*id);
            let hovered = self.hovered(&rect);
            let bg = if active {
                col(accent, 0.16)
            } else if hovered {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            };
            let border = if active {
                col(accent, 0.55)
            } else {
                self.colors.control_border
            };
            self.bordered(rect.x, rect.y, rect.w, rect.h, 7.0 * s, bg, 1.0 * s, border);
            let label = if *id == "system" {
                msg.shell_system.to_string()
            } else {
                shell_display_name(id).to_string()
            };
            let shown = self.elide(
                &label,
                FontFamily::Ui,
                10.0 * s,
                (shell_w - 8.0 * s).max(10.0),
            );
            self.text_aligned(
                rect,
                &shown,
                10.0 * s,
                if active { col(accent, 1.0) } else { fg },
                FontFamily::Ui,
                active,
                Align::Center,
                Some(clip.tuple()),
            );
            self.register(rect, HitAction::ShellSelect((*id).to_string()), Some(clip));
        }
        y += shell_h + 7.0 * s;
        let shell_hint = msg.shell_hint;
        let hint_w = self.measure_w(shell_hint, FontFamily::Ui, small_size);
        let hint_x = if rtl { label_x - hint_w } else { inner_x };
        self.text(
            hint_x,
            y,
            small_size,
            muted,
            FontFamily::Ui,
            shell_hint,
            false,
            Some(clip.tuple()),
        );
        y += small_size * 1.35 + 7.0 * s;
        if let Some(notice) = self.ui.settings_notice.clone() {
            let (text, is_error) = notice;
            let color = if is_error {
                [0.95, 0.5, 0.5, 1.0]
            } else {
                col(accent, 1.0)
            };
            let shown = self.elide(&text, FontFamily::Ui, 10.0 * s, inner_w);
            let text_w = self.measure_w(&shown, FontFamily::Ui, 10.0 * s);
            let nx = if rtl { label_x - text_w } else { inner_x };
            self.text(
                nx,
                y,
                10.0 * s,
                color,
                FontFamily::Ui,
                &shown,
                false,
                Some(clip.tuple()),
            );
            y += 10.0 * s * 1.35 + 7.0 * s;
        }
        y = self.section_divider(y, 12.0 * s, inner_x, inner_w, s);

        // ── Profiles ────────────────────────────────
        self.section_heading(y, label_x, inner_w, rtl, msg.profiles, heading_size, clip);
        y += 18.0 * s;
        let prof_gap = 6.0 * s;
        let prof_w = (inner_w - prof_gap) * 0.5;
        let prof_h = 32.0 * s;
        let prof_labels = [
            (
                "new_tab_profile",
                crate::i18n::palette_label(lang, "new_tab_profile")
                    .unwrap_or("New tab with profile..."),
            ),
            (
                "switch_profile",
                crate::i18n::palette_label(lang, "switch_profile").unwrap_or("Switch profile..."),
            ),
        ];
        for (idx, (id, label)) in prof_labels.iter().enumerate() {
            let bx = if rtl {
                inner_x + inner_w - (idx as f32 + 1.0) * prof_w - idx as f32 * prof_gap
            } else {
                inner_x + idx as f32 * (prof_w + prof_gap)
            };
            let rect = Rect::new(bx, y, prof_w, prof_h);
            let hovered = self.hovered(&rect);
            self.bordered(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                8.0 * s,
                if hovered {
                    self.colors.control_bg_hover
                } else {
                    self.colors.control_bg
                },
                1.0 * s,
                self.colors.control_border,
            );
            let shown = self.elide(label, FontFamily::Ui, 10.5 * s, (prof_w - 12.0 * s).max(10.0));
            self.text_aligned(
                rect,
                &shown,
                10.5 * s,
                fg,
                FontFamily::Ui,
                false,
                Align::Center,
                Some(clip.tuple()),
            );
            self.register(
                rect,
                HitAction::PaletteCommand((*id).to_string()),
                Some(clip),
            );
        }
        y += prof_h + 14.0 * s;
        y = self.section_divider(y, 12.0 * s, inner_x, inner_w, s);

        // ── Starship prompt theme ───────────────────
        self.section_heading(y, label_x, inner_w, rtl, msg.starship, heading_size, clip);
        y += 18.0 * s;
        let starship_btn = Rect::new(inner_x, y, inner_w, btn_h);
        let starship_open = self.ui.starship_menu_open;
        let starship_menu = Some((starship_btn, starship_open));
        self.draw_select_button(
            starship_btn,
            &starship_label,
            &starship_sub,
            &starship_swatches,
            starship_open,
            clip,
            HitAction::StarshipMenuToggle,
        );
        y += btn_h + 6.0 * s;
        let starship_hint = msg.starship_hint;
        let shint_w = self.measure_w(starship_hint, FontFamily::Ui, small_size);
        let shint_x = if rtl { label_x - shint_w } else { inner_x };
        self.text(
            shint_x,
            y,
            small_size,
            muted,
            FontFamily::Ui,
            starship_hint,
            false,
            Some(clip.tuple()),
        );
        y += small_size * 1.35 + 14.0 * s;
        y = self.section_divider(y, 12.0 * s, inner_x, inner_w, s);

        // ── Restore previous session toggle ──────────
        let restore_rect = Rect::new(inner_x, y, inner_w, row_h);
        let restore_hover = self.hovered(&restore_rect);
        if restore_hover {
            self.rounded(
                restore_rect.x,
                restore_rect.y,
                restore_rect.w,
                restore_rect.h,
                7.0 * s,
                self.colors.control_bg_hover,
            );
        }
        let restore_on = self.config.restore_session;
        self.row_label(
            y,
            label_x,
            rtl,
            msg.restore_session,
            body_size,
            fg,
            small_size,
            clip,
            row_h,
        );
        let restore_sw_w = 36.0 * s;
        let restore_sw_h = 20.0 * s;
        let restore_sw_x = if rtl {
            inner_x
        } else {
            inner_x + inner_w - restore_sw_w
        };
        let restore_sw_y = y + (row_h - restore_sw_h) * 0.5;
        let restore_sw_bg = if restore_on {
            col(accent, 0.85)
        } else {
            self.colors.control_bg
        };
        self.bordered(
            restore_sw_x,
            restore_sw_y,
            restore_sw_w,
            restore_sw_h,
            10.0 * s,
            restore_sw_bg,
            1.0 * s,
            if restore_on {
                col(accent, 0.9)
            } else {
                self.colors.control_border
            },
        );
        let restore_knob = 14.0 * s;
        let restore_knob_x = if restore_on {
            restore_sw_x + restore_sw_w - restore_knob - 3.0 * s
        } else {
            restore_sw_x + 3.0 * s
        };
        self.rounded(
            restore_knob_x,
            restore_sw_y + 3.0 * s,
            restore_knob,
            restore_knob,
            restore_knob * 0.5,
            col([255, 255, 255], 0.95),
        );
        self.register(restore_rect, HitAction::RestoreSessionToggle, Some(clip));
        y += row_h + 2.0 * s;
        let restore_hint = msg.restore_session_hint;
        let restore_hint_w = self.measure_w(restore_hint, FontFamily::Ui, small_size);
        let restore_hint_x = if rtl {
            label_x - restore_hint_w
        } else {
            inner_x
        };
        self.text(
            restore_hint_x,
            y,
            small_size,
            muted,
            FontFamily::Ui,
            restore_hint,
            false,
            Some(clip.tuple()),
        );
        y += small_size * 1.35 + 12.0 * s;
        y = self.section_divider(y, 12.0 * s, inner_x, inner_w, s);

        // ── Android background survival guide ───────
        #[cfg(target_os = "android")]
        {
            self.section_heading(
                y,
                label_x,
                inner_w,
                rtl,
                msg.android_section,
                heading_size,
                clip,
            );
            y += 18.0 * s;
            let guide_rect = Rect::new(inner_x, y, inner_w, 34.0 * s);
            let guide_hover = self.hovered(&guide_rect);
            self.bordered(
                guide_rect.x,
                guide_rect.y,
                guide_rect.w,
                guide_rect.h,
                9.0 * s,
                if guide_hover {
                    self.colors.control_bg_hover
                } else {
                    self.colors.control_bg
                },
                1.0 * s,
                if guide_hover {
                    col(accent, 0.4)
                } else {
                    self.colors.control_border
                },
            );
            let guide_shown = self.elide(msg.android_guide_open, FontFamily::Ui, 11.5 * s, inner_w - 20.0 * s);
            self.text_aligned(
                guide_rect,
                &guide_shown,
                11.5 * s,
                fg,
                FontFamily::Ui,
                false,
                Align::Center,
                Some(clip.tuple()),
            );
            self.register(guide_rect, HitAction::AndroidGuide, Some(clip));
            y += 34.0 * s + 6.0 * s;
            let guide_hint = self.elide(msg.android_guide_hint, FontFamily::Ui, small_size, inner_w);
            let guide_hint_w = self.measure_w(&guide_hint, FontFamily::Ui, small_size);
            let guide_hint_x = if rtl { label_x - guide_hint_w } else { inner_x };
            self.text(
                guide_hint_x,
                y,
                small_size,
                muted,
                FontFamily::Ui,
                &guide_hint,
                false,
                Some(clip.tuple()),
            );
            y += small_size * 1.35 + 12.0 * s;
            y = self.section_divider(y, 12.0 * s, inner_x, inner_w, s);
        }

        // Reset button.
        let reset_rect = Rect::new(inner_x, y, inner_w, 34.0 * s);
        let reset_hover = self.hovered(&reset_rect);
        self.bordered(
            reset_rect.x,
            reset_rect.y,
            reset_rect.w,
            reset_rect.h,
            9.0 * s,
            if reset_hover {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            },
            1.0 * s,
            if reset_hover {
                col(accent, 0.35)
            } else {
                self.colors.control_border
            },
        );
        self.text_aligned(
            reset_rect,
            msg.reset_defaults,
            11.5 * s,
            fg,
            FontFamily::Ui,
            false,
            Align::Center,
            Some(clip.tuple()),
        );
        self.register(reset_rect, HitAction::Reset, Some(clip));
        y += 34.0 * s + 10.0 * s;

        // Link to the archived desktop edition on GitHub.
        let link_rect = Rect::new(inner_x, y, inner_w, 32.0 * s);
        let link_hover = self.hovered(&link_rect);
        self.bordered(
            link_rect.x,
            link_rect.y,
            link_rect.w,
            link_rect.h,
            9.0 * s,
            if link_hover {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            },
            1.0 * s,
            if link_hover {
                col(accent, 0.4)
            } else {
                self.colors.control_border
            },
        );
        let arrow_w = 20.0 * s;
        let arrow_rect = Rect::new(
            if rtl {
                link_rect.x + 6.0 * s
            } else {
                link_rect.right() - arrow_w - 6.0 * s
            },
            link_rect.y,
            arrow_w,
            link_rect.h,
        );
        let (link_text_x, link_text_w) = if rtl {
            (
                arrow_rect.right() + 4.0 * s,
                (link_rect.right() - arrow_rect.right() - 12.0 * s).max(1.0),
            )
        } else {
            (
                link_rect.x + 12.0 * s,
                (arrow_rect.x - link_rect.x - 16.0 * s).max(1.0),
            )
        };
        let link_shown = self.elide(msg.legacy_repo, FontFamily::Ui, 11.0 * s, link_text_w);
        self.text_aligned(
            Rect::new(link_text_x, link_rect.y, link_text_w, link_rect.h),
            &link_shown,
            11.0 * s,
            if link_hover { col(accent, 1.0) } else { fg },
            FontFamily::Ui,
            false,
            if rtl { Align::End } else { Align::Start },
            Some(clip.tuple()),
        );
        self.text_aligned(
            arrow_rect,
            "↗",
            11.0 * s,
            col(accent, 1.0),
            FontFamily::Ui,
            true,
            Align::Center,
            Some(clip.tuple()),
        );
        self.register(
            link_rect,
            HitAction::OpenLink(LEGACY_REPO_URL.to_string()),
            Some(clip),
        );
        y += 32.0 * s + 18.0 * s;

        let content_h = y + self.ui.settings_scroll - body.y;
        let max_scroll = (content_h - body.h).max(0.0);
        self.ui.max_settings_scroll = max_scroll;
        if self.ui.settings_scroll > max_scroll {
            self.ui.settings_scroll = max_scroll;
        }
        self.quad_clip = None;

        // Scrollbar.
        if max_scroll > 0.0 {
            let bar_w = 3.0 * s;
            let bar_x = if rtl {
                panel.x + 3.0 * s
            } else {
                panel.right() - 6.0 * s
            };
            let bar_y = body.y + 6.0 * s;
            let bar_h = body.h - 12.0 * s;
            self.rounded(
                bar_x,
                bar_y,
                bar_w,
                bar_h,
                bar_w * 0.5,
                col(self.colors.fg, 0.08),
            );
            let thumb_h = (bar_h * (body.h / content_h)).clamp(24.0 * s, bar_h);
            let thumb_y = bar_y + (bar_h - thumb_h) * (self.ui.settings_scroll / max_scroll);
            self.rounded(
                bar_x,
                thumb_y,
                bar_w,
                thumb_h,
                bar_w * 0.5,
                col(self.colors.fg, 0.28),
            );
        }

        // Fixed header: title, subtitle, close button and divider.
        let title_size = 15.0 * s;
        let title = msg.appearance;
        let title_w = self.measure_w(title, FontFamily::Ui, title_size);
        let title_x = if rtl { label_x - title_w } else { label_x };
        self.text(
            title_x,
            panel.y + 16.0 * s,
            title_size,
            fg,
            FontFamily::Ui,
            title,
            true,
            Some(header_clip.tuple()),
        );
        let sub = msg.appearance_subtitle;
        let sub_size = 11.0 * s;
        let sub_w = self.measure_w(sub, FontFamily::Ui, sub_size);
        let sub_x = if rtl { label_x - sub_w } else { label_x };
        self.text(
            sub_x,
            panel.y + 38.0 * s,
            sub_size,
            muted,
            FontFamily::Ui,
            sub,
            false,
            Some(header_clip.tuple()),
        );
        let close_sz = 26.0 * s;
        let close_rect = Rect::new(
            if rtl {
                inner_x
            } else {
                inner_x + inner_w - close_sz
            },
            panel.y + 12.0 * s,
            close_sz,
            close_sz,
        );
        let close_hover = self.hovered(&close_rect);
        if close_hover {
            self.rounded(
                close_rect.x,
                close_rect.y,
                close_rect.w,
                close_rect.h,
                7.0 * s,
                self.colors.control_bg_hover,
            );
        }
        self.text_aligned(
            close_rect,
            "×",
            14.0 * s,
            if close_hover { fg } else { muted },
            FontFamily::Ui,
            false,
            Align::Center,
            None,
        );
        self.quad(
            inner_x,
            panel.y + header_h - 1.0 * s,
            inner_w,
            1.0 * s,
            self.colors.control_border,
        );
        if close_hover {
            let label = msg.close_settings;
            self.tooltip_under(close_rect, label);
        }
        self.register(close_rect, HitAction::SettingsClose, Some(header_clip));

        // Open dropdown menus are painted last so they cover the body and
        // their hit boxes win over the controls underneath.
        self.overlay_layer = true;
        if theme_open {
            let selected = self.config.theme.clone();
            self.draw_dropdown_menu(theme_btn, &theme_items, &selected, body, true);
        }
        if let Some((starship_btn, starship_open)) = starship_menu {
            if starship_open {
                let selected = self.config.starship_theme.clone();
                self.draw_dropdown_menu(starship_btn, &starship_items, &selected, body, false);
            }
        }
        self.overlay_layer = false;
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_select_button(
        &mut self,
        rect: Rect,
        label: &str,
        sub: &str,
        swatches: &[String; 4],
        open: bool,
        clip: Rect,
        action: HitAction,
    ) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let hovered = self.hovered(&rect);
        let bg = if open {
            self.colors.accent_bg
        } else if hovered {
            self.colors.control_bg_hover
        } else {
            self.colors.control_bg
        };
        let border = if open {
            col(self.colors.accent, 0.6)
        } else {
            self.colors.control_border
        };
        self.bordered(rect.x, rect.y, rect.w, rect.h, 9.0 * s, bg, 1.0 * s, border);

        let sw_w = 7.0 * s;
        let sw_h = 18.0 * s;
        let sw_total = sw_w * 4.0;
        let sw_x = if rtl {
            rect.right() - 10.0 * s - sw_total
        } else {
            rect.x + 10.0 * s
        };
        let sw_y = rect.y + (rect.h - sw_h) * 0.5;
        for (i, color) in swatches.iter().enumerate() {
            self.quad(sw_x + i as f32 * sw_w, sw_y, sw_w, sw_h, rgba(color, 1.0));
        }
        self.push_quad(
            Quad::rect(sw_x, sw_y, sw_total, sw_h, [0.0; 4])
                .rounded(4.0 * s)
                .bordered(1.0 * s, self.colors.control_border),
        );
        let chev_rect = Rect::new(
            if rtl {
                rect.x + 6.0 * s
            } else {
                rect.right() - 24.0 * s
            },
            rect.y,
            18.0 * s,
            rect.h,
        );
        let text_x = if rtl {
            chev_rect.right() + 4.0 * s
        } else {
            sw_x + sw_total + 8.0 * s
        };
        let text_right = if rtl {
            sw_x - 8.0 * s
        } else {
            chev_rect.x - 4.0 * s
        };
        let text_w = (text_right - text_x).max(0.0);
        let display = format!("{label}  ·  {sub}");
        let shown = self.elide(&display, FontFamily::Ui, 11.5 * s, text_w);
        let text_clip = Rect::new(text_x, rect.y, text_w.max(0.0), rect.h).intersect(&clip);
        self.text_aligned(
            Rect::new(text_x, rect.y, text_w, rect.h),
            &shown,
            11.5 * s,
            col(self.colors.fg, 1.0),
            FontFamily::Ui,
            false,
            if rtl { Align::End } else { Align::Start },
            text_clip.map(|r| r.tuple()).or(Some(clip.tuple())),
        );
        self.text_aligned(
            chev_rect,
            if open { "▴" } else { "▾" },
            10.0 * s,
            self.colors.muted,
            FontFamily::Ui,
            false,
            Align::Center,
            Some(clip.tuple()),
        );
        self.register(rect, action, Some(clip));
    }

    fn draw_dropdown_menu(
        &mut self,
        button: Rect,
        items: &[DropdownItem],
        selected: &str,
        body: Rect,
        is_theme: bool,
    ) {
        if items.is_empty() {
            return;
        }
        let s = self.s();
        let rtl = self.layout.rtl;
        let menu = dropdown_menu_rect(button, items.len(), body, s);
        self.quad_clip = Some(body);
        let menu_bg = mix_rgb(self.colors.panel_bg, [0, 0, 0], 0.18);
        self.push_quad(
            Quad::rect(menu.x, menu.y, menu.w, menu.h, col(menu_bg, 1.0))
                .rounded(10.0 * s)
                .bordered(1.0 * s, self.colors.control_border),
        );
        // Swallow clicks on the menu padding so they cannot reach the
        // controls painted underneath the dropdown.
        self.register(menu, HitAction::Noop, Some(body));
        let pad = 4.0 * s;
        let item_h = 30.0 * s;
        let clip_tuple = body.tuple();
        for (idx, item) in items.iter().enumerate() {
            let rect = Rect::new(
                menu.x + pad,
                menu.y + pad + idx as f32 * item_h,
                (menu.w - pad * 2.0).max(1.0),
                item_h,
            );
            let selected_item = item.id == selected;
            let hovered = self.hovered(&rect);
            if selected_item {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    7.0 * s,
                    self.colors.accent_bg,
                );
            } else if hovered {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    7.0 * s,
                    self.colors.control_bg_hover,
                );
            }
            let sw_w = 7.0 * s;
            let sw_h = 16.0 * s;
            let sw_total = sw_w * 4.0;
            let sw_x = if rtl {
                rect.right() - 8.0 * s - sw_total
            } else {
                rect.x + 8.0 * s
            };
            let sw_y = rect.y + (rect.h - sw_h) * 0.5;
            for (i, color) in item.swatches.iter().enumerate() {
                self.quad(sw_x + i as f32 * sw_w, sw_y, sw_w, sw_h, rgba(color, 1.0));
            }
            let check_w = 18.0 * s;
            let check_rect = Rect::new(
                if rtl {
                    rect.x + 4.0 * s
                } else {
                    rect.right() - 4.0 * s - check_w
                },
                rect.y,
                check_w,
                rect.h,
            );
            let text_x = if rtl {
                check_rect.right() + 4.0 * s
            } else {
                sw_x + sw_total + 8.0 * s
            };
            let text_right = if rtl {
                sw_x - 8.0 * s
            } else {
                check_rect.x - 4.0 * s
            };
            let text_w = (text_right - text_x).max(0.0);
            let display = format!("{}  ·  {}", item.label, item.sub);
            let shown = self.elide(&display, FontFamily::Ui, 11.0 * s, text_w);
            self.text_aligned(
                Rect::new(text_x, rect.y, text_w, rect.h),
                &shown,
                11.0 * s,
                if selected_item {
                    col(self.colors.accent, 1.0)
                } else {
                    col(self.colors.fg, 1.0)
                },
                FontFamily::Ui,
                selected_item,
                if rtl { Align::End } else { Align::Start },
                Some(clip_tuple),
            );
            if selected_item {
                self.text_aligned(
                    check_rect,
                    "✓",
                    11.0 * s,
                    col(self.colors.accent, 1.0),
                    FontFamily::Ui,
                    true,
                    Align::Center,
                    Some(clip_tuple),
                );
            }
            let action = if is_theme {
                HitAction::Theme(item.id.clone())
            } else {
                HitAction::StarshipPick(item.id.clone())
            };
            self.register(rect, action, Some(body));
        }
        self.quad_clip = None;
    }

    fn draw_dialog_button(&mut self, rect: Rect, label: &str, primary: bool, action: HitAction) {
        let s = self.s();
        let hovered = self.hovered(&rect);
        let (bg, border, fg) = if primary {
            (
                col(self.colors.accent, if hovered { 0.30 } else { 0.18 }),
                col(self.colors.accent, 0.6),
                col(self.colors.accent, 1.0),
            )
        } else {
            (
                if hovered {
                    self.colors.control_bg_hover
                } else {
                    self.colors.control_bg
                },
                self.colors.control_border,
                col(self.colors.fg, 0.96),
            )
        };
        self.bordered(rect.x, rect.y, rect.w, rect.h, 9.0 * s, bg, 1.0 * s, border);
        let shown = self.elide(label, FontFamily::Ui, 11.5 * s, (rect.w - 12.0 * s).max(10.0));
        self.text_aligned(
            rect,
            &shown,
            11.5 * s,
            fg,
            FontFamily::Ui,
            primary,
            Align::Center,
            None,
        );
        self.register(rect, action, None);
    }

    fn draw_android_help_modal(&mut self, full: Rect) {
        let s = self.s();
        let c = self.colors;
        let msg = self.msg();
        let rtl = self.layout.rtl;
        self.quad_clip = None;
        self.quad(full.x, full.y, full.w, full.h, [0.0, 0.0, 0.0, 0.46]);
        self.register(full, HitAction::Noop, None);

        let pad = 18.0 * s;
        let card_w = (440.0 * s).min((full.w - 24.0 * s).max(180.0));
        let content_w = (card_w - 2.0 * pad).max(60.0);
        let title_size = 15.0 * s;
        let body_size = 11.0 * s;
        let line_h = body_size * 1.35;
        let paragraph_gap = 6.0 * s;
        let btn_h = 34.0 * s;
        let btn_gap = 8.0 * s;

        let intro = self.wrap_text(msg.android_guide_intro, FontFamily::Ui, body_size, content_w);
        let step1 = self.wrap_text(msg.android_guide_battery, FontFamily::Ui, body_size, content_w);
        let step2 = self.wrap_text(msg.android_guide_phantom, FontFamily::Ui, body_size, content_w);
        let step3 =
            self.wrap_text(msg.android_guide_notifications, FontFamily::Ui, body_size, content_w);
        let mut content_h = 28.0 * s;
        for lines in [&intro, &step1, &step2, &step3] {
            content_h += lines.len() as f32 * line_h + paragraph_gap;
        }
        let buttons_h = btn_h * 2.0 + btn_gap;
        let card_h = (pad + content_h + buttons_h + pad).min(full.h - 16.0 * s);
        let card = Rect::new(
            full.center_x() - card_w * 0.5,
            full.center_y() - card_h * 0.5,
            card_w,
            card_h,
        );
        let card_bg = mix_rgb(c.panel_bg, [0, 0, 0], 0.12);
        self.bordered(
            card.x,
            card.y,
            card.w,
            card.h,
            14.0 * s,
            col(card_bg, 1.0),
            1.0 * s,
            col(c.fg, 0.14),
        );
        self.register(card, HitAction::Noop, None);

        let content_x = card.x + pad;
        let content_clip = Some((
            card.x + 4.0 * s,
            card.y,
            card.right() - 4.0 * s,
            card.bottom() - pad - buttons_h,
        ));
        let align = if rtl { Align::End } else { Align::Start };
        let mut y = card.y + pad;
        self.text_aligned(
            Rect::new(content_x, y, content_w, 24.0 * s),
            msg.android_guide_title,
            title_size,
            col(c.fg, 1.0),
            FontFamily::Ui,
            true,
            align,
            content_clip,
        );
        y += 28.0 * s;
        for (lines, color) in [
            (&intro, col(c.fg, 0.82)),
            (&step1, col(c.fg, 0.96)),
            (&step2, col(c.fg, 0.96)),
            (&step3, col(c.fg, 0.96)),
        ] {
            for line in lines {
                self.text_aligned(
                    Rect::new(content_x, y, content_w, line_h),
                    line,
                    body_size,
                    color,
                    FontFamily::Ui,
                    false,
                    align,
                    content_clip,
                );
                y += line_h;
            }
            y += paragraph_gap;
        }

        let btn_w = (content_w - btn_gap) * 0.5;
        let (start_x, end_x) = if rtl {
            (content_x + btn_w + btn_gap, content_x)
        } else {
            (content_x, content_x + btn_w + btn_gap)
        };
        let row1_y = card.bottom() - pad - buttons_h;
        let row2_y = row1_y + btn_h + btn_gap;
        self.draw_dialog_button(
            Rect::new(start_x, row1_y, btn_w, btn_h),
            msg.android_guide_app_settings,
            false,
            HitAction::AndroidOpenAppSettings,
        );
        self.draw_dialog_button(
            Rect::new(end_x, row1_y, btn_w, btn_h),
            msg.android_guide_dev_options,
            false,
            HitAction::AndroidOpenDeveloperSettings,
        );
        self.draw_dialog_button(
            Rect::new(start_x, row2_y, btn_w, btn_h),
            msg.android_guide_allow_notifications,
            true,
            HitAction::AndroidAllowNotifications,
        );
        self.draw_dialog_button(
            Rect::new(end_x, row2_y, btn_w, btn_h),
            msg.android_guide_close,
            false,
            HitAction::AndroidGuideClose,
        );
    }

    fn draw_shell_modal(&mut self, full: Rect) {
        let pending = self.ui.shell_pending.clone();
        let installing_id = self.ui.shell_installing.clone();
        let Some(shell_id) = pending.clone().or_else(|| installing_id.clone()) else {
            return;
        };
        let installing = installing_id.is_some();
        let s = self.s();
        let c = self.colors;
        let msg = self.msg();
        let rtl = self.layout.rtl;
        let accent_fg = if c.accent.iter().map(|v| *v as u32).sum::<u32>() > 3 * 165 {
            col([12, 18, 26], 1.0)
        } else {
            [1.0, 1.0, 1.0, 1.0]
        };
        self.quad_clip = None;
        self.quad(full.x, full.y, full.w, full.h, [0.0, 0.0, 0.0, 0.42]);
        self.register(
            full,
            if installing {
                HitAction::Noop
            } else {
                HitAction::ShellInstallCancel
            },
            None,
        );
        let card_w = (420.0 * s).min((full.w - 28.0 * s).max(120.0));
        let card_h = (if installing { 158.0 } else { 196.0 }) * s;
        let card = Rect::new(
            full.center_x() - card_w * 0.5,
            full.center_y() - card_h * 0.5,
            card_w,
            card_h,
        );
        let card_bg = mix_rgb(c.panel_bg, [0, 0, 0], 0.12);
        self.bordered(
            card.x,
            card.y,
            card.w,
            card.h,
            14.0 * s,
            col(card_bg, 1.0),
            1.0 * s,
            col(c.fg, 0.14),
        );
        self.register(card, HitAction::Noop, None);
        let pad = 20.0 * s;
        let content_x = card.x + pad;
        let content_w = (card.w - 2.0 * pad).max(10.0);
        let align = if rtl { Align::End } else { Align::Start };
        self.text_aligned(
            Rect::new(content_x, card.y + 18.0 * s, content_w, 22.0 * s),
            msg.shell_not_installed_title,
            14.0 * s,
            col(c.fg, 1.0),
            FontFamily::Ui,
            true,
            align,
            Some(card.tuple()),
        );
        let name = shell_display_name(&shell_id);
        if installing {
            self.ui.shell_pending = None;
            let line = fmt_arg(msg.shell_installing, name);
            let shown = self.elide(&line, FontFamily::Ui, 12.0 * s, content_w);
            self.text_aligned(
                Rect::new(content_x, card.y + 64.0 * s, content_w, 22.0 * s),
                &shown,
                12.0 * s,
                col(c.fg, 0.88),
                FontFamily::Ui,
                false,
                align,
                Some(card.tuple()),
            );
            return;
        }
        let line1 = fmt_arg(msg.shell_not_installed, name);
        self.text_aligned(
            Rect::new(content_x, card.y + 58.0 * s, content_w, 20.0 * s),
            &line1,
            12.5 * s,
            col(c.fg, 0.95),
            FontFamily::Ui,
            false,
            align,
            Some(card.tuple()),
        );
        let line2 = self.elide(
            msg.shell_install_question,
            FontFamily::Ui,
            11.5 * s,
            content_w,
        );
        self.text_aligned(
            Rect::new(content_x, card.y + 84.0 * s, content_w, 18.0 * s),
            &line2,
            11.5 * s,
            self.colors.muted,
            FontFamily::Ui,
            false,
            align,
            Some(card.tuple()),
        );
        let btn_h = 34.0 * s;
        let btn_w = (116.0 * s).min((content_w - 10.0 * s) * 0.5).max(60.0 * s);
        let by = card.bottom() - pad - btn_h;
        let (install_x, cancel_x) = if rtl {
            (content_x, content_x + btn_w + 10.0 * s)
        } else {
            (
                content_x + content_w - btn_w,
                content_x + content_w - 2.0 * btn_w - 10.0 * s,
            )
        };
        let install_rect = Rect::new(install_x, by, btn_w, btn_h);
        let install_hover = self.hovered(&install_rect);
        self.rounded(
            install_rect.x,
            install_rect.y,
            install_rect.w,
            install_rect.h,
            9.0 * s,
            col(c.accent, if install_hover { 1.0 } else { 0.88 }),
        );
        self.text_aligned(
            install_rect,
            msg.shell_install,
            11.5 * s,
            accent_fg,
            FontFamily::Ui,
            true,
            Align::Center,
            None,
        );
        self.register(install_rect, HitAction::ShellInstallConfirm, None);
        let cancel_rect = Rect::new(cancel_x, by, btn_w, btn_h);
        let cancel_hover = self.hovered(&cancel_rect);
        self.bordered(
            cancel_rect.x,
            cancel_rect.y,
            cancel_rect.w,
            cancel_rect.h,
            9.0 * s,
            if cancel_hover {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            },
            1.0 * s,
            self.colors.control_border,
        );
        self.text_aligned(
            cancel_rect,
            msg.shell_cancel,
            11.5 * s,
            col(c.fg, 0.95),
            FontFamily::Ui,
            false,
            Align::Center,
            None,
        );
        self.register(cancel_rect, HitAction::ShellInstallCancel, None);
    }

    fn section_divider(&mut self, y: f32, gap: f32, x: f32, w: f32, s: f32) -> f32 {
        let top = y + gap * 0.5;
        self.quad(x, top, w, 1.0 * s, self.colors.control_border);
        top + gap
    }

    #[allow(clippy::too_many_arguments)]
    fn section_heading(
        &mut self,
        y: f32,
        label_x: f32,
        _inner_w: f32,
        rtl: bool,
        text: &str,
        size: f32,
        clip: Rect,
    ) {
        let w = self.measure_w(text, FontFamily::Ui, size);
        let x = if rtl { label_x - w } else { label_x };
        self.text(
            x,
            y,
            size,
            self.colors.muted,
            FontFamily::Ui,
            text,
            true,
            Some(clip.tuple()),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_look_card(
        &mut self,
        rect: Rect,
        id: &str,
        look: &darky_render::theme::LookDef,
        clip: Rect,
        _inner_x: f32,
        _inner_w: f32,
        lang: Lang,
        msg: &crate::i18n::Msg,
    ) {
        let s = self.s();
        let active = self.config.preset == id;
        let hovered = self.hovered(&rect);
        let bg = if active {
            self.colors.accent_bg
        } else if hovered {
            self.colors.control_bg_hover
        } else {
            self.colors.control_bg
        };
        let border = if active {
            col(self.colors.accent, 0.72)
        } else {
            self.colors.control_border
        };
        self.bordered(rect.x, rect.y, rect.w, rect.h, 9.0 * s, bg, 1.0 * s, border);
        if let Some(text_clip) = rect.intersect(&clip) {
            let label = look_label(lang, id, msg);
            let label_rect = Rect::new(
                rect.x + 4.0 * s,
                rect.y + 7.0 * s,
                rect.w - 8.0 * s,
                14.0 * s,
            );
            self.text_aligned(
                label_rect,
                &label,
                10.5 * s,
                col(self.colors.fg, 1.0),
                FontFamily::Ui,
                active,
                Align::Center,
                Some(text_clip.tuple()),
            );
            let pct_rect = Rect::new(
                rect.x + 4.0 * s,
                rect.y + 22.0 * s,
                rect.w - 8.0 * s,
                12.0 * s,
            );
            self.text_aligned(
                pct_rect,
                &fmt_percent(lang, look.opacity),
                9.0 * s,
                self.colors.muted,
                FontFamily::Ui,
                false,
                Align::Center,
                Some(text_clip.tuple()),
            );
        }
        self.register(rect, HitAction::Look(id.to_string()), Some(clip));
    }

    #[allow(clippy::too_many_arguments)]
    fn row_label(
        &mut self,
        y: f32,
        label_x: f32,
        rtl: bool,
        text: &str,
        size: f32,
        color: [f32; 4],
        _small: f32,
        clip: Rect,
        row_h: f32,
    ) {
        let w = self.measure_w(text, FontFamily::Ui, size);
        let x = if rtl { label_x - w } else { label_x };
        let ty = y + (row_h - size * 1.35) * 0.5;
        self.text(
            x,
            ty,
            size,
            color,
            FontFamily::Ui,
            text,
            false,
            Some(clip.tuple()),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn slider(
        &mut self,
        y: &mut f32,
        inner_x: f32,
        inner_w: f32,
        label_x: f32,
        rtl: bool,
        label: &str,
        value_text: &str,
        kind: SliderKind,
        value: f32,
        clip: Rect,
        _panel: Rect,
    ) {
        let s = self.s();
        let disabled = matches!(kind, SliderKind::Opacity) && !self.ui.transparent;
        let label_color = if disabled {
            col(self.colors.fg, 0.42)
        } else {
            col(self.colors.fg, 0.92)
        };
        let size = 11.5 * s;
        let label_w = self.measure_w(label, FontFamily::Ui, size);
        let val_w = self.measure_w(value_text, FontFamily::Ui, size);
        let ly = *y + 1.0 * s;
        if rtl {
            self.text(
                label_x - label_w,
                ly,
                size,
                label_color,
                FontFamily::Ui,
                label,
                false,
                Some(clip.tuple()),
            );
            self.text(
                inner_x,
                ly,
                size,
                self.colors.muted,
                FontFamily::Ui,
                value_text,
                false,
                Some(clip.tuple()),
            );
        } else {
            self.text(
                label_x,
                ly,
                size,
                label_color,
                FontFamily::Ui,
                label,
                false,
                Some(clip.tuple()),
            );
            self.text(
                inner_x + inner_w - val_w,
                ly,
                size,
                self.colors.muted,
                FontFamily::Ui,
                value_text,
                false,
                Some(clip.tuple()),
            );
        }
        let track_y = *y + 24.0 * s;
        let track_h = 4.0 * s;
        let track = Rect::new(inner_x, track_y, inner_w, track_h);
        let (min, max) = kind.range();
        let t = ((value - min) / (max - min)).clamp(0.0, 1.0);
        let full_track = Rect::new(inner_x, track_y - 8.0 * s, inner_w, 20.0 * s);
        self.rounded(
            track.x,
            track.y,
            track.w,
            track.h,
            2.0 * s,
            self.colors.track,
        );
        let fill_w = (track.w * t).max(track.h);
        self.rounded(
            track.x,
            track.y,
            fill_w.min(track.w),
            track.h,
            2.0 * s,
            if disabled {
                col(self.colors.accent, 0.3)
            } else {
                col(self.colors.accent, 0.95)
            },
        );
        let knob_size = 12.0 * s;
        let knob_x = (track.x + track.w * t - knob_size * 0.5).clamp(
            track.x - knob_size * 0.5 + 2.0 * s,
            track.right() - knob_size * 0.5 - 2.0 * s,
        );
        let knob_y = track.center_y() - knob_size * 0.5;
        self.rounded(
            knob_x,
            knob_y,
            knob_size,
            knob_size,
            knob_size * 0.5,
            if disabled {
                col(self.colors.fg, 0.4)
            } else {
                col(self.colors.fg, 1.0)
            },
        );
        if !disabled {
            self.register(full_track, HitAction::Slider(kind), Some(clip));
        }
        *y += 42.0 * s;
    }
}

fn block_cursor_cell(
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

#[cfg(test)]
mod tests {
    use super::*;

    fn cell_line(text: &str, cols: usize) -> Vec<Option<char>> {
        text.chars()
            .map(Some)
            .chain(std::iter::repeat_n(Some(' '), cols.saturating_sub(text.chars().count())))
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

}
