use super::*;

type PlaceholderGroups = HashMap<(u32, u32), Vec<(u64, usize, PlaceholderInfo)>>;
type PlaceholderOrigins = HashMap<(u32, u32), (u64, usize)>;

#[allow(unused_imports)]
pub use geometry::{TITLEBAR_BASE_H, TOOLBAR_BASE_H, KEYBAR_BASE_H, DOCK_BASE_H, keybar_rows_height, topbar_heights, compute_layout, mix_rgb};
#[allow(unused_imports)]
pub(crate) use geometry::{resolve_placement_origin, collect_placeholders, MAX_MEASURE_CACHE, titlebar_logo_rect, panel_and_term_rects_rows, snapped_layout_metrics, snapped_cell_width, rgb_f32, col, selection_colors, DROPDOWN_ITEM_HEIGHT, DROPDOWN_MENU_PAD, dropdown_menu_rect, dropdown_visible_items};

#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use geometry::panel_and_term_rects;

mod geometry;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RdpCredentialField {
    Username,
    Domain,
    Password,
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
    AltTab,
    CtrlAltDel,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockDestination {
    Terminal,
    Display,
    Hosts,
    Settings,
}

#[derive(Clone, Debug)]
pub enum HitAction {
    NewTab,
    Dock(DockDestination),
    CloseTab(usize),
    SelectTab(usize),
    SettingsToggle,
    SettingsClose,
    SettingsTab(SettingsTab),
    SettingsSectionToggle(SettingsSection),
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
    RdpTofuAccept,
    RdpTofuReject,
    RdpCredentialField(RdpCredentialField),
    RdpCredentialConnect,
    RdpCredentialCancel,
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
    RdpClipboardToggle,
    Osc52ReadPolicyToggle,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidGuide,
    AndroidGuideClose,
    AndroidOpenAppSettings,
    AndroidOpenDeveloperSettings,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidGrantStorage,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidStorageGrant,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidStorageContinue,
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
    ScrollToBottom,
    BroadcastToggle,
    ZoomToggle,
    FlowResume(usize),
    HintPick(usize),
    HintOpen(usize),
    HintCopy(usize),
    HintPaste(usize),
    HintClose,
    OverlayItem(usize),
    OverlayClose,
    PaletteClose,
    HostsClose,
    HostsTab(HostsTab),
    HostsSearchFocus,
    HostsSearchClear,
    HostsAdd,
    HostsConnect(usize),
    HostsEdit(usize),
    HostsDelete(usize),
    HostsEditorField(HostFormField),
    HostsEditorToggle(HostFormField),
    HostsEditorSave,
    HostsEditorCancel,
    HostsEditorDelete,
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
    DisplayBarCollapse,
    DisplayModeToggle,
    DisplayKeyboardToggle,
    DisplayKeybarToggle,
    DisplayRightClick,
    DisplayZoomReset,
    DisplayClose,
    LocalDisplayAutoStartToggle,
    LocalDisplayStartStop,
    RdpPaneReconnect,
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
pub enum HostsTab {
    #[default]
    Ssh,
    Rdp,
}

impl HostsTab {
    pub fn other(self) -> Self {
        match self {
            Self::Ssh => Self::Rdp,
            Self::Rdp => Self::Ssh,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HostFormField {
    #[default]
    Name,
    Hostname,
    User,
    Port,
    Identity,
    RemoteCommand,
    Domain,
    Width,
    Height,
    SshHost,
    SshLocalPort,
    SshRemoteHost,
    Sftp,
    Mosh,
    Clipboard,
    DynamicResize,
}

impl HostFormField {
    pub fn is_toggle(self) -> bool {
        matches!(
            self,
            Self::Sftp | Self::Mosh | Self::Clipboard | Self::DynamicResize
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Appearance,
    Terminal,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    Typography,
    TerminalBehavior,
    LocalDisplay,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidStorage,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidMaintenance,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    AndroidRemoteControl,
}

impl SettingsSection {
    pub const COUNT: usize = 6;
    /// Typography and Local display stay visible by default; the denser
    /// sections start collapsed so the Terminal tab opens uncluttered.
    pub const DEFAULT_OPEN: [bool; Self::COUNT] = [true, false, true, false, false, false];

    pub fn index(self) -> usize {
        match self {
            Self::Typography => 0,
            Self::TerminalBehavior => 1,
            Self::LocalDisplay => 2,
            Self::AndroidStorage => 3,
            Self::AndroidMaintenance => 4,
            Self::AndroidRemoteControl => 5,
        }
    }
}

#[derive(Default)]
pub struct UiState {
    pub settings_open: bool,
    pub hosts_open: bool,
    pub hosts_tab: HostsTab,
    pub hosts_scroll: f32,
    pub max_hosts_scroll: f32,
    pub hosts_search_focus: bool,
    pub hosts_visible_rows: usize,
    pub hosts_delete_confirm: Option<usize>,
    pub hosts_notice: Option<(String, bool)>,
    pub hosts_panel_rect: Option<Rect>,
    pub hosts_editor_reveal: bool,
    pub hosts_editor_last_body: f32,
    pub settings_tab: SettingsTab,
    pub settings_scroll: f32,
    pub max_settings_scroll: f32,
    /// Expanded state for collapsible Terminal settings sections.
    pub settings_sections_open: [bool; SettingsSection::COUNT],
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
    /// Startup prompt asking for shared-storage access on Android 11+.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_storage_prompt: bool,
    /// Shared storage is unavailable; the guest runs in limited mode (`/root`).
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_storage_limited: bool,
    /// Whether the initial storage-access check has run this launch.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub android_storage_checked: bool,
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
    /// Persistent per-row BiDi layout cache keyed by line generation + cols.
    pub bidi_cache: RowLayoutCache,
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
    /// Hide the Android shortcut keybar (toggled from the display bar).
    pub keybar_hidden: bool,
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

#[cfg(any(target_os = "android", test))]
impl UiState {
    /// Status text shown in Android settings when shared storage is in
    /// limited mode. Kept platform-independent so host tests can assert it.
    pub(crate) fn android_storage_status(
        &self,
        msg: &crate::i18n::Msg,
    ) -> Option<&'static str> {
        if self.android_storage_limited {
            Some(msg.android_storage_limited_status)
        } else {
            None
        }
    }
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
    /// Rect of the Android bottom dock (empty on desktop).
    pub dock: Rect,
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
