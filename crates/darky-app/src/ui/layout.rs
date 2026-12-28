use super::*;

/// Resolve a placement's absolute grid origin (row, column) in cells.
/// Relative placements (`P`/`Q` + `H`/`V`) are chained back to their root;
/// virtual placeholder parents use the top-left placeholder cell.
pub(crate) fn resolve_placement_origin(
    placement: &Placement,
    placements: &[&Placement],
    placeholder_origins: &PlaceholderOrigins,
    depth: usize,
) -> Option<(i64, i64)> {
    if placement.parent_image_id == 0 && placement.parent_placement_id == 0 {
        return Some((placement.abs_row as i64, placement.cell_x as i64));
    }
    if depth >= 64 {
        return None;
    }
    let parent = placements.iter().rev().find(|p| {
        p.image_id == placement.parent_image_id && p.placement_id == placement.parent_placement_id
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

type PlaceholderGroups = HashMap<(u32, u32), Vec<(u64, usize, PlaceholderInfo)>>;
type PlaceholderOrigins = HashMap<(u32, u32), (u64, usize)>;

/// Decode `U+10EEEE` placeholder cells on the visible screen and group them
/// by `(image_id, placement_id)`. Also returns the top-left placeholder cell
/// of each virtual placement for relative-child resolution.
pub(crate) fn collect_placeholders(
    term: &Terminal,
    top_abs: i64,
    rows: usize,
    scroll: usize,
) -> (PlaceholderGroups, PlaceholderOrigins) {
    let mut groups: PlaceholderGroups = HashMap::new();
    let mut origins: PlaceholderOrigins = HashMap::new();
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

pub(crate) const MAX_MEASURE_CACHE: usize = 4096;

pub const TITLEBAR_BASE_H: f32 = 34.0;

pub const TOOLBAR_BASE_H: f32 = 40.0;

pub const KEYBAR_BASE_H: f32 = 44.0;

/// Height of the Android keybar for `rows` visual rows. One row keeps the
/// historical 44dp height; extra rows add 37dp each so a two-row Termux-style
/// bar does not squeeze terminal content.
pub fn keybar_rows_height(rows: usize, scale: f32) -> f32 {
    let rows = rows.max(1) as f32;
    (KEYBAR_BASE_H * scale) + (rows - 1.0) * 37.0 * scale
}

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

pub(crate) fn titlebar_logo_rect(
    content_x: f32,
    content_w: f32,
    top: f32,
    title_h: f32,
    margin: f32,
    scale: f32,
    rtl: bool,
) -> Rect {
    let min_logo = (22.0 * scale).max(0.0);
    let max_logo = (30.0 * scale).max(min_logo);
    let logo_sz = (title_h - 6.0 * scale).clamp(min_logo, max_logo);
    let x = content_x
        + if rtl {
            content_w - margin - logo_sz
        } else {
            margin
        };
    let y = top + (title_h - logo_sz) * 0.5;
    Rect::new(x, y, logo_sz, logo_sz)
}

#[cfg(test)]
pub(crate) fn panel_and_term_rects(
    width: f32,
    height: f32,
    scale: f32,
    settings_open: bool,
    rtl: bool,
    insets: Insets,
) -> (bool, Option<Rect>, Rect) {
    panel_and_term_rects_rows(width, height, scale, settings_open, rtl, insets, 1)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn panel_and_term_rects_rows(
    width: f32,
    height: f32,
    scale: f32,
    settings_open: bool,
    rtl: bool,
    insets: Insets,
    keybar_rows: usize,
) -> (bool, Option<Rect>, Rect) {
    let (title_h, tool_h) = topbar_heights(scale);
    let topbar_h = title_h + tool_h;
    // The shortcut keybar is hidden while settings are open so the panel
    // owns the full body height and is never cut off by the bar.
    let keybar_h = if cfg!(target_os = "android") && !settings_open {
        keybar_rows_height(keybar_rows, scale)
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
pub(crate) fn snapped_layout_metrics(font_size: f32, scale: f32, line_height: f32) -> (f32, f32) {
    let font_px = (font_size * scale).round().max(6.0);
    let cell_h = (font_px * line_height).round().max(font_px);
    (font_px, cell_h)
}

/// Snap the measured monospace advance to the same integer pixel advance
/// that hinted shaping uses. `ceil()` would leave a one pixel gap per glyph
/// whenever the fractional advance is below .5 (for example 14px -> 8.4),
/// making ASCII runs drift out of their cells.
pub(crate) fn snapped_cell_width(probe: f32, font_px: f32) -> f32 {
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
    keybar_rows: usize,
) -> Layout {
    let (titlebar_h, toolbar_h) = topbar_heights(scale);
    let topbar_h = titlebar_h + toolbar_h;
    let (font_px, cell_h) = snapped_layout_metrics(config.font_size, scale, config.line_height);
    let probe = renderer.measure_text("M", FontFamily::Mono, font_px);
    let cell_w = snapped_cell_width(probe, font_px);
    let pad = config.padding * scale;
    let (settings_overlay, panel, term) = panel_and_term_rects_rows(
        width,
        height,
        scale,
        settings_open,
        rtl,
        insets,
        keybar_rows,
    );
    let mobile = cfg!(target_os = "android");
    let keybar_h = if mobile && !settings_open {
        keybar_rows_height(keybar_rows, scale)
    } else {
        0.0
    };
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

pub(crate) fn rgb_f32(rgb: [u8; 3]) -> [f32; 3] {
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

pub(crate) fn col(rgb: [u8; 3], alpha: f32) -> [f32; 4] {
    let c = rgb_f32(rgb);
    [c[0], c[1], c[2], alpha]
}

pub(crate) fn selection_colors(theme: &ThemeDef) -> ([u8; 3], [u8; 3]) {
    (
        hex_to_rgb(&theme.selection_background),
        hex_to_rgb(&theme.selection_foreground),
    )
}

/// Logical height of one dropdown menu row before DPI scaling.
pub(crate) const DROPDOWN_ITEM_HEIGHT: f32 = 30.0;
/// Logical inner padding of a dropdown menu before DPI scaling.
pub(crate) const DROPDOWN_MENU_PAD: f32 = 4.0;

/// Place a dropdown menu below its button, flipping above when the body is
/// too short, and clamp its height to the scrollable body rect so long menus
/// scroll instead of clipping unreachable rows.
pub(crate) fn dropdown_menu_rect(button: Rect, item_count: usize, body: Rect, s: f32) -> Rect {
    let pad = DROPDOWN_MENU_PAD * s;
    let item_h = DROPDOWN_ITEM_HEIGHT * s;
    let full_h = item_count as f32 * item_h + pad * 2.0;
    let gap = 4.0 * s;
    let bounds = body.inset(0.0, 4.0 * s);
    let menu_h = full_h.min(bounds.h.max(0.0));
    let below = button.bottom() + gap;
    let above = button.y - gap - full_h;
    let top = if below + full_h <= bounds.bottom() {
        below
    } else if above >= bounds.y {
        above
    } else {
        (bounds.bottom() - full_h).max(bounds.y)
    };
    Rect::new(button.x, top, button.w, menu_h)
}

/// Number of dropdown rows that fit inside `menu` at scale `s`.
pub(crate) fn dropdown_visible_items(menu: Rect, item_count: usize, s: f32) -> usize {
    if item_count == 0 {
        return 0;
    }
    let pad = DROPDOWN_MENU_PAD * s;
    let item_h = DROPDOWN_ITEM_HEIGHT * s;
    if item_h <= 0.0 {
        return item_count;
    }
    let content_h = (menu.h - pad * 2.0).max(0.0);
    ((content_h / item_h).floor() as usize)
        .max(1)
        .min(item_count)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderKind {
    FontSize,
    LineHeight,
    Padding,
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
    Backslash,
    BraceOpen,
    BraceClose,
    Colon,
    Char(char),
    More,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Shift,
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
    SettingsTab(SettingsTab),
    RestoreSessionToggle,
    WinMin,
    WinMax,
    WinClose,
    Theme(String),
    ThemeMenuToggle,
    Mode(String),
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    ShellPick(String),
    StarshipPick(String),
    StarshipMenuToggle,
    Slider(SliderKind),
    Noop,
    Reset,
    PaletteItem(usize),
    PasteConfirm,
    PasteCancel,
    ClipboardReadConfirm,
    ClipboardReadCancel,
    ZmodemConfirm,
    ZmodemCancel,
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
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidGrantStorage,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidResetRootfs,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidRootfsUsage,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidBackupRootfs,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidRestoreRootfs,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidBootToggle,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidDiagnostics,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidIgnoreBattery,
    AndroidAllowNotifications,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidRcEnable,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidRcCopy,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidRcRegenerate,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidRcDisable,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    GuestSetupRetry,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    GuestSetupCancelRestore,
    CopySelection,
    PasteClipboard,
    SelectAll,
    SearchToggle,
    PaletteToggle,
    SelectionHandle(SelectionHandle),
    SelectionBlockToggle,
    MobileKey(MobileKey),
    BroadcastToggle,
    ZoomToggle,
    FlowResume(usize),
    #[allow(dead_code)]
    PaletteCommand(String),
    HintPick(usize),
    HintOpen(usize),
    HintCopy(usize),
    HintPaste(usize),
    HintClose,
    OverlayItem(usize),
    OverlayClose,
    PaletteClose,
    TabListToggle,
    TabListSelect(usize),
    TabListCloseTab(usize),
    TabListDismiss,
    TabListScrollUp,
    TabListScrollDown,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Appearance,
    Terminal,
}

#[derive(Default)]
pub struct UiState {
    pub settings_open: bool,
    pub settings_tab: SettingsTab,
    pub settings_scroll: f32,
    pub max_settings_scroll: f32,
    pub theme_menu_open: bool,
    pub starship_menu_open: bool,
    /// First visible row and viewport size of the open dropdown menu.
    pub dropdown_scroll: usize,
    pub dropdown_visible: usize,
    pub dropdown_total: usize,
    /// Screen rect of the currently painted dropdown menu, for touch/wheel
    /// scrolling. Cleared when the settings panel is not drawn.
    pub dropdown_menu_rect: Option<Rect>,
    /// Small status line at the bottom of the settings body: (text, is_error).
    pub settings_notice: Option<(String, bool)>,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub shell_notice: Option<(String, bool)>,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub shell_installing: bool,
    pub android_help: bool,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_reset_confirm: bool,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_restore_confirm: bool,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rootfs_usage: Option<u64>,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_backup_running: bool,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_boot_enabled: bool,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rc_enabled: bool,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_rc_token: String,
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
    /// Per-viewport-row logical/visual BiDi maps from the last focused draw.
    pub row_maps: Vec<RowMap>,
    /// Short-lived provisional overlay for committed IME text while waiting
    /// for the PTY echo, so commit does not flash an empty line.
    pub pending_commit: Option<PendingCommit>,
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
    pub mobile_shift: bool,
    pub mobile_shift_sticky: bool,
    /// Current page (0..pages-1) of the Android key bar.
    pub mobile_keybar_page: u8,
    /// Horizontal scroll offset (physical pixels) for wide keybar rows.
    pub keybar_scroll: f32,
    /// Maximum horizontal scroll computed by the last keybar draw.
    pub keybar_max_scroll: f32,
    /// Whether the tab strip is in its overflow list mode.
    pub tab_list_open: bool,
    /// First tab index shown in the overflow tab list.
    pub tab_list_scroll: usize,
    /// Number of rows that fit in the overflow tab list (set while drawing).
    pub tab_list_visible: usize,
    /// First visible row in the command palette.
    pub palette_scroll: usize,
    /// Number of palette rows that fit (set while drawing).
    pub palette_visible: usize,
    /// First visible row in the snippets / SSH / Unicode list overlay.
    pub list_scroll: usize,
    /// Number of list-overlay rows that fit (set while drawing).
    pub list_visible: usize,
    /// Last-drawn key bar rect (used for swipe gestures).
    pub keybar_rect: Option<Rect>,
    /// Whether the Android soft keyboard is currently requested.
    pub mobile_keyboard: bool,
    /// Short grace window after an explicit keyboard request, so asynchronous
    /// IME state reports do not immediately flip `mobile_keyboard` back.
    pub ime_request_grace_until: Option<std::time::Instant>,
    /// Whether the current surface actually supports transparency.
    pub transparent: bool,
    /// Short-lived status message: `(text, is_error)`.
    pub toast: Option<(String, bool)>,
}

pub(crate) const PENDING_COMMIT_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(300);

#[derive(Clone, Debug)]
pub struct PendingCommit {
    pub text: String,
    pub row: usize,
    pub col: usize,
    pub line_generation: u64,
    pub expires: std::time::Instant,
}

#[derive(Default)]
pub struct MeasureCache {
    pub(crate) widths: HashMap<(String, u8, String, i32), f32>,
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Clone, Copy)]
pub(crate) struct Colors {
    pub(crate) bg: [u8; 3],
    pub(crate) fg: [u8; 3],
    pub(crate) accent: [u8; 3],
    pub(crate) light: bool,
    pub(crate) panel_bg: [u8; 3],
    pub(crate) border: [f32; 4],
    pub(crate) control_bg: [f32; 4],
    pub(crate) control_bg_hover: [f32; 4],
    pub(crate) control_border: [f32; 4],
    pub(crate) track: [f32; 4],
    pub(crate) muted: [f32; 4],
    pub(crate) accent_bg: [f32; 4],
}

#[derive(Clone, Debug)]
pub(crate) struct DropdownItem {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) sub: String,
    pub(crate) swatches: [String; 4],
}

#[derive(Default)]
pub(crate) struct SettingsAnchors {
    pub(crate) theme: Option<Rect>,
    pub(crate) starship: Option<Rect>,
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

impl SliderKind {
    pub fn range(self) -> (f32, f32) {
        match self {
            SliderKind::FontSize => (10.0, 22.0),
            SliderKind::LineHeight => (1.0, 1.6),
            SliderKind::Padding => (0.0, 28.0),
        }
    }
}

impl UiState {
    pub fn hit_at(&self, x: f32, y: f32) -> Option<&HitBox> {
        self.hits
            .iter()
            .rev()
            .find(|hit| hit.rect.contains(x, y) && hit.clip.is_none_or(|clip| clip.contains(x, y)))
    }
}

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

impl Layout {
    pub fn content_x(&self) -> f32 {
        self.insets.left
    }

    pub fn content_w(&self) -> f32 {
        (self.width - self.insets.left - self.insets.right).max(1.0)
    }
}

impl Colors {
    pub(crate) fn new(theme: &ThemeDef) -> Self {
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
        }
    }
}
