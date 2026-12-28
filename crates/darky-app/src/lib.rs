//! Darky — native GPU terminal app (winit + wgpu + darky-term).

// The desktop/host build has no unsafe blocks. Android-only JNI/libc glue is
// audited separately in docs/security/unsafe-audit.md.
#![cfg_attr(not(target_os = "android"), forbid(unsafe_code))]

#[cfg(target_os = "android")]
mod android;
mod appearance;
mod cli;
mod helper_proto;
#[cfg(feature = "fuzzing")]
pub mod fuzz_api;
mod hints;
mod i18n;
mod icons;
mod integrations;
mod rc;
mod rootfs_util;
mod ui;
mod unicode_picker;
mod zmodem;
mod app {
    mod actions;
    mod config;
    mod drop;
    mod event_loop;
    pub(crate) mod export;
    pub(crate) mod helpers;
    mod input;
    pub(crate) mod input_mapping;
    pub(crate) mod keybar;
    pub(crate) mod layout;
    mod overlays;
    mod pty;
    mod rc;
    mod render;
    pub(crate) mod search;
    pub(crate) mod selection;
    mod session;
    mod settings;
    pub(crate) mod split;
    mod tabs;
    pub(crate) mod text;
}

pub(crate) use app::export::*;
pub(crate) use app::helpers::*;
pub(crate) use app::input_mapping::*;
pub(crate) use app::keybar::*;
pub(crate) use app::layout::*;
pub(crate) use app::search::*;
pub(crate) use app::selection::*;
pub(crate) use app::split::*;
pub(crate) use app::text::*;

#[cfg(not(target_os = "android"))]
use arboard::Clipboard;

#[cfg(target_os = "android")]
struct Clipboard;

#[cfg(target_os = "android")]
impl Clipboard {
    fn new() -> Result<Self, String> {
        Ok(Self)
    }
    fn set_text(&mut self, text: String) -> Result<(), String> {
        if android::clipboard_store(&text) {
            Ok(())
        } else {
            Err("Android clipboard unavailable".to_string())
        }
    }
    fn get_text(&mut self) -> Result<String, String> {
        android::clipboard_load().ok_or_else(|| "clipboard unavailable".to_string())
    }
}
use darky_core::config as app_config;
use darky_core::profiles::{load_profiles, BellMode, Profile};
use darky_core::pty::{PtyEvent, PtyManager};
use darky_core::snippets;
use darky_render::theme::{is_valid_mode, next_osc52_read_policy, resolve_theme, COLOR_THEMES};
use darky_render::{configure_surface, hex_to_rgb, presets, Config, PresetFile, Renderer, Scene};
use darky_term::terminal::{
    KITTY_KB_ALL_KEYS, KITTY_KB_REPORT_EVENTS, KITTY_KEY_BACKSPACE, KITTY_KEY_CAPS_LOCK,
    KITTY_KEY_DELETE, KITTY_KEY_DOWN, KITTY_KEY_END, KITTY_KEY_ENTER, KITTY_KEY_ESCAPE,
    KITTY_KEY_F1, KITTY_KEY_HOME, KITTY_KEY_INSERT, KITTY_KEY_ISO_LEVEL5_SHIFT, KITTY_KEY_LEFT,
    KITTY_KEY_LEFT_ALT, KITTY_KEY_LEFT_CONTROL, KITTY_KEY_LEFT_HYPER, KITTY_KEY_LEFT_META,
    KITTY_KEY_LEFT_SHIFT, KITTY_KEY_LEFT_SUPER, KITTY_KEY_MEDIA_FAST_FORWARD,
    KITTY_KEY_MEDIA_PAUSE, KITTY_KEY_MEDIA_PLAY, KITTY_KEY_MEDIA_PLAY_PAUSE,
    KITTY_KEY_MEDIA_RECORD, KITTY_KEY_MEDIA_REWIND, KITTY_KEY_MEDIA_STOP,
    KITTY_KEY_MEDIA_TRACK_NEXT, KITTY_KEY_MEDIA_TRACK_PREVIOUS, KITTY_KEY_MENU, KITTY_KEY_NUM_LOCK,
    KITTY_KEY_PAGE_DOWN, KITTY_KEY_PAGE_UP, KITTY_KEY_PAUSE, KITTY_KEY_PRINT_SCREEN,
    KITTY_KEY_RIGHT, KITTY_KEY_RIGHT_ALT, KITTY_KEY_RIGHT_CONTROL, KITTY_KEY_RIGHT_HYPER,
    KITTY_KEY_RIGHT_META, KITTY_KEY_RIGHT_SHIFT, KITTY_KEY_RIGHT_SUPER, KITTY_KEY_SCROLL_LOCK,
    KITTY_KEY_TAB, KITTY_KEY_UP, KITTY_MOD_ALT, KITTY_MOD_CTRL, KITTY_MOD_SHIFT, KITTY_MOD_SUPER,
};
use darky_term::{
    ClipboardRequest, CursorShape, Image, KeyEventType, KeyInput, Line, MimeClipboardRequest,
    MouseEncoding, MouseMode, NotificationAction, NotificationEvent, NotificationOccasion,
    PointerShape, Rgb, ShellMark, Terminal, WindowOp,
};
use i18n::{detect_lang, fmt_arg, fmt_args, fmt_num, messages, Lang};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::Cursor;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use ui::{
    compute_layout, FrameBuilder, FrameOverlays, GridGeom, HintBadge, HintsOverlay, HitAction,
    HitBox, Insets, Layout, ListOverlay, ListOverlayItem, MeasureCache, MobileKey, PaletteOverlay,
    PaneView, Rect, SearchMatch, SearchOverlay, SelectionHandle, SelectionOverlay, SliderKind,
    SplitHandleUi, UiState, ZmodemConfirmOverlay,
};
use winit::application::ApplicationHandler;
#[cfg(not(target_os = "android"))]
use winit::cursor::Cursor as WindowCursor;
use winit::cursor::CursorIcon;
use winit::data_transfer::TypeHint;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize, Position, Size};
use winit::event::{
    ButtonSource, ElementState, FingerId, Ime, KeyEvent, MouseButton, MouseScrollDelta,
    PointerSource, WindowEvent,
};
use winit::event_loop::{
    ActiveEventLoop, AsyncRequestSerial, ControlFlow, DndAction, EventLoop, EventLoopProxy,
};
use winit::icon::{Icon, RgbaIcon};
use winit::keyboard::{Key, KeyCode, KeyLocation, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{ResizeDirection, Window, WindowAttributes, WindowId};

#[cfg_attr(not(test), allow(dead_code))]
/// How input typed into the active pane is fanned out to other panes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BroadcastMode {
    Off,
    CurrentGroupPanes,
    AllTabs,
    Custom(HashSet<usize>),
}

/// Linear text selection or a rectangular block (column) selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionMode {
    Linear,
    Block,
}

/// Text selection. `anchor`/`head` are `(row, col)` with rows in absolute
/// `Terminal::scrolled_lines` coordinates, so they survive scrolling and
/// scrollback trimming.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: (usize, usize),
    pub head: (usize, usize),
    pub mode: SelectionMode,
}

impl Selection {
    pub fn normalized(self) -> ((usize, usize), (usize, usize)) {
        match self.mode {
            SelectionMode::Block => {
                let r0 = self.anchor.0.min(self.head.0);
                let r1 = self.anchor.0.max(self.head.0);
                let c0 = self.anchor.1.min(self.head.1);
                let c1 = self.anchor.1.max(self.head.1);
                ((r0, c0), (r1, c1))
            }
            SelectionMode::Linear => {
                if self.anchor <= self.head {
                    (self.anchor, self.head)
                } else {
                    (self.head, self.anchor)
                }
            }
        }
    }
}

/// Whether a viewport cell falls inside a selection, honoring block mode.
pub fn cell_in_selection(selection: Selection, row: usize, col: usize) -> bool {
    let ((r0, c0), (r1, c1)) = selection.normalized();
    match selection.mode {
        SelectionMode::Linear => (row, col) >= (r0, c0) && (row, col) <= (r1, c1),
        SelectionMode::Block => {
            let c_lo = c0.min(c1);
            let c_hi = c0.max(c1);
            row >= r0 && row <= r1 && col >= c_lo && col <= c_hi
        }
    }
}

struct PendingClipboardRead {
    tab_id: usize,
    kind: ClipboardReadKind,
}

enum ClipboardReadKind {
    Osc52 { targets: String },
    Mime { mime: String, id: Option<String> },
}

#[derive(Clone, Debug)]
pub struct TabInfo<'a> {
    pub title: &'a str,
    pub cwd: &'a str,
    pub tab_color: Option<Rgb>,
    pub read_only: bool,
    pub has_bell_badge: bool,
    pub has_unread_activity: bool,
    pub silence_alert: bool,
}

struct PtyQueue {
    events: Mutex<VecDeque<PtyEvent>>,
    closed: AtomicBool,
}

type PtyQueueRef = Arc<PtyQueue>;
type StarshipInstallSlot = Arc<Mutex<Option<Result<std::path::PathBuf, String>>>>;
type ShellInstallSlot = Arc<Mutex<Option<(String, Result<(), String>)>>>;

/// Hold duration before a stationary finger turns into text selection.
const TOUCH_LONG_PRESS: Duration = Duration::from_millis(450);
/// How long copy/paste status feedback stays on screen.
const TOAST_DURATION: Duration = Duration::from_millis(1800);
/// Maximum time synchronized output can defer presentation before the UI
/// forces a frame anyway.
const SYNC_OUTPUT_TIMEOUT: Duration = Duration::from_millis(150);
/// Minimum quiet period before resizing the PTY while the keyboard animates.
#[cfg(target_os = "android")]
const RESIZE_DEBOUNCE: Duration = Duration::from_millis(80);

struct Tab {
    id: usize,
    /// Tab strip group this pane belongs to (split panes share a group).
    group: usize,
    terminal: Terminal,
    pty: Option<u32>,
    exited: bool,
    title: String,
    cwd: String,
    selection: Option<Selection>,
    /// Last PTY size sent to the kernel (cols, rows, width px, height px).
    pty_size: (u16, u16, u16, u16),
    /// Deferred PTY resize waiting for the viewport to settle.
    pending_resize: Option<(Instant, u16, u16, u16, u16)>,
    /// Profile that spawned this pane (empty for the default config).
    profile_name: String,
    bell_mode: BellMode,
    monitor_activity: bool,
    monitor_silence_secs: Option<u64>,
    monitor_finish: bool,
    last_output_at: Instant,
    silence_notified: bool,
    has_unread_activity: bool,
    has_bell_badge: bool,
    read_only: bool,
    custom_title: Option<String>,
    tab_color: Option<Rgb>,
    flow_paused: bool,
    /// Number of OSC 133 marks already inspected for finish monitors.
    seen_shell_marks: usize,
    /// Held-back PTY tail that may begin a split ZModem marker.
    zmodem_tail: Vec<u8>,
    /// Ignore late ZModem initiation headers until this instant after a
    /// cancelled or failed transfer so a stale remote side cannot re-prompt.
    zmodem_suppress_until: Option<Instant>,
}

#[cfg(test)]
#[derive(Debug)]
struct NoopEventLoopProxy;

#[cfg(test)]
impl winit::event_loop::EventLoopProxyProvider for NoopEventLoopProxy {
    fn wake_up(&self) {}
}

#[cfg(test)]
fn test_event_proxy() -> EventLoopProxy {
    EventLoopProxy::new(Arc::new(NoopEventLoopProxy))
}

#[cfg(test)]
pub(crate) fn test_tab(id: usize, group: usize) -> Tab {
    Tab {
        id,
        group,
        terminal: Terminal::new(40, 10, 100),
        pty: None,
        exited: false,
        title: format!("tab-{id}"),
        cwd: "/tmp".to_string(),
        selection: None,
        pty_size: (40, 10, 0, 0),
        pending_resize: None,
        profile_name: String::new(),
        bell_mode: BellMode::default(),
        monitor_activity: false,
        monitor_silence_secs: None,
        monitor_finish: false,
        last_output_at: Instant::now(),
        silence_notified: false,
        has_unread_activity: false,
        has_bell_badge: false,
        read_only: false,
        custom_title: None,
        tab_color: None,
        flow_paused: false,
        seen_shell_marks: 0,
        zmodem_tail: Vec::new(),
        zmodem_suppress_until: None,
    }
}

#[derive(Clone, Copy)]
struct PaletteCmd {
    id: &'static str,
    label: &'static str,
}

struct Gpu {
    _instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    transparent: bool,
}

/// Decoded background PNG waiting for its first GPU upload. `pixels` is
/// dropped after upload so the texture does not stay duplicated in RAM.
struct BackgroundImage {
    generation: u64,
    width: u32,
    height: u32,
    pixels: Option<Vec<u8>>,
}

