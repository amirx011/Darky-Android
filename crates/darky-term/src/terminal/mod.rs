//! Native terminal emulator: VT parser state, Kitty keyboard/graphics
//! protocols, scrollback, SGR, cursor and screen modes.

mod csi;
mod dcs;
mod keyboard;
mod osc;

pub(crate) use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_COLOR_GENERATION: AtomicU64 = AtomicU64::new(1);

fn next_color_generation() -> u64 {
    NEXT_COLOR_GENERATION.fetch_add(1, Ordering::Relaxed)
}

use csi::*;
pub(crate) use osc::*;

use crate::color::{Cell, Color, Pen, Rgb, TextScaleMeta, UnderlineStyle};
use crate::grid::{reflow_primary, Charset, Line, LineSize, SavedCursor, Screen, Scrollback};
use crate::kitty_graphics::KittyGraphics;
use crate::parser::Parser;
use crate::sixel::decode_sixel;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub const KITTY_MOD_SHIFT: u8 = 0x01;
pub const KITTY_MOD_ALT: u8 = 0x02;
pub const KITTY_MOD_CTRL: u8 = 0x04;
pub const KITTY_MOD_SUPER: u8 = 0x08;
pub const KITTY_MOD_HYPER: u8 = 0x10;
pub const KITTY_MOD_META: u8 = 0x20;
pub const KITTY_MOD_CAPS_LOCK: u8 = 0x40;
pub const KITTY_MOD_NUM_LOCK: u8 = 0x80;

pub const KITTY_KB_DISAMBIGUATE: u8 = 0x01;
pub const KITTY_KB_REPORT_EVENTS: u8 = 0x02;
pub const KITTY_KB_ALTERNATE_KEYS: u8 = 0x04;
pub const KITTY_KB_ALL_KEYS: u8 = 0x08;
pub const KITTY_KB_ASSOCIATED_TEXT: u8 = 0x10;

pub const KITTY_KEY_ESCAPE: u32 = 27;
pub const KITTY_KEY_ENTER: u32 = 13;
pub const KITTY_KEY_TAB: u32 = 9;
pub const KITTY_KEY_BACKSPACE: u32 = 127;
pub const KITTY_KEY_INSERT: u32 = 57348;
pub const KITTY_KEY_DELETE: u32 = 57349;
pub const KITTY_KEY_LEFT: u32 = 57417;
pub const KITTY_KEY_RIGHT: u32 = 57418;
pub const KITTY_KEY_UP: u32 = 57419;
pub const KITTY_KEY_DOWN: u32 = 57420;
pub const KITTY_KEY_PAGE_UP: u32 = 57421;
pub const KITTY_KEY_PAGE_DOWN: u32 = 57422;
pub const KITTY_KEY_HOME: u32 = 57423;
pub const KITTY_KEY_END: u32 = 57424;
pub const KITTY_KEY_F1: u32 = 57364;
pub const KITTY_KEY_F2: u32 = 57365;
pub const KITTY_KEY_F3: u32 = 57366;
pub const KITTY_KEY_F4: u32 = 57367;
pub const KITTY_KEY_CAPS_LOCK: u32 = 57358;
pub const KITTY_KEY_SCROLL_LOCK: u32 = 57359;
pub const KITTY_KEY_NUM_LOCK: u32 = 57360;
pub const KITTY_KEY_PRINT_SCREEN: u32 = 57361;
pub const KITTY_KEY_PAUSE: u32 = 57362;
pub const KITTY_KEY_MENU: u32 = 57363;
pub const KITTY_KEY_MEDIA_PLAY: u32 = 57428;
pub const KITTY_KEY_MEDIA_PAUSE: u32 = 57429;
pub const KITTY_KEY_MEDIA_PLAY_PAUSE: u32 = 57430;
pub const KITTY_KEY_MEDIA_REVERSE: u32 = 57431;
pub const KITTY_KEY_MEDIA_STOP: u32 = 57432;
pub const KITTY_KEY_MEDIA_FAST_FORWARD: u32 = 57433;
pub const KITTY_KEY_MEDIA_REWIND: u32 = 57434;
pub const KITTY_KEY_MEDIA_TRACK_NEXT: u32 = 57435;
pub const KITTY_KEY_MEDIA_TRACK_PREVIOUS: u32 = 57436;
pub const KITTY_KEY_MEDIA_RECORD: u32 = 57437;
pub const KITTY_KEY_LOWER_VOLUME: u32 = 57438;
pub const KITTY_KEY_RAISE_VOLUME: u32 = 57439;
pub const KITTY_KEY_MUTE_VOLUME: u32 = 57440;
pub const KITTY_KEY_LEFT_SHIFT: u32 = 57441;
pub const KITTY_KEY_LEFT_CONTROL: u32 = 57442;
pub const KITTY_KEY_LEFT_ALT: u32 = 57443;
pub const KITTY_KEY_LEFT_SUPER: u32 = 57444;
pub const KITTY_KEY_LEFT_HYPER: u32 = 57445;
pub const KITTY_KEY_LEFT_META: u32 = 57446;
pub const KITTY_KEY_RIGHT_SHIFT: u32 = 57447;
pub const KITTY_KEY_RIGHT_CONTROL: u32 = 57448;
pub const KITTY_KEY_RIGHT_ALT: u32 = 57449;
pub const KITTY_KEY_RIGHT_SUPER: u32 = 57450;
pub const KITTY_KEY_RIGHT_HYPER: u32 = 57451;
pub const KITTY_KEY_RIGHT_META: u32 = 57452;
pub const KITTY_KEY_ISO_LEVEL5_SHIFT: u32 = 57453;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyEventType {
    #[default]
    Press,
    Repeat,
    Release,
}