struct App {
    proxy: EventLoopProxy,
    presets: PresetFile,
    config: Config,
    /// Latest desktop colour-scheme preference; `None` means unknown (dark).
    system_light: Option<bool>,
    appearance: appearance::SystemAppearance,
    lang: Lang,
    ui: UiState,
    measure: MeasureCache,
    scene: Scene,
    pty: Arc<PtyManager>,
    pty_queues: BTreeMap<usize, PtyQueueRef>,
    starship_install_slot: StarshipInstallSlot,
    starship_installing: bool,
    shell_install_slot: ShellInstallSlot,
    tabs: Vec<Tab>,
    active: usize,
    next_tab_id: usize,
    window: Option<Arc<dyn Window>>,
    window_id: Option<WindowId>,
    gpu: Option<Gpu>,
    renderer: Option<Renderer>,
    logos: Vec<Image>,
    window_icon_sources: icons::WindowIconSources,
    window_icon_palette: Option<([u8; 3], [u8; 3])>,
    window_icon_generation: u64,
    clipboard: Option<Clipboard>,
    /// XTerm PRIMARY selection kept in-process for OSC 52 `p`/`s` targets.
    virtual_primary: String,
    /// XTerm cut buffers 0..7 for OSC 52 numeric targets.
    cut_buffers: [String; 8],
    /// Latest MIME clipboard payloads written via Kitty OSC 5522.
    mime_clipboard: BTreeMap<String, Vec<u8>>,
    pending_clipboard_read: Option<PendingClipboardRead>,
    /// Kitty OSC 99 notification id -> (originating tab id, report click via OSC 99).
    notification_tabs: BTreeMap<String, (usize, bool)>,
    /// Whether the app window currently has focus (used for OSC 99 occasion).
    focused: bool,
    modifiers: ModifiersState,
    save_deadline: Option<Instant>,
    save_dirty: bool,
    session_save_deadline: Option<Instant>,
    session_dirty: bool,
    sync_started: Option<Instant>,
    #[cfg(not(target_os = "android"))]
    next_cwd_poll: Instant,
    last_input: Instant,
    last_drawn_blink_phase: bool,
    toast_until: Option<Instant>,
    selection_drag: bool,
    /// Last `(tab_id, selection, lang)` used to compute the cached selection
    /// metadata actions shown in the mobile selection toolbar.
    selection_extras_key: Option<(usize, Selection, Lang)>,
    /// Cached selection metadata actions (Open URL, Select Output, Share).
    selection_extras: Vec<(String, HitAction)>,
    /// Becomes true once a drag has actually made a range or a double/triple
    /// click selected a word/line, so a single click does not become selection.
    selection_drag_keep: bool,
    selection_handle_drag: Option<SelectionHandle>,
    mouse_button_down: Option<u8>,
    last_mouse_cell: Option<(usize, usize)>,
    last_click: Option<(Instant, (usize, usize), u8)>,
    last_topbar_click: Option<Instant>,
    last_cols: usize,
    last_rows: usize,
    last_cell_px: (u32, u32),
    last_cell_w: f32,
    last_cell_h: f32,
    /// System-bar bottom inset observed while the IME was hidden (Android).
    #[cfg(target_os = "android")]
    ime_base_bottom: Option<f32>,
    /// Current immersive (fullscreen) state on Android.
    #[cfg(target_os = "android")]
    immersive: bool,
    /// Whether the Android Activity is stopped in the background.
    #[cfg(target_os = "android")]
    suspended_background: bool,
    /// Fractional rows left over from touchpad / smooth wheel scrolling.
    scroll_remainder: f32,
    config_stamp: Option<(SystemTime, u64)>,
    #[cfg(not(target_os = "android"))]
    next_config_poll: Instant,
    // Stage 3 state: panes, search, palette, paste guard.
    split_trees: BTreeMap<usize, SplitNode>,
    next_group_id: usize,
    group_focus: BTreeMap<usize, usize>,
    split_drag: Option<SplitDrag>,
    last_panes: Vec<(usize, Rect)>,
    last_handles: Vec<SplitHandleUi>,
    last_term_area: Rect,
    last_pad: f32,
    search_open: bool,
    search_query: String,
    search_case: bool,
    search_regex: bool,
    search_matches: Vec<SearchMatch>,
    search_current: usize,
    palette_open: bool,
    palette_query: String,
    palette_selected: usize,
    palette_filtered: Vec<PaletteCmd>,
    pending_paste: Option<String>,
    dnd_fetch: Option<AsyncRequestSerial>,
    drop_state: DropState,
    /// Active single-finger touch gesture (Android).
    touch: Option<TouchGesture>,
    /// All currently pressed fingers, tracked for pinch zoom and simultaneous
    /// multi-touch gestures even while the primary gesture is active.
    touches: Vec<TouchContact>,
    /// Active two-finger pinch-to-zoom state.
    pinch: Option<PinchState>,
    /// Editable mobile keybar layout loaded from keybar.properties.
    keybar: KeybarLayout,
    /// Hold-to-repeat key and the instant its next repeat fires.
    keybar_repeat: Option<(MobileKey, Instant)>,
    background: Option<BackgroundImage>,
    /// Last `backgroundImage` path we attempted to load (empty means none),
    /// so `apply_config` does not re-read the PNG on every slider tick.
    background_path: String,
    background_generation: u64,
    profiles: Vec<Profile>,
    broadcast: BroadcastMode,
    zoomed_groups: HashSet<usize>,
    selection_block: bool,
    search_whole_word: bool,
    /// True while the palette overlay is collecting a tab rename.
    palette_rename: bool,
    hints_open: bool,
    hint_matches: Vec<hints::HintMatch>,
    hint_filter: String,
    hint_picked: Option<usize>,
    list_mode: Option<ListMode>,
    list_query: String,
    list_selected: usize,
    list_entries: Vec<ListEntry>,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    last_ctrl_tap: Option<Instant>,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    last_alt_tap: Option<Instant>,
    last_shift_tap: Option<Instant>,
    /// Active ZModem relay, if any.
    zmodem: Option<zmodem::ZmodemBridge>,
    /// A ZModem transfer waiting for explicit user confirmation.
    pending_zmodem: Option<PendingZmodem>,
    /// Pending Android file-picker result for a ZModem upload.
    zmodem_pick: Option<ZmodemPick>,
    /// Last pointer icon id sent to Android (avoids repeated JNI calls).
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    last_pointer_icon: Option<i32>,
}

/// A detected ZModem transfer that must be confirmed by the user before any
/// tool is spawned or file picker opened.
struct PendingZmodem {
    tab_id: usize,
    pty_id: u32,
    kind: zmodem::ZmodemKind,
    protocol: Vec<u8>,
    destination: String,
    host_dir: Option<std::path::PathBuf>,
    guest_cwd: Option<String>,
}

/// Pending file-picker callback for a guest-initiated ZModem upload.
struct ZmodemPick {
    tab_id: usize,
    pty_id: u32,
    protocol: Vec<u8>,
    rx: std::sync::mpsc::Receiver<Option<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TouchMode {
    Tap,
    Scroll,
    Select,
    Mouse,
}

#[derive(Clone, Debug)]
struct TouchGesture {
    finger: FingerId,
    start: (f32, f32),
    last: (f32, f32),
    started: Instant,
    moved: bool,
    long_press: bool,
    mode: TouchMode,
    cell: Option<(usize, usize)>,
    anchor: Option<(usize, usize)>,
    /// Word selected by a long press; dragging extends from this whole range.
    initial_selection: Option<Selection>,
    /// The terminal requested mouse reporting when the finger went down.
    mouse_passthrough: bool,
    /// Mouse press has been sent for this gesture.
    mouse_sent: bool,
    /// Drag started on a scrollable settings/panel surface rather than the terminal.
    panel: bool,
    /// Drag started inside an open dropdown menu, so it scrolls the menu rows.
    dropdown: bool,
    /// Touch started inside the mobile keybar.
    keybar: bool,
    /// A horizontal keybar swipe already changed the page.
    keybar_swiped: bool,
    /// Fractional pixels accumulated while drag-scrolling an overlay.
    scroll_accum: f32,
}

/// A finger currently on the surface. Kept separately from `TouchGesture` so
/// a second finger can arrive mid-drag for pinch zoom or parallel taps.
#[derive(Clone, Copy, Debug)]
struct TouchContact {
    finger: FingerId,
    pos: (f32, f32),
    start: (f32, f32),
}

/// Two-finger pinch state: baseline distance and the font size when it began.
#[derive(Clone, Copy, Debug)]
struct PinchState {
    start_distance: f32,
    start_font: f32,
    /** Font size last applied, so zoom steps only on meaningful changes. */
    applied_font: f32,
}

/// Pending drag-and-drop payload. Data prefetched on `DragEntered` stays
/// pending until `DragDropped`; a data transfer that arrives after the drop
/// is delivered immediately.
#[derive(Default)]
struct DropState {
    pending: Option<Vec<String>>,
    dropped: bool,
}

impl DropState {
    fn enter(&mut self) {
        self.pending = None;
        self.dropped = false;
    }

    fn drop_pending(&mut self) -> Option<Vec<String>> {
        self.dropped = true;
        self.pending.take()
    }

    fn leave(&mut self) {
        self.pending = None;
        self.dropped = false;
    }

    fn data(&mut self, paths: Vec<String>) -> Option<Vec<String>> {
        if self.dropped {
            Some(paths)
        } else {
            self.pending = Some(paths);
            None
        }
    }
}

pub(crate) fn decode_background_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let (width, height, pixels) = decode_png_rgba(bytes)?;
    if width == 0
        || height == 0
        || width > MAX_BACKGROUND_DIM
        || height > MAX_BACKGROUND_DIM
        || pixels.len() > MAX_BACKGROUND_PIXELS
    {
        return None;
    }
    Some((width, height, pixels))
}

pub(crate) fn decode_png_rgba(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let data = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[1], px[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => data
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[0], px[0], px[1]])
            .collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some((info.width, info.height, rgba))
}