#[derive(Clone, Debug, Default)]
pub struct KeyInput {
    pub code: u32,
    pub shifted: Option<u32>,
    pub base_layout: Option<u32>,
    pub text: Option<String>,
    pub mods: u8,
    pub event_type: KeyEventType,
    pub keypad: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseMode {
    Off,
    Click,
    Drag,
    Move,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseEncoding {
    X10,
    Utf8,
    Sgr,
    Urxvt,
    SgrPixel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Bar,
    Underline,
}

/// Mouse pointer icon requested by OSC 22 (Kitty / XTerm pointer shapes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerShape {
    #[default]
    Default,
    Pointer,
    Text,
    Crosshair,
    Wait,
    NotAllowed,
    Grab,
    ResizeHorizontal,
    ResizeVertical,
    Hidden,
}

impl PointerShape {
    pub fn from_name(name: &str) -> Option<Self> {
        let key = name.trim().to_ascii_lowercase();
        let shape = match key.as_str() {
            "default" | "arrow" | "left_ptr" | "0" => Self::Default,
            "pointer" | "hand" | "hand2" | "pointing-hand" | "1" => Self::Pointer,
            "text" | "xterm" | "ibeam" | "i-beam" | "2" => Self::Text,
            "crosshair" | "cross" | "3" => Self::Crosshair,
            "wait" | "watch" | "wrist" | "4" => Self::Wait,
            "not-allowed" | "no-drop" | "forbidden" | "5" => Self::NotAllowed,
            "grab" | "open-hand" | "6" => Self::Grab,
            "ew-resize" | "e-resize" | "w-resize" | "col-resize" | "h-resize" | "7" => {
                Self::ResizeHorizontal
            }
            "ns-resize" | "n-resize" | "s-resize" | "row-resize" | "v-resize" | "8" => {
                Self::ResizeVertical
            }
            "hidden" | "none" | "blank" | "9" => Self::Hidden,
            _ => return None,
        };
        Some(shape)
    }

    /// Numeric id passed to `DarkyActivity.setPointerIcon(int)`.
    pub fn android_icon(self) -> i32 {
        match self {
            Self::Default => 0,
            Self::Pointer => 1,
            Self::Text => 2,
            Self::Crosshair => 3,
            Self::Wait => 4,
            Self::NotAllowed => 5,
            Self::Grab => 6,
            Self::ResizeHorizontal => 7,
            Self::ResizeVertical => 8,
            Self::Hidden => 9,
        }
    }
}

/// Window operation requested by `CSI 10 ; Ps t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowOp {
    Fullscreen(bool),
    Toggle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ColorSnapshot {
    palette: [Rgb; 256],
    default_fg: Rgb,
    default_bg: Rgb,
    cursor_color: Rgb,
    selection_bg: Option<Rgb>,
    selection_fg: Option<Rgb>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalEvent {
    Bell,
    ClipboardStore,
    Title,
    Cwd,
}

/// A desktop notification requested by a program through OSC 9 / 99 / 777.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub title: String,
    pub body: String,
}

/// What happens when the user activates a Kitty OSC 99 notification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotificationAction {
    #[default]
    Focus,
    Report,
}

/// When a Kitty OSC 99 notification should be shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotificationOccasion {
    #[default]
    Always,
    Unfocused,
    Invisible,
}

/// Full Kitty OSC 99 notification (including metadata the host needs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationEvent {
    pub title: String,
    pub body: String,
    pub id: Option<String>,
    /// 0 low, 1 normal, 2 critical.
    pub urgency: u8,
    pub action: NotificationAction,
    pub close_reporting: bool,
    pub occasion: NotificationOccasion,
}

#[derive(Clone, Debug)]
struct PendingNotification {
    id: String,
    event: NotificationEvent,
}

/// OSC 52 clipboard access requested by a program. Reads are resolved by the
/// host so the emulation core never touches the system clipboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardRequest {
    Write { targets: String, data: Vec<u8> },
    Read { targets: String },
}

/// Kitty OSC 5522 MIME clipboard request (`text/plain`, `image/png`, ...).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MimeClipboardRequest {
    Write { mime: String, data: Vec<u8> },
    Read { mime: String, id: Option<String> },
}