impl App {
    fn new(proxy: EventLoopProxy) -> Self {
        let presets = presets();
        let raw = app_config::load_config();
        let config = raw
            .as_deref()
            .map(|raw| Config::from_json(raw, &presets))
            .unwrap_or_else(|| Config::defaults(&presets));
        let system_light = appearance::detect_system_light();
        let appearance = appearance::SystemAppearance::start(Duration::from_millis(1500));
        let lang = detect_lang();
        let keybar = load_keybar_layout();
        let window_icon_sources = icons::WindowIconSources::load();
        let mut logos = Vec::new();
        if let Some(img) = logo_image(
            icons::LOGO_SMALL_ID,
            include_bytes!("../../../assets/icons/48x48.png"),
        ) {
            logos.push(img);
        }
        let window_icon_palette =
            resolve_theme(&presets, &config.theme, &config.mode, system_light)
                .map(|theme| (theme_rgb(&theme.foreground), theme_rgb(&theme.background)));
        let (icon_fg, icon_bg) = window_icon_palette.unwrap_or(([230, 230, 230], [13, 14, 18]));
        logos.extend(window_icon_sources.images(icon_fg, icon_bg, 1));
        let profiles = load_profiles();
        #[cfg(target_os = "android")]
        crate::android::set_event_proxy(proxy.clone());
        Self::assemble(
            proxy,
            presets,
            config,
            system_light,
            appearance,
            lang,
            keybar,
            window_icon_sources,
            window_icon_palette,
            logos,
            profiles,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        proxy: EventLoopProxy,
        presets: PresetFile,
        config: Config,
        system_light: Option<bool>,
        appearance: appearance::SystemAppearance,
        lang: Lang,
        keybar: KeybarLayout,
        window_icon_sources: icons::WindowIconSources,
        window_icon_palette: Option<([u8; 3], [u8; 3])>,
        logos: Vec<Image>,
        profiles: Vec<Profile>,
    ) -> Self {
        let now = Instant::now();
        let config_stamp = config_stamp();
        let save_dirty = false;
        let ui = UiState {
            window_icons: window_icon_sources.availability(),
            ..Default::default()
        };
        #[cfg(not(test))]
        let clipboard = Clipboard::new().ok();
        #[cfg(test)]
        let clipboard = None;
        Self {
            proxy,
            presets,
            config,
            system_light,
            appearance,
            lang,
            ui,
            measure: MeasureCache::default(),
            scene: Scene::new(),
            pty: Arc::new(PtyManager::new()),
            pty_queues: BTreeMap::new(),
            starship_install_slot: Arc::new(Mutex::new(None)),
            starship_installing: false,
            shell_install_slot: Arc::new(Mutex::new(None)),
            tabs: Vec::new(),
            active: 0,
            next_tab_id: 0,
            window: None,
            window_id: None,
            gpu: None,
            renderer: None,
            logos,
            window_icon_sources,
            window_icon_palette,
            window_icon_generation: 1,
            clipboard,
            virtual_primary: String::new(),
            cut_buffers: std::array::from_fn(|_| String::new()),
            mime_clipboard: BTreeMap::new(),
            pending_clipboard_read: None,
            notification_tabs: BTreeMap::new(),
            focused: true,
            modifiers: ModifiersState::empty(),
            save_deadline: if save_dirty {
                Some(now + Duration::from_millis(150))
            } else {
                None
            },
            save_dirty,
            session_save_deadline: None,
            session_dirty: false,
            sync_started: None,
            #[cfg(not(target_os = "android"))]
            next_cwd_poll: now + Duration::from_millis(450),
            last_input: now,
            last_drawn_blink_phase: true,
            toast_until: None,
            selection_drag: false,
            selection_extras_key: None,
            selection_extras: Vec::new(),
            selection_drag_keep: false,
            selection_handle_drag: None,
            mouse_button_down: None,
            last_mouse_cell: None,
            last_click: None,
            last_topbar_click: None,
            last_cols: 80,
            last_rows: 24,
            last_cell_px: (8, 16),
            last_cell_w: 8.0,
            last_cell_h: 16.0,
            #[cfg(target_os = "android")]
            ime_base_bottom: None,
            #[cfg(target_os = "android")]
            immersive: false,
            #[cfg(target_os = "android")]
            suspended_background: false,
            scroll_remainder: 0.0,
            config_stamp,
            #[cfg(not(target_os = "android"))]
            next_config_poll: now + Duration::from_millis(500),
            split_trees: BTreeMap::new(),
            next_group_id: 1,
            group_focus: BTreeMap::new(),
            split_drag: None,
            last_panes: Vec::new(),
            last_handles: Vec::new(),
            last_term_area: Rect::new(0.0, 0.0, 1.0, 1.0),
            last_pad: 0.0,
            search_open: false,
            search_query: String::new(),
            search_case: false,
            search_regex: false,
            search_matches: Vec::new(),
            search_current: 0,
            palette_open: false,
            palette_query: String::new(),
            palette_selected: 0,
            palette_filtered: Vec::new(),
            pending_paste: None,
            dnd_fetch: None,
            drop_state: DropState::default(),
            touch: None,
            touches: Vec::new(),
            pinch: None,
            keybar,
            keybar_repeat: None,
            background: None,
            background_path: String::new(),
            background_generation: 0,
            profiles,
            broadcast: BroadcastMode::Off,
            zoomed_groups: HashSet::new(),
            selection_block: false,
            search_whole_word: false,
            palette_rename: false,
            hints_open: false,
            hint_matches: Vec::new(),
            hint_filter: String::new(),
            hint_picked: None,
            list_mode: None,
            list_query: String::new(),
            list_selected: 0,
            list_entries: Vec::new(),
            last_ctrl_tap: None,
            last_alt_tap: None,
            last_shift_tap: None,
            zmodem: None,
            pending_zmodem: None,
            zmodem_pick: None,
            last_pointer_icon: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn new_for_test() -> Self {
        let presets = presets();
        let config = Config::defaults(&presets);
        let window_icon_palette = resolve_theme(&presets, &config.theme, &config.mode, Some(false))
            .map(|theme| (theme_rgb(&theme.foreground), theme_rgb(&theme.background)));
        Self::assemble(
            test_event_proxy(),
            presets,
            config,
            Some(false),
            appearance::SystemAppearance::inert(),
            Lang::En,
            KeybarLayout::default_layout(),
            icons::WindowIconSources::default(),
            window_icon_palette,
            Vec::new(),
            Vec::new(),
        )
    }

    const PALETTE_COMMANDS: [PaletteCmd; 49] = [
        PaletteCmd {
            id: "new_tab",
            label: "New tab",
        },
        PaletteCmd {
            id: "close_pane",
            label: "Close tab or pane",
        },
        PaletteCmd {
            id: "split_right",
            label: "Split pane right",
        },
        PaletteCmd {
            id: "split_down",
            label: "Split pane down",
        },
        PaletteCmd {
            id: "search",
            label: "Search scrollback",
        },
        PaletteCmd {
            id: "palette",
            label: "Open command palette",
        },
        PaletteCmd {
            id: "settings",
            label: "Open settings",
        },
        PaletteCmd {
            id: "clear",
            label: "Clear scrollback",
        },
        PaletteCmd {
            id: "theme_next",
            label: "Next theme",
        },
        PaletteCmd {
            id: "theme_prev",
            label: "Previous theme",
        },
        PaletteCmd {
            id: "zoom_in",
            label: "Increase font size",
        },
        PaletteCmd {
            id: "zoom_out",
            label: "Decrease font size",
        },
        PaletteCmd {
            id: "zoom_reset",
            label: "Reset font size",
        },
        PaletteCmd {
            id: "font_next",
            label: "Next font family",
        },
        PaletteCmd {
            id: "paste",
            label: "Paste clipboard",
        },
        PaletteCmd {
            id: "copy",
            label: "Copy selection",
        },
        PaletteCmd {
            id: "select_all",
            label: "Select all",
        },
        PaletteCmd {
            id: "focus_left",
            label: "Focus pane left",
        },
        PaletteCmd {
            id: "focus_right",
            label: "Focus pane right",
        },
        PaletteCmd {
            id: "focus_up",
            label: "Focus pane up",
        },
        PaletteCmd {
            id: "focus_down",
            label: "Focus pane down",
        },
        PaletteCmd {
            id: "prompt_prev",
            label: "Jump to previous prompt",
        },
        PaletteCmd {
            id: "prompt_next",
            label: "Jump to next prompt",
        },
        PaletteCmd {
            id: "copy_last_output",
            label: "Copy last command output",
        },
        PaletteCmd {
            id: "jump_prev_error",
            label: "Jump to previous error",
        },
        PaletteCmd {
            id: "jump_next_error",
            label: "Jump to next error",
        },
        PaletteCmd {
            id: "open_last_output_pager",
            label: "Open last output in pager",
        },
        PaletteCmd {
            id: "new_tab_profile",
            label: "New tab with profile...",
        },
        PaletteCmd {
            id: "switch_profile",
            label: "Switch profile...",
        },
        PaletteCmd {
            id: "toggle_read_only",
            label: "Toggle read-only mode",
        },
        PaletteCmd {
            id: "rename_tab",
            label: "Rename tab...",
        },
        PaletteCmd {
            id: "set_tab_color",
            label: "Cycle tab color",
        },
        PaletteCmd {
            id: "close_other_tabs",
            label: "Close other tabs",
        },
        PaletteCmd {
            id: "detach_pane_to_tab",
            label: "Detach pane to new tab",
        },
        PaletteCmd {
            id: "monitor_activity",
            label: "Toggle activity monitor",
        },
        PaletteCmd {
            id: "monitor_finish",
            label: "Toggle command-finish monitor",
        },
        PaletteCmd {
            id: "monitor_silence",
            label: "Cycle silence monitor (10/30/60s)",
        },
        PaletteCmd {
            id: "toggle_broadcast",
            label: "Toggle broadcast input",
        },
        PaletteCmd {
            id: "toggle_pane_zoom",
            label: "Zoom pane",
        },
        PaletteCmd {
            id: "equalize_splits",
            label: "Equalize splits",
        },
        PaletteCmd {
            id: "rotate_split",
            label: "Rotate split axis",
        },
        PaletteCmd {
            id: "swap_pane_next",
            label: "Swap pane with next",
        },
        PaletteCmd {
            id: "toggle_block_selection",
            label: "Block (rectangular) selection",
        },
        PaletteCmd {
            id: "hints",
            label: "Show hints overlay",
        },
        PaletteCmd {
            id: "export_txt",
            label: "Export scrollback as TXT",
        },
        PaletteCmd {
            id: "export_html",
            label: "Export scrollback as HTML",
        },
        PaletteCmd {
            id: "snippets",
            label: "Snippets (quick commands)",
        },
        PaletteCmd {
            id: "ssh_manager",
            label: "SSH manager",
        },
        PaletteCmd {
            id: "unicode_picker",
            label: "Unicode / emoji picker",
        },
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClipboardReadSource {
    System,
    Primary,
    Cut(usize),
}

impl ExportStyle {
    fn for_cell(term: &Terminal, cell: &darky_term::Cell) -> Self {
        let attrs = cell.attrs;
        Self {
            fg: (cell.fg != darky_term::Color::Default).then(|| term.rgb_for(cell.fg)),
            bg: (cell.bg != darky_term::Color::Default).then(|| term.bg_rgb_for(cell.bg)),
            bold: attrs.bold,
            dim: attrs.dim,
            italic: attrs.italic,
            underline: attrs.underline != darky_term::UnderlineStyle::None,
            blink: attrs.blink,
            reverse: attrs.reverse,
            hidden: attrs.hidden,
            strike: attrs.strike,
            overline: attrs.overline,
        }
    }

    fn sgr(self) -> String {
        let mut out = String::from("\x1b[0");
        if self.bold {
            out.push_str(";1");
        }
        if self.dim {
            out.push_str(";2");
        }
        if self.italic {
            out.push_str(";3");
        }
        if self.underline {
            out.push_str(";4");
        }
        if self.blink {
            out.push_str(";5");
        }
        if self.reverse {
            out.push_str(";7");
        }
        if self.hidden {
            out.push_str(";8");
        }
        if self.strike {
            out.push_str(";9");
        }
        if self.overline {
            out.push_str(";53");
        }
        if let Some([r, g, b]) = self.fg {
            out.push_str(&format!(";38;2;{r};{g};{b}"));
        }
        if let Some([r, g, b]) = self.bg {
            out.push_str(&format!(";48;2;{r};{g};{b}"));
        }
        out.push('m');
        out
    }

    fn css(self, default_fg: [u8; 3], default_bg: [u8; 3]) -> String {
        // Reverse video swaps the effective foreground and background. Resolve
        // both (falling back to the terminal theme defaults) instead of using
        // `filter:invert(100%)`, which has no background to invert on a bare
        // span and leaves the text unreadable.
        let (fg, bg) = if self.reverse {
            (
                Some(self.bg.unwrap_or(default_bg)),
                Some(self.fg.unwrap_or(default_fg)),
            )
        } else {
            (self.fg, self.bg)
        };
        let mut css = String::new();
        if let Some([r, g, b]) = fg {
            css.push_str(&format!("color:#{r:02x}{g:02x}{b:02x};"));
        }
        if let Some([r, g, b]) = bg {
            css.push_str(&format!("background-color:#{r:02x}{g:02x}{b:02x};"));
        }
        if self.bold {
            css.push_str("font-weight:bold;");
        }
        if self.italic {
            css.push_str("font-style:italic;");
        }
        let mut decorations: Vec<&str> = Vec::new();
        if self.underline {
            decorations.push("underline");
        }
        if self.strike {
            decorations.push("line-through");
        }
        if self.overline {
            decorations.push("overline");
        }
        if !decorations.is_empty() {
            css.push_str("text-decoration:");
            css.push_str(&decorations.join(" "));
            css.push(';');
        }
        if self.dim {
            css.push_str("opacity:0.65;");
        }
        if self.hidden {
            css.push_str("visibility:hidden;");
        }
        css
    }

    fn is_default(self) -> bool {
        self == Self::default()
    }
}

#[cfg(not(target_os = "android"))]
pub(crate) fn wake_event_loop() {}

#[cfg(target_os = "android")]
pub(crate) fn wake_event_loop() {
    crate::android::wake_event_loop();
}

/// URL schemes allowed for helper/Android `ACTION_VIEW` intents. Content
/// URIs are never opened here: they can grant external apps access to private
/// providers such as `dev.darky.darky.documents`.
#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
pub(crate) fn url_allowed(url: &str) -> bool {
    if url.is_empty() || url.chars().any(|c| c.is_control()) {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
}

/// Stricter allowlist for links originating from terminal output (OSC 8,
/// Ctrl+Click, hints, and selection actions).
pub(crate) fn terminal_url_allowed(url: &str) -> bool {
    if url.is_empty() || url.chars().any(|c| c.is_control()) {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
}

fn open_terminal_url(url: &str) {
    if !terminal_url_allowed(url) {
        eprintln!("darky: refusing unsupported terminal URL: {url}");
        return;
    }
    open_url(url);
}

fn open_url(url: &str) {
    #[cfg(target_os = "android")]
    {
        if !crate::android::url_allowed(url) {
            eprintln!("darky: unsupported URL scheme: {url}");
            return;
        }
        crate::android::open_url(url);
    }
    #[cfg(not(target_os = "android"))]
    {
        let allowed = ["http://", "https://", "mailto:", "file://"];
        if !allowed.iter().any(|scheme| url.starts_with(scheme)) {
            return;
        }
        let url = url.to_string();
        let _ = std::thread::Builder::new()
            .name("darky-open-url".into())
            .spawn(move || {
                let _ = std::process::Command::new("xdg-open")
                    .arg(&url)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            });
    }
}

pub use cli::run_cli;

pub fn run_desktop() {
    if let Err(err) = integrations::ensure_fastfetch_config() {
        eprintln!("darky: could not configure fastfetch: {err}");
    }
    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(err) => {
            eprintln!("darky: could not start event loop: {err}");
            std::process::exit(1);
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    let app = App::new(proxy);
    if let Err(err) = event_loop.run_app(Box::new(app)) {
        eprintln!("darky: event loop error: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod fuzz_tests;

#[cfg(test)]
mod security_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn test_marks(items: &[(char, u64)]) -> Vec<ShellMark> {
        items
            .iter()
            .map(|&(kind, abs_row)| ShellMark {
                kind,
                abs_row,
                exit_code: None,
            })
            .collect()
    }

    fn test_mark(kind: char, abs_row: u64, exit_code: Option<i32>) -> ShellMark {
        ShellMark {
            kind,
            abs_row,
            exit_code,
        }
    }

    #[test]
    fn url_allowlists_reject_content_and_non_terminal_schemes() {
        let documents = "content://dev.darky.darky.documents/document/root%2F.ssh%2Fid_ed25519";
        assert!(!url_allowed(documents));
        assert!(!terminal_url_allowed(documents));
        assert!(!url_allowed(
            "content://dev.darky.darky.fileprovider/shared/secret"
        ));
        assert!(url_allowed("https://example.com"));
        assert!(url_allowed("mailto:a@b.com"));
        assert!(!url_allowed("tel:12345"));
        assert!(!url_allowed("sms:12345"));
        assert!(!terminal_url_allowed("tel:12345"));
        assert!(!terminal_url_allowed("sms:12345"));
        assert!(!terminal_url_allowed("file:///etc/passwd"));
        assert!(!terminal_url_allowed("javascript:alert(1)"));
        assert!(terminal_url_allowed("http://example.com"));
        assert!(terminal_url_allowed("HTTPS://example.com"));
        assert!(terminal_url_allowed("mailto:a@b.com"));
        assert!(!terminal_url_allowed("https://example.com/\x1b]"));
    }

    #[test]
    fn android_packaging_hardening_invariants() {
        let manifest = include_str!("../../../packaging/android/AndroidManifest.xml");
        assert!(manifest.contains("android:usesCleartextTraffic=\"false\""));
        assert!(!manifest.contains("android:usesCleartextTraffic=\"true\""));

        let notifications =
            include_str!("../../../packaging/android/src/dev/darky/darky/DarkyNotifications.java");
        assert!(notifications.contains("SecureRandom"));
        assert!(notifications.contains("new byte[16]"));
        assert!(notifications.contains("EXTRA_INTERNAL_NONCE"));
        assert!(notifications.contains("ensureInternalNonce"));
        assert!(notifications.contains("cancelSession"));
        assert!(notifications.contains("ACTION_EXIT"));
        assert!(notifications.contains("ACTION_NOTIFICATION_CLICK"));

        let activity =
            include_str!("../../../packaging/android/src/dev/darky/darky/DarkyActivity.java");
        assert!(activity.contains("hasValidInternalNonce(intent)"));
        assert!(activity.matches("hasValidInternalNonce(intent)").count() >= 4);
        assert!(activity.contains("requestExitSession"));
        assert!(activity.contains("scheduleProcessKillAfterTeardown"));
        assert!(activity.contains("cleaned.startsWith(\".\") || cleaned.startsWith(\"-\")"));
    }

    #[test]
    fn drop_paths_wait_for_real_drop() {
        let mut state = DropState::default();
        state.enter();
        // Data arriving during hover is only prefetched, never sent.
        assert_eq!(state.data(vec!["/tmp/a".into()]), None);
        assert_eq!(state.drop_pending(), Some(vec!["/tmp/a".into()]));
        // Data that arrives late (after DragDropped) is delivered directly.
        assert_eq!(
            state.data(vec!["/tmp/b".into()]),
            Some(vec!["/tmp/b".into()])
        );
        // Leaving or re-entering discards stale pending data and drop state.
        state.enter();
        assert_eq!(state.data(vec!["/tmp/stale".into()]), None);
        state.leave();
        assert_eq!(state.data(vec!["/tmp/c".into()]), None);
        assert_eq!(state.drop_pending(), Some(vec!["/tmp/c".into()]));
        state.enter();
        // A fresh drag drops exactly once and never replays the payload.
        assert_eq!(state.data(vec!["/tmp/d".into()]), None);
        assert_eq!(state.drop_pending(), Some(vec!["/tmp/d".into()]));
        assert_eq!(state.drop_pending(), None);
    }

    #[test]
    fn paste_cannot_escape_bracketed_mode() {
        let hostile = "safe\x1b[201~\rrm -rf ~\x03\nnext\tline";
        let clean = normalize_paste(hostile);
        assert!(!clean.contains('\x1b'));
        assert!(!clean.contains('\x03'));
        assert!(clean.contains("safe[201~"));
        assert!(clean.contains('\r'));
        assert!(clean.contains('\t'));
    }

    #[test]
    fn modifier_keys_are_ignored_for_terminal_input() {
        for key in [
            NamedKey::Alt,
            NamedKey::AltGraph,
            NamedKey::Control,
            NamedKey::Meta,
            NamedKey::Shift,
        ] {
            assert!(is_modifier_key(&Key::Named(key)));
        }
        assert!(!is_modifier_key(&Key::Named(NamedKey::Enter)));
        assert!(!is_modifier_key(&Key::Character("c".into())));
    }

    #[test]
    fn shortcut_names_normalize_modifiers_and_aliases() {
        assert_eq!(normalize_shortcut("Ctrl+Shift+C"), "ctrl+shift+c");
        assert_eq!(normalize_shortcut("Shift+Ctrl+C"), "ctrl+shift+c");
        assert_eq!(normalize_shortcut("Ctrl++"), "ctrl+=");
        assert_eq!(normalize_shortcut("Ctrl+="), "ctrl+=");
        assert_eq!(normalize_shortcut("Ctrl+Plus"), "ctrl+=");
        assert_eq!(normalize_shortcut(" Option + Meta + X "), "alt+super+x");
        assert_eq!(normalize_shortcut("Ctrl+Escape"), "ctrl+escape");
        assert_eq!(normalize_shortcut("Ctrl+Esc"), "ctrl+escape");
        assert_eq!(normalize_shortcut(""), "");
    }

    #[test]
    fn shell_quote_handles_spaces_and_apostrophes() {
        assert_eq!(
            shell_quote_path(std::path::Path::new("/tmp/a b")),
            "'/tmp/a b'"
        );
        assert_eq!(
            shell_quote_path(std::path::Path::new("/tmp/a'b")),
            r"'/tmp/a'\''b'"
        );
    }

    #[test]
    fn unsafe_paste_guard_only_when_unbracketed() {
        assert!(!is_unsafe_paste("line one\nline two", true));
        assert!(is_unsafe_paste("line one\nline two", false));
        assert!(is_unsafe_paste("sudo rm -rf /", false));
        assert!(is_unsafe_paste("echo rm -rf /", false));
        assert!(is_unsafe_paste("sudo", false));
        assert!(is_unsafe_paste("echo ok\t&&\tsudo ls", false));
        assert!(is_unsafe_paste("mkfs.ext4 /dev/sda", false));
        assert!(!is_unsafe_paste("cargo test --workspace", false));
        assert!(!is_unsafe_paste("sudoers file", false));
        assert!(is_unsafe_paste(":(){ :|:& };:", false));
    }

    #[test]
    fn plaintext_drops_must_be_existing_paths() {
        assert!(looks_like_drop_path("/"));
        assert!(looks_like_drop_path("./Cargo.toml"));
        assert!(!looks_like_drop_path("/definitely/not/a/real/path"));
        assert!(!looks_like_drop_path("https://example.com/x"));
        assert!(!looks_like_drop_path("just some text"));
    }

    #[test]
    fn file_uris_decode_to_paths() {
        assert_eq!(
            file_uri_to_path("file:///tmp/a%20b.txt").as_deref(),
            Some("/tmp/a b.txt")
        );
        assert_eq!(
            file_uri_to_path("file://localhost/home/user/x").as_deref(),
            Some("/home/user/x")
        );
        assert_eq!(
            file_uri_to_path("/plain/path").as_deref(),
            Some("/plain/path")
        );
        assert_eq!(file_uri_to_path("https://example.com"), None);
        assert_eq!(file_uri_to_path("file://remote/path"), None);
    }

    #[test]
    fn plain_urls_scan_common_punctuation() {
        let found = find_urls("see (https://example.com/a). and www.test.org, ok");
        let urls: Vec<&str> = found.iter().map(|(_, _, url)| url.as_str()).collect();
        assert_eq!(urls, vec!["https://example.com/a", "https://www.test.org"]);
    }

    #[test]
    fn detects_wrapped_url_across_terminal_rows() {
        let mut term = Terminal::new(10, 4, 100);
        term.feed(b"go http://example.com");
        assert_eq!(
            url_at_view_cell(&term, 0, 3).as_deref(),
            Some("http://example.com")
        );
        assert_eq!(
            url_at_view_cell(&term, 2, 0).as_deref(),
            Some("http://example.com")
        );
        assert_eq!(url_at_view_cell(&term, 0, 0), None);
    }

    #[test]
    fn terminal_search_finds_plain_and_regex_matches() {
        let mut term = Terminal::new(20, 3, 100);
        term.feed(b"hello world\r\nfoo Hello bar");
        let insensitive = search_terminal(&term, "hello", false, false);
        assert_eq!(insensitive.len(), 2);
        assert_eq!((insensitive[0].abs_row, insensitive[0].start), (0, 0));
        assert_eq!((insensitive[1].abs_row, insensitive[1].start), (1, 4));
        let sensitive = search_terminal(&term, "hello", true, false);
        assert_eq!(sensitive.len(), 1);
        let regex = search_terminal(&term, "h[ae]llo", false, true);
        assert_eq!(regex.len(), 2);
        assert!(search_terminal(&term, "(", false, true).is_empty());
        assert!(search_terminal(&term, "", false, false).is_empty());
    }

    #[test]
    fn split_tree_roundtrips_through_json() {
        let node = SplitNode::Split {
            axis: SplitAxis::Rows,
            ratio: 0.35,
            first: Box::new(SplitNode::Leaf { tab: 7 }),
            second: Box::new(SplitNode::Split {
                axis: SplitAxis::Columns,
                ratio: 0.6,
                first: Box::new(SplitNode::Leaf { tab: 9 }),
                second: Box::new(SplitNode::Leaf { tab: 11 }),
            }),
        };
        let ids = [7usize, 9, 11];
        let json = node.to_json(&ids);
        let parsed = SplitNode::from_json(&json, &ids).unwrap();
        let mut leaves = Vec::new();
        parsed.leaf_tabs(&mut leaves);
        assert_eq!(leaves, ids);
        match parsed {
            SplitNode::Split { axis, ratio, .. } => {
                assert_eq!(axis, SplitAxis::Rows);
                assert!((ratio - 0.35).abs() < 1e-6);
            }
            _ => panic!("expected split"),
        }
        assert!(SplitNode::from_json(&json, &[7, 9]).is_none());
        assert!(SplitNode::from_json(&serde_json::json!({"axis":"diagonal"}), &ids).is_none());
    }

    #[test]
    fn command_output_range_tracks_latest_output_block() {
        let marks = test_marks(&[
            ('A', 2),
            ('B', 2),
            ('C', 3),
            ('D', 5),
            ('A', 6),
            ('B', 6),
            ('C', 7),
            ('D', 9),
        ]);
        assert_eq!(command_output_range(&marks, 3), Some((3, 5)));
        assert_eq!(command_output_range(&marks, 4), Some((3, 5)));
        assert_eq!(command_output_range(&marks, 8), Some((7, 9)));
        assert_eq!(command_output_range(&marks, 1), None);
        assert_eq!(command_output_range(&marks, 12), None);
    }

    #[test]
    fn split_tree_nested_edits_and_malformed_snapshots() {
        let ids = [1usize, 2, 3];
        let snapshot = serde_json::json!({
            "axis": "columns",
            "ratio": 4.0,
            "first": {"leaf": 0},
            "second": {
                "axis": "rows",
                "ratio": "not-a-number",
                "first": {"leaf": 1},
                "second": {"leaf": 2}
            }
        });
        let mut tree = SplitNode::from_json(&snapshot, &ids).expect("nested snapshot");
        // Out-of-range ratios are clamped when laying out panes.
        let mut rects = Vec::new();
        let mut handles = Vec::new();
        tree.collect(
            Rect::new(0.0, 0.0, 100.0, 50.0),
            2.0,
            &mut rects,
            &mut handles,
            Vec::new(),
        );
        assert_eq!(rects.len(), 3);
        assert_eq!(handles.len(), 2);
        assert!((rects[0].1.w - 88.2).abs() < 0.1, "{:?}", rects[0].1);

        // Replacing a nested leaf preserves the surrounding structure.
        assert!(tree.replace_leaf(
            2,
            SplitNode::Split {
                axis: SplitAxis::Rows,
                ratio: 0.5,
                first: Box::new(SplitNode::Leaf { tab: 2 }),
                second: Box::new(SplitNode::Leaf { tab: 4 }),
            }
        ));
        assert!(!tree.replace_leaf(99, SplitNode::Leaf { tab: 99 }));
        let mut leaves = Vec::new();
        tree.leaf_tabs(&mut leaves);
        assert_eq!(leaves, vec![1, 2, 4, 3]);
        // Removing an absent tab leaves the tree untouched; rotating an
        // absent tab must not flip any axis.
        let mut axes_before = Vec::new();
        fn collect_axes(node: &SplitNode, out: &mut Vec<SplitAxis>) {
            if let SplitNode::Split {
                axis,
                first,
                second,
                ..
            } = node
            {
                out.push(*axis);
                collect_axes(first, out);
                collect_axes(second, out);
            }
        }
        collect_axes(&tree, &mut axes_before);
        tree.rotate_axis(99);
        let mut axes_after = Vec::new();
        collect_axes(&tree, &mut axes_after);
        assert_eq!(axes_after, axes_before);
        tree.swap_tabs(98, 99);
        tree.set_ratio(&[], 99.0);
        match &tree {
            SplitNode::Split { ratio, .. } => assert!((ratio - 0.9).abs() < 1e-6),
            _ => panic!("expected split"),
        }
        let pruned = tree.remove_tab(99).expect("tree survives missing tab");
        assert!(
            pruned.contains(1) && pruned.contains(2) && pruned.contains(3) && pruned.contains(4)
        );

        // Malformed snapshots are rejected cleanly.
        for bad in [
            serde_json::json!(null),
            serde_json::json!([]),
            serde_json::json!({"leaf": 99}),
            serde_json::json!({"axis": "columns", "first": {"leaf": 0}}),
            serde_json::json!({"axis": "diagonal", "first": {"leaf": 0}, "second": {"leaf": 1}}),
            serde_json::json!({"axis": "rows", "first": {"leaf": 0}, "second": {"leaf": 99}}),
        ] {
            assert!(SplitNode::from_json(&bad, &ids).is_none(), "{bad}");
        }
    }

    #[test]
    fn split_tree_layout_focus_and_collapse() {
        let node = SplitNode::Split {
            axis: SplitAxis::Columns,
            ratio: 0.5,
            first: Box::new(SplitNode::Leaf { tab: 1 }),
            second: Box::new(SplitNode::Leaf { tab: 2 }),
        };
        let mut rects = Vec::new();
        let mut handles = Vec::new();
        node.collect(
            Rect::new(0.0, 0.0, 100.0, 50.0),
            2.0,
            &mut rects,
            &mut handles,
            Vec::new(),
        );
        assert_eq!(rects.len(), 2);
        assert_eq!(handles.len(), 1);
        assert!((rects[0].1.w - 49.0).abs() < 0.01);
        assert!((rects[1].1.x - 51.0).abs() < 0.01);
        assert!(node.contains(1) && node.contains(2));
        let remaining = node.remove_tab(2).unwrap();
        assert!(matches!(remaining, SplitNode::Leaf { tab: 1 }));
        assert!(remaining.remove_tab(1).is_none());
    }

    #[test]
    fn restore_scroll_handles_csi3j_and_new_output() {
        let mut term = Terminal::new(10, 3, 10);
        term.feed(b"a\r\nb\r\nc\r\nd\r\ne\r\nf");
        assert!(term.scrolled_lines > 0);
        let pushed_before = term.scrolled_lines;
        term.scroll_offset = 2;
        term.feed(b"\x1b[3J");
        // Scrollback is cleared and scrolled_lines resets; the old subtraction
        // `scrolled_lines - pushed_before` underflowed here.
        restore_scroll_after_feed(&mut term, 2, pushed_before);
        assert_eq!(term.scroll_offset, 0);

        let mut term = Terminal::new(10, 3, 10);
        term.feed(b"1\r\n2\r\n3\r\n4\r\n5\r\n6");
        let pushed_before = term.scrolled_lines;
        term.scroll_offset = 1;
        term.feed(b"\r\n7");
        assert_eq!(term.scrolled_lines, pushed_before + 1);
        restore_scroll_after_feed(&mut term, 1, pushed_before);
        assert_eq!(term.scroll_offset, 2);
    }

    #[test]
    fn ed3_rebases_or_clears_selection_rows() {
        let visible = Selection {
            anchor: (10, 1),
            head: (12, 4),
            mode: SelectionMode::Linear,
        };
        let rebased = rebase_selection_after_scrolled_reset(Some(visible), 10, 0)
            .expect("visible selection survives");
        assert_eq!(rebased.anchor, (0, 1));
        assert_eq!(rebased.head, (2, 4));
        assert_eq!(rebased.mode, SelectionMode::Linear);
        let erased_history = Selection {
            anchor: (9, 0),
            head: (11, 2),
            mode: SelectionMode::Linear,
        };
        assert!(rebase_selection_after_scrolled_reset(Some(erased_history), 10, 0).is_none());
        assert_eq!(
            rebase_selection_after_scrolled_reset(Some(visible), 10, 10),
            Some(visible)
        );
        assert!(rebase_selection_after_scrolled_reset(None, 10, 0).is_none());
    }

    #[test]
    fn selection_uses_absolute_rows_and_survives_scrolling() {
        let mut term = Terminal::new(10, 3, 100);
        term.feed(b"line0\r\nline1\r\nline2\r\nline3\r\nline4\r\nline5");
        assert_eq!(term.scrolled_lines, 3);
        let full = Some(Selection {
            anchor: (0, 0),
            head: (5, 9),
            mode: SelectionMode::Linear,
        });
        // Even scrolled away from the start, the full buffer text is copied.
        term.scroll_offset = 2;
        assert_eq!(
            selection_text_for(&term, full).as_deref(),
            Some("line0\nline1\nline2\nline3\nline4\nline5")
        );
        let view = view_selection(&term, full).expect("partially visible");
        assert_eq!(view.anchor, (0, 0));
        assert_eq!(view.head, (2, 9));

        // Entirely above or below the viewport: nothing is highlighted.
        assert_eq!(
            view_selection(
                &term,
                Some(Selection {
                    anchor: (0, 0),
                    head: (0, 4),
                    mode: SelectionMode::Linear,
                })
            ),
            None
        );
        assert_eq!(
            view_selection(
                &term,
                Some(Selection {
                    anchor: (5, 0),
                    head: (5, 4),
                    mode: SelectionMode::Linear,
                })
            ),
            None
        );

        // Selection starting above the viewport clamps to column 0 on row 0.
        term.scroll_offset = 0;
        let partial = view_selection(
            &term,
            Some(Selection {
                anchor: (1, 5),
                head: (4, 2),
                mode: SelectionMode::Linear,
            }),
        )
        .expect("partial");
        assert_eq!(partial.anchor, (0, 0));
        assert_eq!(partial.head, (1, 2));
        let text = selection_text_for(
            &term,
            Some(Selection {
                anchor: (1, 5),
                head: (4, 2),
                mode: SelectionMode::Linear,
            }),
        )
        .unwrap();
        assert_eq!(text, "\nline2\nline3\nlin");
    }

    #[test]
    fn word_line_and_select_all_helpers_cover_terminal_text() {
        let mut term = Terminal::new(24, 3, 100);
        term.feed(b"alpha_beta gamma!\r\nsecond line\r\nthird line");
        let word_chars = "_-./\\:@~";
        let word = word_selection_at_with(&term, 0, 8, word_chars).expect("word");
        assert_eq!(word.anchor, (0, 0));
        assert_eq!(word.head, (0, 9));
        assert_eq!(
            selection_text_for(&term, Some(word)).as_deref(),
            Some("alpha_beta")
        );

        let punct = word_selection_at_with(&term, 0, 16, word_chars).expect("punct");
        assert_eq!(punct.anchor, (0, 16));
        assert_eq!(punct.head, (0, 16));
        assert_eq!(selection_text_for(&term, Some(punct)).as_deref(), Some("!"));

        let line = line_selection_at(&term, 1).expect("line");
        assert_eq!(
            selection_text_for(&term, Some(line)).as_deref(),
            Some("second line")
        );

        let all = select_all_range(&term).expect("select all");
        assert_eq!(
            selection_text_for(&term, Some(all)).as_deref(),
            Some("alpha_beta gamma!\nsecond line\nthird line")
        );

        let mut scrolled = Terminal::new(10, 2, 100);
        scrolled.feed(b"one\r\ntwo\r\nthree\r\nfour");
        let all = select_all_range(&scrolled).expect("select all scrolled");
        assert_eq!(
            selection_text_for(&scrolled, Some(all)).as_deref(),
            Some("one\ntwo\nthree\nfour")
        );

        // Trailing blank rows on a mostly empty screen are not copied.
        let mut sparse = Terminal::new(20, 3, 100);
        sparse.feed(b"hi");
        let all = select_all_range(&sparse).expect("select all sparse");
        assert_eq!(
            selection_text_for(&sparse, Some(all)).as_deref(),
            Some("hi")
        );

        // Paths and URLs select as one word.
        let mut url_term = Terminal::new(40, 3, 100);
        url_term.feed(b"https://example.com/a_b");
        let url = word_selection_at_with(&url_term, 0, 12, word_chars).expect("url");
        assert_eq!(
            selection_text_for(&url_term, Some(url)).as_deref(),
            Some("https://example.com/a_b")
        );
    }

    #[test]
    fn wide_word_selection_covers_both_cells_of_cjk_characters() {
        let mut term = Terminal::new(20, 3, 100);
        term.feed("中文 test".as_bytes());
        for col in [0, 1, 2] {
            let word =
                word_selection_at_with(&term, 0, col, "").expect("word selection on wide text");
            assert_eq!(word.anchor, (0, 0));
            assert_eq!(word.head, (0, 3));
            assert_eq!(
                selection_text_for(&term, Some(word)).as_deref(),
                Some("中文")
            );
        }
    }

    #[test]
    fn long_press_drag_preserves_word_and_extends_both_directions() {
        let word = Selection {
            anchor: (5, 4),
            head: (5, 9),
            mode: SelectionMode::Linear,
        };
        // A small drag inside the word keeps the whole word selected.
        assert_eq!(
            touch_selection_update(Some(word), Some(word.anchor), (5, 7)),
            Some(word)
        );
        // Dragging past the end extends right from the word start.
        assert_eq!(
            touch_selection_update(Some(word), Some(word.anchor), (6, 2)),
            Some(Selection {
                anchor: (5, 4),
                head: (6, 2),
                mode: SelectionMode::Linear,
            })
        );
        // Dragging before the word keeps the word and extends left.
        assert_eq!(
            touch_selection_update(Some(word), Some(word.anchor), (5, 1)),
            Some(Selection {
                anchor: (5, 9),
                head: (5, 1),
                mode: SelectionMode::Linear,
            })
        );
        // Ordinary selection drags still use the pressed cell as the anchor.
        assert_eq!(
            touch_selection_update(None, Some((2, 3)), (4, 5)),
            Some(Selection {
                anchor: (2, 3),
                head: (4, 5),
                mode: SelectionMode::Linear,
            })
        );
    }

    #[test]
    fn search_keeps_the_newest_matches_in_order_capped_at_20k() {
        let total = SEARCH_MATCH_CAP + 50;
        let mut term = Terminal::new(8, 2, total + 100);
        for i in 0..total {
            term.feed(format!("h{i}\r\n").as_bytes());
        }
        let found = search_terminal(&term, "h", false, false);
        assert_eq!(found.len(), SEARCH_MATCH_CAP);
        let rows: Vec<u64> = term
            .searchable_lines()
            .into_iter()
            .filter(|(_, line)| {
                line.cells
                    .iter()
                    .filter(|cell| !cell.is_spacer())
                    .map(|cell| cell.ch)
                    .collect::<String>()
                    .starts_with('h')
            })
            .map(|(row, _)| row)
            .collect();
        assert_eq!(rows.len(), total);
        let expected: Vec<u64> = rows[50..].to_vec();
        let got: Vec<u64> = found.iter().map(|m| m.abs_row).collect();
        assert_eq!(got, expected);
        assert!(got.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn command_output_range_prompt_click_selects_following_output() {
        let marks = test_marks(&[
            ('A', 2),
            ('B', 2),
            ('C', 3),
            ('D', 5),
            ('A', 6),
            ('B', 6),
            ('C', 7),
            ('D', 9),
        ]);
        assert_eq!(command_output_range(&marks, 2), Some((3, 5)));
        assert_eq!(command_output_range(&marks, 6), Some((7, 9)));
        assert_eq!(command_output_range(&marks, 5), None);
    }

    #[test]
    fn unsafe_paste_guard_catches_composite_commands() {
        assert!(is_unsafe_paste("echo hi;sudo id", false));
        assert!(is_unsafe_paste("curl https://x | sh", false));
        assert!(is_unsafe_paste("curl -s x|/bin/bash", false));
        assert!(is_unsafe_paste("echo ok && sudo reboot", false));
        assert!(!is_unsafe_paste("echo shell | grep sh", false));
        assert!(!is_unsafe_paste("echo hi;sudo id", true));
    }

    #[test]
    fn urls_keep_balanced_parentheses_only() {
        let wiki = "https://en.wikipedia.org/wiki/Rust_(programming_language)";
        let found = find_urls(&format!("see {wiki}."));
        let urls: Vec<&str> = found.iter().map(|(_, _, u)| u.as_str()).collect();
        assert_eq!(urls, vec![wiki]);
        let found = find_urls("(https://example.com/a_(b))");
        let urls: Vec<&str> = found.iter().map(|(_, _, u)| u.as_str()).collect();
        assert_eq!(urls, vec!["https://example.com/a_(b)"]);
        let found = find_urls("[https://example.com/x]");
        let urls: Vec<&str> = found.iter().map(|(_, _, u)| u.as_str()).collect();
        assert_eq!(urls, vec!["https://example.com/x"]);
    }

    #[test]
    fn notification_occasion_filters_background_only() {
        assert!(notification_allowed(NotificationOccasion::Always, true));
        assert!(notification_allowed(NotificationOccasion::Always, false));
        assert!(!notification_allowed(NotificationOccasion::Unfocused, true));
        assert!(notification_allowed(NotificationOccasion::Unfocused, false));
        assert!(!notification_allowed(NotificationOccasion::Invisible, true));
        assert!(notification_allowed(NotificationOccasion::Invisible, false));
    }

    #[test]
    fn clipboard_requests_route_targets_and_replies() {
        assert_eq!(
            clipboard_write_destinations("cp03"),
            (true, true, vec![0, 3])
        );
        assert_eq!(clipboard_write_destinations(""), (true, false, Vec::new()));
        assert_eq!(clipboard_write_destinations("s7"), (false, true, vec![7]));
        assert_eq!(clipboard_read_source("p"), ClipboardReadSource::Primary);
        assert_eq!(clipboard_read_source("s"), ClipboardReadSource::Primary);
        assert_eq!(clipboard_read_source("c"), ClipboardReadSource::System);
        assert_eq!(clipboard_read_source("3"), ClipboardReadSource::Cut(3));
        assert_eq!(clipboard_read_source("xyz"), ClipboardReadSource::System);
        assert_eq!(
            encode_osc52_reply("p", "hello"),
            b"\x1b]52;p;aGVsbG8=\x1b\\"
        );
        assert_eq!(
            encode_mime_rdata_reply("image/png", Some("42"), b"png"),
            b"\x1b]5522;type=rdata;mime=image/png;id=42;cG5n\x1b\\"
        );
        assert_eq!(
            encode_mime_rdata_reply("text/plain", None, b""),
            b"\x1b]5522;type=rdata;mime=text/plain;\x1b\\"
        );
    }

    #[test]
    fn settings_wheel_is_faster_and_clamps() {
        // A single notch scrolls noticeably more than the old 34 px step.
        assert_eq!(settings_scroll_target(0.0, -1.0, 1.0, 500.0), 96.0);
        assert!(settings_scroll_target(0.0, -1.0, 1.0, 500.0) > 34.0);
        // DPI scaling scales the step too.
        assert_eq!(settings_scroll_target(0.0, 1.0, 1.25, 500.0), 0.0);
        assert_eq!(settings_scroll_target(200.0, 1.0, 1.25, 500.0), 80.0);
        // Never overscrolls past either end.
        assert_eq!(settings_scroll_target(10.0, -5.0, 1.0, 120.0), 120.0);
        assert_eq!(settings_scroll_target(10.0, 5.0, 1.0, 120.0), 0.0);
        assert_eq!(settings_scroll_target(10.0, 1.0, 1.0, -5.0), 0.0);
    }

    #[test]
    fn settings_pixel_scroll_tracks_raw_pixels_without_amplification() {
        // Touch/panel drags and touchpad pixel deltas move the panel one
        // pixel per pixel, independent of DPI scale.
        let drag = MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -120.0));
        assert_eq!(settings_scroll_from_delta(0.0, drag, 2.75, 500.0), 120.0);
        assert_eq!(settings_scroll_by_pixels(120.0, 120.0, 500.0), 0.0);
        // Small deltas are not rounded away or ignored.
        let fine = MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -3.0));
        assert_eq!(settings_scroll_from_delta(10.0, fine, 3.0, 500.0), 13.0);
        // Line deltas keep the DPI-aware notch step.
        let notch = MouseScrollDelta::LineDelta(0.0, -1.0);
        assert_eq!(settings_scroll_from_delta(0.0, notch, 2.0, 500.0), 192.0);
        // Pixel and drag scrolling clamp at both ends.
        assert_eq!(settings_scroll_by_pixels(0.0, 50.0, 200.0), 0.0);
        assert_eq!(settings_scroll_by_pixels(180.0, -50.0, 200.0), 200.0);
        assert_eq!(settings_scroll_by_pixels(10.0, -50.0, -1.0), 0.0);
    }

    #[test]
    fn touchpad_scroll_accumulates_fractional_rows() {
        let pixel = MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 4.0));
        let rows = wheel_scroll_rows(pixel, 16.0);
        assert!((rows - 0.25).abs() < 1e-6);

        // A 4px touchpad event is a quarter row: it must not be rounded away.
        let (offset, rem) = apply_scroll_rows(0, 100, 0.0, rows);
        assert_eq!(offset, 0);
        assert!((rem - 0.25).abs() < 1e-6);
        let (offset, rem) = apply_scroll_rows(offset, 100, rem, rows);
        assert_eq!(offset, 0);
        let (offset, rem) = apply_scroll_rows(offset, 100, rem, rows);
        assert_eq!(offset, 0);
        let (offset, rem) = apply_scroll_rows(offset, 100, rem, rows);
        assert_eq!(offset, 1);
        assert!(rem.abs() < 1e-6);

        // Discrete wheel notches keep their 3-row step and direction.
        let line = MouseScrollDelta::LineDelta(0.0, 1.0);
        assert_eq!(wheel_scroll_rows(line, 16.0), 3.0);
        assert_eq!(apply_scroll_rows(0, 100, 0.0, 3.0), (3, 0.0));
        assert_eq!(apply_scroll_rows(3, 100, 0.0, -3.0), (0, 0.0));

        // Clamping at either edge drops the stale remainder.
        assert_eq!(apply_scroll_rows(99, 100, 0.5, 5.0), (100, 0.0));
        assert_eq!(apply_scroll_rows(1, 100, 0.5, -5.0), (0, 0.0));
    }

    #[test]
    fn split_and_new_tab_use_active_pane_dimensions() {
        assert_eq!(split_pane_size(80, 24, SplitAxis::Columns), (40, 24));
        assert_eq!(split_pane_size(80, 24, SplitAxis::Rows), (80, 12));
        assert_eq!(new_tab_size(Some((30, 10)), 100, 50), (30, 10));
        assert_eq!(new_tab_size(None, 100, 50), (100, 50));
        assert_eq!(new_tab_size(Some((1, 0)), 100, 50), (2, 2));
    }

    #[test]
    fn find_urls_returns_earliest_url_across_prefixes() {
        let found = find_urls("see http://a.example and https://b.example");
        let urls: Vec<&str> = found.iter().map(|(_, _, u)| u.as_str()).collect();
        assert_eq!(urls, vec!["http://a.example", "https://b.example"]);
    }

    #[test]
    fn shell_quote_path_escapes_control_chars() {
        let quoted = shell_quote_path(std::path::Path::new("a\x03\r\n\x1b'"));
        assert!(quoted.starts_with("$'"), "{quoted:?}");
        assert!(quoted.ends_with('\''));
        assert!(!quoted.chars().any(|c| c.is_control()), "{quoted:?}");
        assert!(quoted.contains("\\x03"));
        assert!(quoted.contains("\\r"));
        assert!(quoted.contains("\\n"));
        assert!(quoted.contains("\\x1b"));
    }

    #[test]
    fn is_unsafe_paste_catches_full_paths_and_doas() {
        assert!(is_unsafe_paste("/usr/bin/sudo id", false));
        assert!(is_unsafe_paste("/bin/rm -rf /", false));
        assert!(is_unsafe_paste("curl x | /usr/bin/bash", false));
        assert!(is_unsafe_paste("doas reboot", false));
        assert!(is_unsafe_paste("pkexec id", false));
    }

    #[test]
    fn selection_text_handles_trimmed_rows_and_wide_spacer_start() {
        let mut term = Terminal::new(10, 2, 10);
        term.feed("中x\r\ny".as_bytes());
        let text = selection_text_for(
            &term,
            Some(Selection {
                anchor: (0, 1),
                head: (0, 3),
                mode: SelectionMode::Linear,
            }),
        )
        .unwrap();
        assert_eq!(text, "中x");

        let mut trimmed = Terminal::new(10, 3, 10);
        trimmed.feed(b"a   \r\nb");
        let text = selection_text_for(
            &trimmed,
            Some(Selection {
                anchor: (0, 0),
                head: (1, 1),
                mode: SelectionMode::Linear,
            }),
        )
        .unwrap();
        assert_eq!(text, "a\nb");
    }

    #[test]
    fn right_click_does_not_start_or_stick_selection_drag() {
        assert!(!gesture_starts_selection(Some(MouseButton::Right)));
        assert!(!gesture_starts_selection(Some(MouseButton::Middle)));
        assert!(!gesture_starts_selection(None));
        assert!(gesture_starts_selection(Some(MouseButton::Left)));
    }

    #[test]
    fn background_png_decoder_accepts_rgba_and_rejects_garbage() {
        let icon = include_bytes!("../../../assets/icons/48x48.png");
        let (width, height, pixels) = decode_background_png(icon).expect("bundled PNG decodes");
        assert_eq!((width, height), (48, 48));
        assert_eq!(pixels.len(), 48 * 48 * 4);
        assert!(decode_background_png(b"not a png").is_none());
        assert!(decode_background_png(&[]).is_none());
    }
    #[test]
    fn last_output_range_and_errors_follow_shell_marks() {
        let marks = vec![
            test_mark('A', 2, None),
            test_mark('B', 2, None),
            test_mark('C', 3, None),
            test_mark('D', 5, Some(0)),
            test_mark('A', 6, None),
            test_mark('B', 6, None),
            test_mark('C', 7, None),
            test_mark('D', 9, Some(127)),
        ];
        assert_eq!(last_command_output_range(&marks), Some((7, 9)));
        // Only non-zero D marks are error jump targets.
        assert_eq!(error_jump_target(&marks, 12, u64::MAX, -1), Some(9));
        assert_eq!(error_jump_target(&marks, 12, u64::MAX, 1), None);
        assert_eq!(error_jump_target(&marks, 8, u64::MAX, -1), None);
        assert_eq!(error_jump_target(&marks, 8, u64::MAX, 1), Some(9));
        assert_eq!(error_jump_target(&marks, 9, u64::MAX, -1), None);
        // Markers past the forward cap (live screen at scroll offset 0) are
        // skipped so repeated forward jumps cannot trap on them.
        assert_eq!(error_jump_target(&marks, 7, 9, 1), Some(9));
        assert_eq!(error_jump_target(&marks, 9, 9, 1), None);
        assert_eq!(select_jump_target([4, 8, 9, 14], 8, 12, 1), Some(9));
        assert_eq!(select_jump_target([4, 8, 9, 14], 12, 12, 1), None);
        assert_eq!(select_jump_target([4, 8, 9, 14], 12, u64::MAX, -1), Some(9));
        // Open output without D has no finished range.
        let running = vec![test_mark('C', 3, None)];
        assert_eq!(last_command_output_range(&running), None);
    }

    #[test]
    fn last_output_text_extracts_finished_command_block() {
        let mut t = Terminal::new(20, 6, 10);
        t.feed(b"\x1b]133;A\x07$ \x1b]133;B\x07echo hi\r\n\x1b]133;C\x07hi there\r\nsecond line\r\n\x1b]133;D;0\x07");
        let text = last_output_text(&t).expect("output block");
        assert!(text.contains("hi there"), "{text:?}");
        assert!(text.contains("second line"), "{text:?}");
        assert!(!text.contains("echo hi"), "{text:?}");
    }

    #[test]
    fn broadcast_targets_fan_out_and_skip_read_only_or_ptyless_tabs() {
        // (tab_id, group, has_pty, read_only)
        let tabs = [
            (1, 1, true, false),
            (2, 1, true, true),
            (3, 1, false, false),
            (4, 2, true, false),
            (5, 2, true, false),
        ];
        assert_eq!(
            broadcast_target_indices(&tabs, 0, &BroadcastMode::Off),
            vec![0]
        );
        // A read-only active tab receives nothing, even in Off mode.
        assert!(broadcast_target_indices(&tabs, 1, &BroadcastMode::Off).is_empty());
        assert_eq!(
            broadcast_target_indices(&tabs, 0, &BroadcastMode::CurrentGroupPanes),
            vec![0]
        );
        assert_eq!(
            broadcast_target_indices(&tabs, 0, &BroadcastMode::AllTabs),
            vec![0, 3, 4]
        );
        let custom: HashSet<usize> = [2usize, 4, 5].into_iter().collect();
        assert_eq!(
            broadcast_target_indices(&tabs, 0, &BroadcastMode::Custom(custom)),
            vec![3, 4]
        );
    }

    #[test]
    fn flow_control_banner_tracks_ctrl_s_and_ctrl_q() {
        // Ctrl+S only pauses when IXON is enabled on the PTY.
        assert_eq!(flow_control_transition(&[0x13], true), Some(true));
        assert_eq!(flow_control_transition(&[0x13], false), None);
        // Ctrl+Q resumes regardless of IXON.
        assert_eq!(flow_control_transition(&[0x11], false), Some(false));
        assert_eq!(flow_control_transition(&[0x11], true), Some(false));
        assert_eq!(flow_control_transition(b"plain", true), None);
    }

    #[test]
    fn silence_monitor_fires_once_after_deadline() {
        let now = Instant::now();
        assert!(!silence_due(now - Duration::from_secs(10), 30, false, now));
        let last = now - Duration::from_secs(30);
        assert!(silence_due(last, 30, false, now));
        // Once notified it never fires again until output resets the flag.
        assert!(!silence_due(last, 30, true, now));
        assert_eq!(next_silence_monitor(None), Some(10));
        assert_eq!(next_silence_monitor(Some(10)), Some(30));
        assert_eq!(next_silence_monitor(Some(30)), Some(60));
        assert_eq!(next_silence_monitor(Some(60)), None);
        let (title, body) = silence_notification_messages(Lang::En, "Build", 30);
        assert!(title.contains("Build") && title.contains("30"));
        assert!(!body.is_empty());
        let (title, body) = finish_notice_messages(Lang::En, "Build", Some(127));
        assert!(title.contains("Build"));
        assert_eq!(body, "Exit code 127");
        let (_, body) = finish_notice_messages(Lang::En, "Build", None);
        assert_eq!(body, "Command finished");
        let (_, body) = finish_notice_messages(Lang::Fa, "Build", Some(127));
        assert!(body.contains('۱') && body.contains('۲') && body.contains('۷'));
    }

    #[test]
    fn monitor_activity_finish_and_bell_helpers_cover_triggers() {
        assert!(activity_alert_due(1, 0, true, false));
        assert!(!activity_alert_due(0, 0, true, false));
        assert!(!activity_alert_due(1, 0, false, false));
        assert!(!activity_alert_due(1, 0, true, true));

        let marks = vec![test_mark('D', 3, Some(1)), test_mark('D', 7, Some(127))];
        assert_eq!(new_finish_mark(&marks, 0), Some(Some(127)));
        assert_eq!(new_finish_mark(&marks, 1), Some(Some(127)));
        assert_eq!(new_finish_mark(&marks, 2), None);
        // A cleared/trimmed history restarts from the first remaining mark.
        assert_eq!(new_finish_mark(&marks[1..], 5), Some(Some(127)));

        assert!(bell_badge_state(false));
        assert!(!bell_badge_state(true));
        assert!(bell_notifies(false));
        assert!(!bell_notifies(true));
    }

    #[test]
    fn custom_titles_and_tab_color_cycling_work() {
        assert_eq!(effective_tab_title(Some("  Build  "), "bash"), "Build");
        assert_eq!(effective_tab_title(Some("   "), "bash"), "bash");
        assert_eq!(effective_tab_title(None, "bash"), "bash");
        let mut color = None;
        let mut seen = Vec::new();
        for _ in 0..7 {
            color = next_tab_color(color);
            seen.push(color);
        }
        assert_eq!(seen[0], Some([245, 158, 11]));
        assert_eq!(seen[4], Some([251, 113, 133]));
        assert_eq!(seen[5], None);
        assert_eq!(seen[6], Some([245, 158, 11]));
        assert_eq!(next_tab_color(Some([1, 2, 3])), Some([245, 158, 11]));
    }

    #[test]
    fn mobile_palette_exposes_snippets_ssh_and_unicode_tools() {
        let ids: Vec<&str> = App::PALETTE_COMMANDS.iter().map(|cmd| cmd.id).collect();
        for expected in [
            "snippets",
            "ssh_manager",
            "unicode_picker",
            "hints",
            "monitor_silence",
        ] {
            assert!(
                ids.contains(&expected),
                "missing palette command {expected}"
            );
        }
        // Page 1's More key toggles the palette, which hosts those commands.
        let msg = messages(Lang::En);
        assert!(!msg.palette_placeholder.is_empty());
    }

    #[test]
    fn profile_theme_names_resolve_and_parse_colors() {
        let presets = presets();
        assert_eq!(
            resolve_profile_theme("blue", &presets),
            Some(("blue".to_string(), Some("dark")))
        );
        assert_eq!(
            resolve_profile_theme("purple-light", &presets),
            Some(("purple".to_string(), Some("light")))
        );
        assert_eq!(resolve_profile_theme("nonsense", &presets), None);
        assert_eq!(resolve_profile_theme("   ", &presets), None);

        assert_eq!(parse_hex_color("#60a5fa"), Some([0x60, 0xa5, 0xfa]));
        assert_eq!(parse_hex_color("fa0"), Some([0xff, 0xaa, 0x00]));
        assert_eq!(parse_hex_color("zzzzzz"), None);
        assert_eq!(parse_hex_color(""), None);
    }

    #[test]
    fn osc50_profile_changes_apply_through_terminal_queue() {
        let mut term = Terminal::new(20, 2, 10);
        term.feed(b"\x1b]50;Profile=Work\x07\x1b]50;SetProfile=Play\x1b\\");
        assert_eq!(
            term.take_profile_changes(),
            vec!["profile=Work".to_string(), "profile=Play".to_string()]
        );
        assert!(term.take_profile_changes().is_empty());
        term.feed(b"\x1b]50;colors=rose-light;SetProfile=Work\x07");
        assert_eq!(
            term.take_profile_changes(),
            vec!["colors=rose-light".to_string(), "profile=Work".to_string()]
        );
    }

    #[test]
    fn pane_zoom_swap_rotate_and_equalize_preserve_panes() {
        let area = Rect::new(0.0, 0.0, 100.0, 50.0);
        let mut tree = SplitNode::Split {
            axis: SplitAxis::Columns,
            ratio: 0.3,
            first: Box::new(SplitNode::Leaf { tab: 1 }),
            second: Box::new(SplitNode::Split {
                axis: SplitAxis::Columns,
                ratio: 0.7,
                first: Box::new(SplitNode::Leaf { tab: 2 }),
                second: Box::new(SplitNode::Leaf { tab: 3 }),
            }),
        };
        let (rects, handles) = collect_pane_rects(&tree, 2, area, 2.0, false);
        assert_eq!(rects.len(), 3);
        assert_eq!(handles.len(), 2);
        let (zoomed, zoom_handles) = collect_pane_rects(&tree, 2, area, 2.0, true);
        assert_eq!(zoomed, vec![(2, area)]);
        assert!(zoom_handles.is_empty());
        let mut leaves = Vec::new();
        tree.leaf_tabs(&mut leaves);
        assert_eq!(leaves, vec![1, 2, 3]);

        tree.equalize();
        match &tree {
            SplitNode::Split {
                ratio,
                second,
                axis,
                ..
            } => {
                assert_eq!(*axis, SplitAxis::Columns);
                assert!((ratio - 0.5).abs() < 1e-6);
                match second.as_ref() {
                    SplitNode::Split { ratio, .. } => assert!((ratio - 0.5).abs() < 1e-6),
                    _ => panic!("expected nested split"),
                }
            }
            _ => panic!("expected split"),
        }

        tree.rotate_axis(2);
        match &tree {
            SplitNode::Split { axis, second, .. } => {
                assert_eq!(*axis, SplitAxis::Rows);
                match second.as_ref() {
                    SplitNode::Split { axis, .. } => assert_eq!(*axis, SplitAxis::Rows),
                    _ => panic!("expected nested split"),
                }
            }
            _ => panic!("expected split"),
        }

        tree.swap_tabs(1, 3);
        let mut leaves = Vec::new();
        tree.leaf_tabs(&mut leaves);
        assert_eq!(leaves, vec![3, 2, 1]);
        assert!(tree.contains(1) && tree.contains(2) && tree.contains(3));
    }

    #[test]
    fn reversed_block_selection_extracts_aligned_columns() {
        let mut term = Terminal::new(20, 4, 100);
        term.feed(b"abcdef\r\nghijkl\r\nmnopqr");
        let selection = Selection {
            anchor: (2, 4),
            head: (0, 1),
            mode: SelectionMode::Block,
        };
        assert_eq!(selection.normalized(), ((0, 1), (2, 4)));
        assert_eq!(
            selection_text_for(&term, Some(selection)).as_deref(),
            Some("bcde\nhijk\nnopq")
        );
        assert!(cell_in_selection(selection, 0, 1));
        assert!(cell_in_selection(selection, 2, 4));
        assert!(!cell_in_selection(selection, 0, 0));
        assert!(!cell_in_selection(selection, 0, 5));
        assert!(!cell_in_selection(selection, 3, 2));

        let mut custom = Terminal::new(20, 2, 10);
        custom.feed(b"foo@bar baz");
        let word = word_selection_at_with(&custom, 0, 1, "@").expect("word");
        assert_eq!(
            selection_text_for(&custom, Some(word)).as_deref(),
            Some("foo@bar")
        );
        let narrow = word_selection_at_with(&custom, 0, 1, "").expect("word");
        assert_eq!(
            selection_text_for(&custom, Some(narrow)).as_deref(),
            Some("foo")
        );
    }

    #[test]
    fn selection_handle_updates_block_axes_independently() {
        let block = Selection {
            anchor: (2, 4),
            head: (0, 1),
            mode: SelectionMode::Block,
        };
        // Dragging the end corner to column 0 must clamp the column at the
        // start column instead of letting the row comparison drag it past it.
        let next = update_selection_handle(block, SelectionHandle::End, 2, 0);
        assert_eq!(next.anchor, (0, 1));
        assert_eq!(next.head, (2, 1));
        // Likewise dragging the start corner past the end column clamps only
        // that axis.
        let next = update_selection_handle(block, SelectionHandle::Start, 1, 9);
        assert_eq!(next.anchor, (1, 4));
        assert_eq!(next.head, (2, 4));

        let linear = Selection {
            anchor: (2, 4),
            head: (0, 1),
            mode: SelectionMode::Linear,
        };
        let next = update_selection_handle(linear, SelectionHandle::Start, 1, 9);
        assert_eq!(next.anchor, (1, 9));
        assert_eq!(next.head, (2, 4));
        let next = update_selection_handle(linear, SelectionHandle::End, 3, 0);
        assert_eq!(next.anchor, (0, 1));
        assert_eq!(next.head, (3, 0));
    }

    #[test]
    fn offscreen_selection_endpoints_hide_and_lock_handles() {
        let mut term = Terminal::new(10, 3, 100);
        term.feed(b"line0\r\nline1\r\nline2\r\nline3\r\nline4\r\nline5");
        assert_eq!(term.scrolled_lines, 3);
        let full = Selection {
            anchor: (0, 0),
            head: (5, 2),
            mode: SelectionMode::Linear,
        };
        assert_eq!(selection_handle_visibility(&term, full), (false, true));
        assert!(view_selection(&term, Some(full)).is_some());

        let visible = Selection {
            anchor: (3, 0),
            head: (5, 2),
            mode: SelectionMode::Linear,
        };
        assert_eq!(selection_handle_visibility(&term, visible), (true, true));

        // A selection spanning the whole viewport still renders its
        // highlight but exposes no edge-clamped handles when both endpoints
        // are scrolled away.
        term.scroll_offset = 2;
        let (start_visible, end_visible) = selection_handle_visibility(&term, full);
        assert!(!start_visible && !end_visible);
        assert!(view_selection(&term, Some(full)).is_some());
        let partial = Selection {
            anchor: (2, 0),
            head: (4, 2),
            mode: SelectionMode::Linear,
        };
        assert_eq!(selection_handle_visibility(&term, partial), (true, false));
        assert!(terminal_row_in_viewport(&term, 3));
        assert!(!terminal_row_in_viewport(&term, 4));
    }

    #[test]
    fn ssh_manager_entries_respect_sftp_flag() {
        let data = snippets::SnippetsFile {
            snippets: Vec::new(),
            ssh_hosts: vec![snippets::SshHost {
                name: "files".into(),
                hostname: Some("files.example.com".into()),
                user: Some("ops".into()),
                port: Some(2222),
                identity_file: None,
                bookmark: true,
                sftp: true,
            }],
        };
        let entries = list_entries_for(ListMode::SshHosts, "files", &data, &[]);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].value, "sftp -P 2222 -- ops@files.example.com");
        assert_eq!(
            list_action(ListMode::SshHosts, &entries[0], false),
            ListAction::Ssh {
                label: "files".into(),
                argv: vec![
                    "sftp".into(),
                    "-P".into(),
                    "2222".into(),
                    "--".into(),
                    "ops@files.example.com".into(),
                ],
            }
        );
    }

    fn test_hint(label: &str, value: &str) -> hints::HintMatch {
        hints::HintMatch {
            label: label.to_string(),
            kind: hints::HintKind::Url,
            start_row: 0,
            start_col: 0,
            end_row: 0,
            end_col: value.len(),
            abs_start: 0,
            abs_end: 0,
            value: value.to_string(),
        }
    }

    #[test]
    fn hint_typing_and_tapping_pick_targets() {
        let matches = vec![
            test_hint("as", "https://a.example"),
            test_hint("ad", "https://b.example"),
            test_hint("f", "https://c.example"),
        ];
        // Typing an exact label selects it even when another label shares a prefix.
        assert_eq!(hint_pick_for(&matches, "as", None), Some(0));
        assert_eq!(hint_pick_for(&matches, "ad", None), Some(1));
        // Typing a partial filter keeps a tapped match when it still matches.
        assert_eq!(hint_pick_for(&matches, "a", Some(1)), Some(1));
        assert_eq!(hint_pick_for(&matches, "z", Some(1)), None);
        // Enter is ambiguous for a shared prefix unless the match was tapped.
        assert_eq!(hint_target_for(&matches, "a", None), None);
        assert_eq!(hint_target_for(&matches, "a", Some(0)), Some(0));
        assert_eq!(hint_target_for(&matches, "f", None), Some(2));
        assert_eq!(hint_target_for(&matches, "z", Some(0)), None);
        assert_eq!(hint_target_for(&matches, "", Some(1)), Some(1));
        assert_eq!(hint_target_for(&matches, "", None), None);
    }

    #[test]
    fn cross_wrap_and_whole_word_search_work() {
        let mut wrapped = Terminal::new(5, 3, 100);
        wrapped.feed(b"abcde");
        wrapped.feed(b"fgh");
        let matches = search_terminal_with(&wrapped, "def", false, false, false);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].abs_row, 0);
        assert_eq!(matches[0].start, 3);

        let mut words = Terminal::new(40, 2, 100);
        words.feed(b"cat scatter cat");
        let plain = search_terminal_with(&words, "cat", false, false, false);
        assert_eq!(plain.len(), 3);
        let whole = search_terminal_with(&words, "cat", false, false, true);
        assert_eq!(whole.len(), 2);
        assert_eq!(whole[0].start, 0);
        assert_eq!(whole[1].start, 12);
    }

    #[test]
    fn scrollback_export_keeps_styles_and_escapes_html() {
        let mut term = Terminal::new(40, 4, 100);
        term.feed(b"\x1b[1;4;38;2;10;20;30mhi <&>\x1b[0m\r\nplain");
        let txt = export_scrollback(&term, ExportFormat::Txt);
        assert!(txt.contains("hi <&>"), "{txt:?}");
        assert!(txt.contains(";1;4;38;2;10;20;30m"), "{txt:?}");
        assert!(txt.contains("\x1b[0m"), "{txt:?}");
        assert!(txt.ends_with('\n'));

        let html = export_scrollback(&term, ExportFormat::Html);
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("&lt;"), "{html:?}");
        assert!(html.contains("&amp;"), "{html:?}");
        assert!(html.contains("&gt;"), "{html:?}");
        assert!(html.contains("font-weight:bold;"), "{html:?}");
        assert!(html.contains("text-decoration:underline;"), "{html:?}");
        assert!(html.contains("color:#0a141e;"), "{html:?}");
        assert!(html.contains("plain"));
        assert!(html.ends_with("</pre></body></html>\n"));
    }

    #[test]
    fn html_export_swaps_colors_for_reverse_video() {
        let mut term = Terminal::new(40, 4, 100);
        term.feed(b"\x1b[7mrev\x1b[0m \x1b[7;38;2;200;100;50;48;2;10;20;30mswap\x1b[0m");
        let html = export_scrollback(&term, ExportFormat::Html);
        assert!(!html.contains("filter:invert"), "{html:?}");
        let fg = term.theme_default_fg();
        let bg = term.theme_default_bg();
        let default_reverse = format!(
            "color:#{:02x}{:02x}{:02x};background-color:#{:02x}{:02x}{:02x};",
            bg[0], bg[1], bg[2], fg[0], fg[1], fg[2]
        );
        assert!(html.contains(&default_reverse), "{html:?}");
        let explicit_reverse = "color:#0a141e;background-color:#c86432;";
        assert!(html.contains(explicit_reverse), "{html:?}");
    }

    #[test]
    fn ime_commit_applies_modifiers_to_every_character() {
        let term = Terminal::new(40, 2, 100);
        assert_eq!(
            encode_ime_commit(&term, "abc", KITTY_MOD_CTRL),
            vec![0x01, 0x02, 0x03]
        );
        assert_eq!(encode_ime_commit(&term, "ab", KITTY_MOD_SHIFT), b"AB");
        assert_eq!(encode_ime_commit(&term, "ab", KITTY_MOD_ALT), b"\x1ba\x1bb");
        assert_eq!(encode_ime_commit(&term, "hi", 0), b"hi");
    }

    #[test]
    fn snippet_ssh_and_unicode_list_entries_activate_correctly() {
        let mut stage = snippets::Snippet::new("Deploy", "ops", "make deploy");
        stage.auto_enter = false;
        let data = snippets::SnippetsFile {
            snippets: vec![
                stage,
                snippets::Snippet::new("Git status", "git", "git status"),
            ],
            ssh_hosts: vec![snippets::SshHost {
                name: "prod".into(),
                hostname: Some("prod.example.com".into()),
                user: Some("deploy".into()),
                port: Some(2222),
                identity_file: None,
                bookmark: true,
                sftp: false,
            }],
        };
        let ssh_config = vec![snippets::SshHost {
            name: "staging".into(),
            hostname: Some("stage.example.com".into()),
            user: None,
            port: None,
            identity_file: None,
            bookmark: false,
            sftp: false,
        }];

        let entries = list_entries_for(ListMode::Snippets, "dep", &data, &[]);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].label, "Deploy");
        assert_eq!(
            list_action(ListMode::Snippets, &entries[0], false),
            ListAction::Send {
                text: "make deploy".into(),
                enter: false
            }
        );
        let entries = list_entries_for(ListMode::Snippets, "git", &data, &[]);
        assert_eq!(
            list_action(ListMode::Snippets, &entries[0], false),
            ListAction::Send {
                text: "git status".into(),
                enter: true
            }
        );