#[derive(Clone, Debug, Default)]
struct KittyKeyboardState {
    flags: u8,
    stack: Vec<u8>,
}

pub struct Terminal {
    pub cols: usize,
    pub rows: usize,
    primary: Screen,
    alt: Screen,
    alt_active: bool,
    scrollback: Scrollback,
    pub scroll_offset: usize,
    /// Total lines ever pushed to the scrollback (used to pin the viewport
    /// and Kitty placements while output keeps arriving).
    pub scrolled_lines: u64,
    /// Pixel size of one cell and of the text area, set by the UI.
    pub cell_px: (u32, u32),
    pub screen_px: (u32, u32),
    parser: Parser,
    pub title: String,
    pub cwd: Option<String>,
    pub hyperlinks: std::collections::HashMap<u32, String>,
    /// Client-supplied OSC 8 `id=` strings mapped to internal hyperlink ids.
    hyperlink_ids: std::collections::HashMap<String, u32>,
    next_hyperlink: u32,
    current_hyperlink: Option<u32>,
    pub responses: Vec<u8>,
    pub clipboard_requests: Vec<ClipboardRequest>,
    mime_clipboard_requests: Vec<MimeClipboardRequest>,
    mime_write: Option<(String, Vec<u8>, Option<usize>)>,
    notification_events: Vec<NotificationEvent>,
    osc99_pending: Vec<PendingNotification>,
    pub bell_pending: bool,
    /// Konsole OSC 50 requests (`profile=<name>` or `colors=<theme>`).
    profile_changes: Vec<String>,
    pub dirty: bool,
    pub dirty_rows: Vec<bool>,
    palette_generation: u64,
    pub synchronized_output: bool,
    pub auto_wrap: bool,
    pub insert_mode: bool,
    pub newline_mode: bool,
    pub cursor_visible: bool,
    pub cursor_blink: bool,
    pub cursor_shape: CursorShape,
    /// Shape configured by the user; `CSI 0 q` returns to this one.
    pub default_cursor_shape: CursorShape,
    pub app_cursor_keys: bool,
    pub app_keypad: bool,
    pub bracketed_paste: bool,
    pub focus_reporting: bool,
    pub mouse_mode: MouseMode,
    pub mouse_encoding: MouseEncoding,
    mouse_click: bool,
    mouse_drag: bool,
    mouse_move: bool,
    kitty_keyboard_primary: KittyKeyboardState,
    kitty_keyboard_alt: KittyKeyboardState,
    /// Whether the application asked for `CSI ? 2031 h` color-scheme update
    /// reports whenever the effective theme changes.
    pub color_scheme_updates: bool,
    pub modify_other_keys: u8,
    pub reverse_wraparound: bool,
    pub alternate_scroll: bool,
    pub backarrow_bs: bool,
    pub meta_sends_escape: bool,
    pub alt_sends_escape: bool,
    pub sgr_pixel_mouse: bool,
    saved_private_modes: std::collections::HashMap<u16, bool>,
    sgr_stack: Vec<Pen>,
    unicode_core: bool,
    sixel_scrolling: bool,
    /// OSC 0/2 window title is `title`; OSC 1 sets the icon title.
    pub icon_title: String,
    title_stack: Vec<(String, String)>,
    title_stack_kinds: Vec<u8>,
    pub selection_bg: Option<Rgb>,
    pub selection_fg: Option<Rgb>,
    color_stack: Vec<ColorSnapshot>,
    window_ops: Vec<WindowOp>,
    pub graphics: KittyGraphics,
    pub default_fg: Rgb,
    pub default_bg: Rgb,
    pub cursor_color: Rgb,
    base_palette: [Rgb; 256],
    palette: [Rgb; 256],
    base_fg: Rgb,
    base_bg: Rgb,
    base_cursor: Rgb,
    tab_stops: Vec<bool>,
    last_printed: Option<char>,
    pub light_theme: bool,
    /// OSC 133 markers as absolute lines (scrollback + screen).
    pub prompt_markers: Vec<u64>,
    /// All OSC 133 marks (A prompt, B command, C output, D finished) with
    /// their absolute line and optional exit code (D marks), used for prompt
    /// navigation, gutter status and output selection.
    shell_marks: Vec<ShellMark>,
    pub key_stack: Vec<Vec<u8>>,
    /// DECSLRM mode: horizontal margins live per screen so alt-screen apps
    /// do not inherit primary margins.
    slrm_enabled: bool,
    reverse_video: bool,
    pointer_shape: PointerShape,
}

const DEFAULT_FG: Rgb = [243, 247, 253];
const DEFAULT_BG: Rgb = [21, 28, 36];
const DEFAULT_CURSOR: Rgb = [148, 185, 248];

/// One OSC 133 shell integration marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellMark {
    pub kind: char,
    pub abs_row: u64,
    /// Exit status carried by `D;<exit_code>` (or the legacy `D` form).
    pub exit_code: Option<i32>,
}

mod print;
mod screen;
mod state;
mod util;
use util::*;