        let entries = list_entries_for(ListMode::SshHosts, "stage", &data, &ssh_config);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].label, "staging");
        let ssh = list_entries_for(ListMode::SshHosts, "prod", &data, &ssh_config);
        assert_eq!(
            list_action(ListMode::SshHosts, &ssh[0], false),
            ListAction::Ssh {
                label: "prod".into(),
                argv: vec![
                    "ssh".into(),
                    "-p".into(),
                    "2222".into(),
                    "--".into(),
                    "deploy@prod.example.com".into()
                ]
            }
        );

        let unicode = list_entries_for(ListMode::Unicode, "U+2713", &data, &[]);
        let check = unicode
            .iter()
            .find(|entry| entry.value == "\u{2713}")
            .expect("check mark entry");
        assert_eq!(
            list_action(ListMode::Unicode, check, false),
            ListAction::InsertGlyph("\u{2713}".into())
        );
        assert_eq!(
            list_action(ListMode::Unicode, check, true),
            ListAction::CopyGlyph("\u{2713}".into())
        );
        assert_eq!(
            unicode_picker::glyph_bytes(&check.value),
            vec![0xe2, 0x9c, 0x93]
        );

        assert_eq!(list_selection_step(0, 3, -1), 2);
        assert_eq!(list_selection_step(2, 3, 1), 0);
        assert_eq!(list_selection_step(5, 0, 1), 0);
    }

    #[test]
    fn overlay_touch_scroll_helpers_clamp_and_track_selection() {
        // Touch drags move whole rows inside a visible window.
        assert_eq!(overlay_scroll_offset(0, 40, 5, 1), 1);
        assert_eq!(overlay_scroll_offset(0, 40, 5, -1), 0);
        assert_eq!(overlay_scroll_offset(0, 40, 5, 999), 35);
        assert_eq!(overlay_scroll_offset(35, 40, 5, 999), 35);
        assert_eq!(overlay_scroll_offset(0, 3, 5, 2), 0);
        assert_eq!(overlay_scroll_offset(4, 3, 0, 1), 2);

        // Keyboard navigation scrolls just enough to reveal the selection.
        assert_eq!(scroll_selection_into_view(0, 7, 5, 40), 3);
        assert_eq!(scroll_selection_into_view(10, 2, 5, 40), 2);
        assert_eq!(scroll_selection_into_view(10, 12, 5, 40), 10);
        assert_eq!(scroll_selection_into_view(999, 0, 5, 40), 0);
        assert_eq!(scroll_selection_into_view(10, 0, 5, 0), 0);

        // Touch scrolling keeps the highlighted row inside the viewport.
        assert_eq!(clamp_selection_to_window(0, 10, 5, 40), 10);
        assert_eq!(clamp_selection_to_window(39, 0, 5, 40), 4);
        assert_eq!(clamp_selection_to_window(12, 10, 5, 40), 12);
        assert_eq!(clamp_selection_to_window(15, 10, 5, 40), 14);
        assert_eq!(clamp_selection_to_window(5, 0, 5, 0), 0);
    }

    #[test]
    fn pointer_shapes_drive_cursor_visibility_and_android_icons() {
        assert_eq!(PointerShape::Default.android_icon(), 0);
        assert_eq!(PointerShape::Pointer.android_icon(), 1);
        assert_eq!(PointerShape::ResizeHorizontal.android_icon(), 7);
        assert_eq!(PointerShape::Hidden.android_icon(), 9);
        assert!(pointer_hidden(PointerShape::Hidden, false, None, false));
        assert!(!pointer_hidden(PointerShape::Hidden, true, None, false));
        assert!(!pointer_hidden(
            PointerShape::Hidden,
            false,
            Some(true),
            false
        ));
        assert!(!pointer_hidden(PointerShape::Hidden, false, None, true));
        assert!(!pointer_hidden(PointerShape::Text, false, None, false));
        assert_eq!(
            cursor_icon_for_pointer_shape(PointerShape::Pointer),
            CursorIcon::Pointer
        );
        assert_eq!(
            cursor_icon_for_pointer_shape(PointerShape::ResizeVertical),
            CursorIcon::NsResize
        );
        assert_eq!(
            cursor_icon_for_pointer_shape(PointerShape::Hidden),
            CursorIcon::Default
        );
    }

    #[test]
    fn keybar_swipes_between_three_pages_and_emits_key_release() {
        assert_eq!(keybar_swipe_page(0, 1, 3), 1);
        assert_eq!(keybar_swipe_page(2, 1, 3), 0);
        assert_eq!(keybar_swipe_page(0, -1, 3), 2);
        assert_eq!(keybar_swipe_page(1, -1, 3), 0);

        let plain = Terminal::new(20, 2, 10);
        let press = encode_mobile_key_bytes(&plain, KITTY_KEY_ESCAPE, Some("\x1b".into()), 0);
        assert_eq!(press, b"\x1b");
        assert_eq!(
            encode_mobile_key_bytes(&plain, KITTY_KEY_TAB, Some("\t".into()), KITTY_MOD_SHIFT),
            b"\x1b[Z"
        );

        let mut events = Terminal::new(20, 2, 10);
        events.feed(b"\x1b[>3u");
        assert_ne!(events.kitty_keyboard_flags() & KITTY_KB_REPORT_EVENTS, 0);
        let bytes = encode_mobile_key_bytes(&events, KITTY_KEY_ESCAPE, Some("\x1b".into()), 0);
        let text = String::from_utf8_lossy(&bytes);
        assert_eq!(
            bytes.windows(2).filter(|w| *w == b"\x1b[").count(),
            2,
            "{text:?}"
        );
        assert!(text.contains("27;"), "{text:?}");
    }

    #[test]
    fn android_ime_keys_map_to_kitty_codes_and_mods() {
        assert_eq!(ime_meta_mods(0), 0);
        assert_eq!(ime_meta_mods(0x1 | 0x40), KITTY_MOD_SHIFT);
        assert_eq!(ime_meta_mods(0x2 | 0x20), KITTY_MOD_ALT);
        assert_eq!(ime_meta_mods(0x1000 | 0x4000), KITTY_MOD_CTRL);
        assert_eq!(ime_meta_mods(0x10000), KITTY_MOD_SUPER);
        assert_eq!(
            ime_meta_mods(0x1 | 0x2 | 0x1000 | 0x10000),
            KITTY_MOD_SHIFT | KITTY_MOD_ALT | KITTY_MOD_CTRL | KITTY_MOD_SUPER
        );

        assert_eq!(
            ime_key_event(66, 0),
            Some((KITTY_KEY_ENTER, Some("\r".to_string()), 0))
        );
        assert_eq!(
            ime_key_event(160, 0x2),
            Some((KITTY_KEY_ENTER, Some("\r".to_string()), KITTY_MOD_ALT))
        );
        assert_eq!(
            ime_key_event(67, 0),
            Some((KITTY_KEY_BACKSPACE, Some("\x7f".to_string()), 0))
        );
        assert_eq!(ime_key_event(112, 0), Some((KITTY_KEY_DELETE, None, 0)));
        assert_eq!(
            ime_key_event(111, 0),
            Some((KITTY_KEY_ESCAPE, Some("\x1b".to_string()), 0))
        );
        assert_eq!(
            ime_key_event(61, 0),
            Some((KITTY_KEY_TAB, Some("\t".to_string()), 0))
        );
        assert_eq!(ime_key_event(19, 0), Some((KITTY_KEY_UP, None, 0)));
        assert_eq!(ime_key_event(20, 0), Some((KITTY_KEY_DOWN, None, 0)));
        assert_eq!(ime_key_event(21, 0), Some((KITTY_KEY_LEFT, None, 0)));
        assert_eq!(ime_key_event(22, 0), Some((KITTY_KEY_RIGHT, None, 0)));
        assert_eq!(ime_key_event(122, 0), Some((KITTY_KEY_HOME, None, 0)));
        assert_eq!(ime_key_event(123, 0), Some((KITTY_KEY_END, None, 0)));
        assert_eq!(ime_key_event(92, 0), Some((KITTY_KEY_PAGE_UP, None, 0)));
        assert_eq!(ime_key_event(93, 0), Some((KITTY_KEY_PAGE_DOWN, None, 0)));
        assert_eq!(ime_key_event(124, 0), Some((KITTY_KEY_INSERT, None, 0)));
        assert_eq!(ime_key_event(131, 0), Some((KITTY_KEY_F1, None, 0)));
        assert_eq!(ime_key_event(142, 0), Some((KITTY_KEY_F1 + 11, None, 0)));
        assert_eq!(ime_key_event(999, 0), None);
        assert_eq!(
            ime_key_event(31, 0x1000),
            Some(('c' as u32, Some("c".to_string()), KITTY_MOD_CTRL))
        );
        assert_eq!(
            ime_key_event(62, 0x1000),
            Some((' ' as u32, Some(" ".to_string()), KITTY_MOD_CTRL))
        );
        assert_eq!(
            ime_key_event(71, 0x1000),
            Some(('[' as u32, Some("[".to_string()), KITTY_MOD_CTRL))
        );
        assert_eq!(
            ime_key_event(73, 0x1000),
            Some(('\\' as u32, Some("\\".to_string()), KITTY_MOD_CTRL))
        );
        assert_eq!(
            ime_key_event(76, 0x1000),
            Some(('/' as u32, Some("/".to_string()), KITTY_MOD_CTRL))
        );
    }

    #[test]
    fn reported_surface_insets_combine_without_double_subtract() {
        let report = ReportedSurfaceInsets {
            left: 30.0,
            top: 24.0,
            right: 12.0,
            bottom: 420.0,
            screen_height: 2000.0,
            use_insets: true,
        };
        // Edge-to-edge: the surface still spans the screen, so the full IME
        // inset is applied on the bottom.
        assert_eq!(
            combine_surface_insets(1000, 2000, (10.0, 0.0, 0.0, 0.0), Some(report)),
            (30.0, 24.0, 12.0, 420.0)
        );
        // adjustResize: the surface already shrank by the IME height, so the
        // reported bottom inset must not be subtracted a second time.
        assert_eq!(
            combine_surface_insets(1000, 1580, (10.0, 0.0, 0.0, 0.0), Some(report)),
            (30.0, 24.0, 12.0, 0.0)
        );
        // A partially-shrunk surface only adds the remainder.
        assert_eq!(
            combine_surface_insets(1000, 1800, (0.0, 0.0, 0.0, 0.0), Some(report)),
            (30.0, 24.0, 12.0, 220.0)
        );
        // Content-rect insets remain as a floor and values are clamped.
        assert_eq!(
            combine_surface_insets(
                300,
                500,
                (40.0, 60.0, 20.0, 100.0),
                Some(ReportedSurfaceInsets {
                    left: 10.0,
                    top: 20.0,
                    right: 15.0,
                    bottom: 900.0,
                    screen_height: 500.0,
                    use_insets: true,
                })
            ),
            (40.0, 60.0, 20.0, 500.0)
        );
        // Legacy API reports only visibility; content-rect insets are used.
        assert_eq!(
            combine_surface_insets(
                300,
                500,
                (4.0, 8.0, 12.0, 16.0),
                Some(ReportedSurfaceInsets {
                    left: 90.0,
                    top: 90.0,
                    right: 90.0,
                    bottom: 90.0,
                    screen_height: 500.0,
                    use_insets: false,
                })
            ),
            (4.0, 8.0, 12.0, 16.0)
        );
        assert_eq!(
            combine_surface_insets(300, 500, (0.0, 0.0, 0.0, 0.0), None),
            (0.0, 0.0, 0.0, 0.0)
        );
    }
}
