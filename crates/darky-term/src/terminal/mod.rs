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
use crate::grid::{
    reflow_primary, Charset, Line, LineSize, SavedCursor, Screen, Scrollback,
};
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

impl Terminal {
    pub fn new(cols: usize, rows: usize, scrollback_limit: usize) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let pen = Pen::default();
        let palette = default_palette();
        let mut screen = Screen::new(cols, rows, &pen);
        screen.pen.hyperlink = None;
        Self {
            cols,
            rows,
            primary: screen.clone(),
            alt: Screen::new(cols, rows, &pen),
            alt_active: false,
            scrollback: Scrollback::new(scrollback_limit),
            scroll_offset: 0,
            scrolled_lines: 0,
            cell_px: (0, 0),
            screen_px: (0, 0),
            parser: Parser::default(),
            title: String::new(),
            cwd: None,
            hyperlinks: Default::default(),
            hyperlink_ids: Default::default(),
            next_hyperlink: 1,
            current_hyperlink: None,
            responses: Vec::new(),
            clipboard_requests: Vec::new(),
            mime_clipboard_requests: Vec::new(),
            mime_write: None,
            notification_events: Vec::new(),
            osc99_pending: Vec::new(),
            bell_pending: false,
            profile_changes: Vec::new(),
            dirty: true,
            dirty_rows: vec![true; rows],
            palette_generation: next_color_generation(),
            synchronized_output: false,
            auto_wrap: true,
            insert_mode: false,
            newline_mode: false,
            cursor_visible: true,
            cursor_blink: true,
            cursor_shape: CursorShape::Block,
            default_cursor_shape: CursorShape::Block,
            app_cursor_keys: false,
            app_keypad: false,
            bracketed_paste: false,
            focus_reporting: false,
            mouse_mode: MouseMode::Off,
            mouse_encoding: MouseEncoding::X10,
            mouse_click: false,
            mouse_drag: false,
            mouse_move: false,
            kitty_keyboard_primary: KittyKeyboardState::default(),
            kitty_keyboard_alt: KittyKeyboardState::default(),
            color_scheme_updates: false,
            modify_other_keys: 0,
            reverse_wraparound: false,
            alternate_scroll: true,
            backarrow_bs: false,
            meta_sends_escape: true,
            alt_sends_escape: true,
            sgr_pixel_mouse: false,
            saved_private_modes: std::collections::HashMap::new(),
            sgr_stack: Vec::new(),
            unicode_core: false,
            sixel_scrolling: false,
            icon_title: String::new(),
            title_stack: Vec::new(),
            title_stack_kinds: Vec::new(),
            selection_bg: None,
            selection_fg: None,
            color_stack: Vec::new(),
            window_ops: Vec::new(),
            graphics: KittyGraphics::new(),
            default_fg: DEFAULT_FG,
            default_bg: DEFAULT_BG,
            cursor_color: DEFAULT_CURSOR,
            base_palette: palette,
            palette,
            base_fg: DEFAULT_FG,
            base_bg: DEFAULT_BG,
            base_cursor: DEFAULT_CURSOR,
            tab_stops: (0..cols).map(|i| i % 8 == 0).collect(),
            last_printed: None,
            light_theme: false,
            prompt_markers: Vec::new(),
            shell_marks: Vec::new(),
            key_stack: Vec::new(),
            slrm_enabled: false,
            reverse_video: false,
            pointer_shape: PointerShape::Default,
        }
    }

    /// Append bytes to the reply queue, capping total buffered output so
    /// query floods from untrusted output cannot grow memory without bound.
    fn push_response(&mut self, bytes: &[u8]) {
        const MAX_RESPONSES: usize = 64 * 1024;
        let remaining = MAX_RESPONSES.saturating_sub(self.responses.len());
        if remaining > 0 {
            let take = bytes.len().min(remaining);
            self.responses.extend_from_slice(&bytes[..take]);
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        let mut parser = std::mem::take(&mut self.parser);
        parser.advance(self, bytes);
        self.parser = parser;
        if !self.responses.is_empty() || !self.graphics.responses.is_empty() {
            self.dirty = true;
        }
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        if cols == self.cols && rows == self.rows {
            return;
        }
        let primary_pen = self.primary.pen;
        let alt_pen = self.alt.pen;
        let old_rows = self.rows;
        let old_scrolled = self.scrolled_lines;
        let cols_changed = cols != self.cols;
        if cols_changed {
            // Reflow the underlying primary screen even while an alt-screen
            // application (vim/htop/tmux) owns the display, otherwise its
            // wrapped shell lines are truncated on rotation.
            let outcome = reflow_primary(
                &mut self.scrollback,
                &mut self.primary,
                self.scrolled_lines,
                cols,
                rows,
                &primary_pen,
            );
            let new_oldest = outcome
                .scrolled_lines
                .saturating_sub(self.scrollback.len() as u64);
            self.scrolled_lines = outcome.scrolled_lines;
            self.prompt_markers = std::mem::take(&mut self.prompt_markers)
                .into_iter()
                .filter_map(|m| outcome.row_map.get(&m).copied())
                .filter(|&m| m >= new_oldest)
                .collect();
            self.shell_marks = std::mem::take(&mut self.shell_marks)
                .into_iter()
                .filter_map(|mut mark| {
                    outcome.row_map.get(&mark.abs_row).copied().map(|n| {
                        mark.abs_row = n;
                        mark
                    })
                })
                .filter(|mark| mark.abs_row >= new_oldest)
                .collect();
            let delta = self.scrolled_lines as i64 - old_scrolled as i64;
            let placements = std::mem::take(&mut self.graphics.placements);
            for mut placement in placements {
                if placement.alt_screen {
                    // Alt placements store their anchor relative to the
                    // absolute row base; keep them on the same alt row.
                    let shifted = placement.abs_row as i64 + delta;
                    placement.abs_row = shifted.max(0) as u64;
                    self.graphics.placements.push(placement);
                } else if let Some(&mapped) = outcome.row_map.get(&placement.abs_row) {
                    if mapped >= new_oldest {
                        placement.abs_row = mapped;
                        self.graphics.placements.push(placement);
                    }
                }
            }
        } else {
            // Row-only resizes adjust the hidden primary screen too, so
            // leaving the alt screen after a rotation does not lose shell
            // output.
            if rows < old_rows {
                let mut excess = old_rows - rows;
                // Blank lines below the cursor go first.
                while excess > 0
                    && self.primary.lines.len() > self.primary.cursor_y + 1
                    && self.primary.lines.last().is_some_and(line_is_blank)
                {
                    self.primary.lines.pop();
                    excess -= 1;
                }
                // The rest scrolls off the top into the scrollback.
                for _ in 0..excess {
                    if self.primary.lines.len() <= 1 {
                        break;
                    }
                    let line = self.primary.lines.remove(0);
                    self.scrollback.push(line);
                    self.scrolled_lines += 1;
                    self.primary.cursor_y = self.primary.cursor_y.saturating_sub(1);
                }
            } else if rows > old_rows {
                // Pull history back so the prompt stays at the bottom.
                for _ in 0..(rows - old_rows) {
                    let Some(mut line) = self.scrollback.lines.pop_back() else {
                        break;
                    };
                    line.resize(cols, &primary_pen);
                    self.primary.lines.insert(0, line);
                    self.primary.cursor_y += 1;
                    self.scrolled_lines = self.scrolled_lines.saturating_sub(1);
                }
            }
        }
        self.primary.resize(cols, rows, &primary_pen);
        self.alt.resize(cols, rows, &alt_pen);
        if !cols_changed {
            let delta = self.scrolled_lines as i64 - old_scrolled as i64;
            if delta != 0 {
                self.shift_alt_placements(delta);
            }
        }
        self.cols = cols;
        self.rows = rows;
        self.tab_stops = (0..cols).map(|i| i % 8 == 0).collect();
        self.dirty_rows = vec![true; rows];
        self.dirty = true;
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
    }

    pub fn lines(&self) -> &[Line] {
        &self.active_screen().lines
    }

    pub fn alt_active(&self) -> bool {
        self.alt_active
    }

    pub fn scrollback_len(&self) -> usize {
        self.scrollback.len()
    }

    /// Change the history limit live (`0` = unlimited up to the memory budget).
    pub fn set_scrollback_limit(&mut self, limit: usize) {
        self.scrollback.set_limit(limit);
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
    }

    /// All lines with their absolute numbering, oldest first.
    pub fn searchable_lines(&self) -> Vec<(u64, &Line)> {
        if self.alt_active {
            return self
                .alt
                .lines
                .iter()
                .enumerate()
                .map(|(i, line)| (self.scrolled_lines + i as u64, line))
                .collect();
        }
        let oldest = self
            .scrolled_lines
            .saturating_sub(self.scrollback.len() as u64);
        let mut out = Vec::with_capacity(self.scrollback.len() + self.primary.lines.len());
        for (i, line) in self.scrollback.lines.iter().enumerate() {
            out.push((oldest + i as u64, line));
        }
        for (i, line) in self.primary.lines.iter().enumerate() {
            out.push((self.scrolled_lines + i as u64, line));
        }
        out
    }

    /// Shell integration marks ordered by arrival/line.
    pub fn shell_marks(&self) -> &[ShellMark] {
        &self.shell_marks
    }

    /// Convert a viewport row (0 = top of the visible area) to an absolute
    /// history row based on `scrolled_lines` that survives scrollback trimming
    /// and new output.
    pub fn absolute_row(&self, view_row: usize) -> usize {
        let top = self
            .scrolled_lines
            .saturating_sub(self.scroll_offset as u64)
            .min(usize::MAX as u64) as usize;
        top.saturating_add(view_row)
    }

    /// Convert an absolute row back to a viewport row, if it is visible.
    pub fn viewport_row(&self, absolute: usize) -> Option<usize> {
        let top = self
            .scrolled_lines
            .saturating_sub(self.scroll_offset as u64);
        let absolute = absolute as u64;
        absolute
            .checked_sub(top)
            .filter(|row| *row < self.rows as u64)
            .map(|row| row as usize)
    }

    /// Look up a line directly by its absolute history row (scrollback +
    /// active screen), independent of the current scroll offset.
    pub fn absolute_line(&self, absolute: usize) -> Option<&Line> {
        let absolute = absolute as u64;
        if self.alt_active {
            let index = absolute.checked_sub(self.scrolled_lines)?;
            return self.alt.lines.get(index as usize);
        }
        let oldest = self
            .scrolled_lines
            .saturating_sub(self.scrollback.len() as u64);
        if absolute < oldest {
            return None;
        }
        if absolute < self.scrolled_lines {
            let index = absolute.checked_sub(oldest)? as usize;
            return self.scrollback.lines.get(index);
        }
        let index = absolute.checked_sub(self.scrolled_lines)? as usize;
        self.primary.lines.get(index)
    }

    /// Return a line from the combined scrollback + active screen. `row` is
    /// 0-based from the top of the visible viewport.
    pub fn view_line(&self, row: usize, offset: usize) -> Option<&Line> {
        self.view_line_with_generation(row, offset).map(|(_, line)| line)
    }

    /// Like [`Self::view_line`], also returning the line's content generation
    /// so the renderer can reuse shaped text for unchanged rows.
    pub fn view_line_with_generation(
        &self,
        row: usize,
        offset: usize,
    ) -> Option<(u64, &Line)> {
        let line = if self.alt_active {
            self.alt.lines.get(row)?
        } else {
            let history = self.scrollback.len();
            let start = history.saturating_sub(offset);
            let index = start + row;
            if index < history {
                self.scrollback.lines.get(index)?
            } else {
                self.primary.lines.get(index - history)?
            }
        };
        Some((line.generation(), line))
    }

    pub fn max_scroll_offset(&self) -> usize {
        if self.alt_active {
            0
        } else {
            self.scrollback.len()
        }
    }

    pub fn cursor_position(&self) -> (usize, usize) {
        let s = self.active_screen();
        (s.cursor_x, s.cursor_y)
    }

    pub fn cursor(&self) -> (usize, usize) {
        self.cursor_position()
    }

    pub fn cursor_pen(&self) -> Pen {
        let mut p = self.active_screen().pen;
        p.hyperlink = None;
        p
    }

    pub fn active_pen(&self) -> Pen {
        self.active_screen().pen
    }

    pub fn screen_lines(&self) -> &[Line] {
        &self.active_screen().lines
    }

    pub fn is_alt_screen(&self) -> bool {
        self.alt_active
    }

    pub fn kitty_keyboard_flags(&self) -> u8 {
        self.kitty_keyboard().flags
    }

    fn kitty_keyboard(&self) -> &KittyKeyboardState {
        if self.alt_active {
            &self.kitty_keyboard_alt
        } else {
            &self.kitty_keyboard_primary
        }
    }

    fn kitty_keyboard_mut(&mut self) -> &mut KittyKeyboardState {
        if self.alt_active {
            &mut self.kitty_keyboard_alt
        } else {
            &mut self.kitty_keyboard_primary
        }
    }

    fn update_mouse_mode(&mut self) {
        self.mouse_mode = if self.mouse_move {
            MouseMode::Move
        } else if self.mouse_drag {
            MouseMode::Drag
        } else if self.mouse_click {
            MouseMode::Click
        } else {
            MouseMode::Off
        };
    }

    pub fn take_responses(&mut self) -> Vec<u8> {
        let mut out = std::mem::take(&mut self.responses);
        for r in self.graphics.responses.drain(..) {
            out.extend_from_slice(&r);
        }
        out
    }

    pub fn take_clipboard_requests(&mut self) -> Vec<ClipboardRequest> {
        std::mem::take(&mut self.clipboard_requests)
    }

    pub fn take_mime_clipboard_requests(&mut self) -> Vec<MimeClipboardRequest> {
        std::mem::take(&mut self.mime_clipboard_requests)
    }

    pub fn take_notifications(&mut self) -> Vec<Notification> {
        std::mem::take(&mut self.notification_events)
            .into_iter()
            .map(|event| Notification {
                title: event.title,
                body: event.body,
            })
            .collect()
    }

    /// Drain notifications with the Kitty OSC 99 metadata the host needs.
    pub fn take_notification_events(&mut self) -> Vec<NotificationEvent> {
        std::mem::take(&mut self.notification_events)
    }

    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.bell_pending)
    }

    /// Drain Konsole OSC 50 profile/colour-change requests.
    pub fn take_profile_changes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.profile_changes)
    }

    pub fn take_window_ops(&mut self) -> Vec<WindowOp> {
        std::mem::take(&mut self.window_ops)
    }

    /// Current OSC 22 pointer shape requested by the application.
    pub fn pointer_shape(&self) -> PointerShape {
        self.pointer_shape
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
        self.dirty_rows.fill(false);
    }

    pub fn drain_input(&mut self) -> Vec<u8> {
        self.take_responses()
    }

    /// Install the app theme's base colours. User OSC overrides are preserved
    /// only when `reset_overrides` is false.
    pub fn set_theme_colors(
        &mut self,
        fg: Rgb,
        bg: Rgb,
        cursor: Rgb,
        palette16: [Rgb; 16],
        light: bool,
    ) {
        let changed = self.light_theme != light;
        self.base_fg = fg;
        self.base_bg = bg;
        self.base_cursor = cursor;
        self.light_theme = light;
        let (fg, bg) = if self.reverse_video { (bg, fg) } else { (fg, bg) };
        self.default_fg = fg;
        self.default_bg = bg;
        self.cursor_color = cursor;
        self.base_palette = default_palette();
        for (i, rgb) in palette16.into_iter().enumerate() {
            self.base_palette[i] = rgb;
        }
        self.palette = self.base_palette;
        self.touch_colors();
        if changed && self.color_scheme_updates {
            let code = if light { 2 } else { 1 };
            self.push_response(format!("\x1b[?997;{code}n").as_bytes());
        }
    }

    pub fn set_appearance(
        &mut self,
        fg: Rgb,
        bg: Rgb,
        cursor: Rgb,
        palette16: [Rgb; 16],
        light: bool,
    ) {
        self.set_theme_colors(fg, bg, cursor, palette16, light);
    }

    pub fn rgb_for(&self, color: Color) -> Rgb {
        match color {
            Color::Default => self.default_fg,
            Color::Indexed(i) => self.palette[i as usize],
            Color::Rgb(r, g, b) => [r, g, b],
        }
    }

    pub fn bg_rgb_for(&self, color: Color) -> Rgb {
        match color {
            Color::Default => self.default_bg,
            other => self.rgb_for(other),
        }
    }

    pub fn palette_color(&self, index: usize) -> Rgb {
        self.palette[index % 256]
    }

    pub fn theme_default_fg(&self) -> Rgb {
        self.default_fg
    }

    pub fn theme_default_bg(&self) -> Rgb {
        self.default_bg
    }

    pub fn theme_cursor(&self) -> Rgb {
        self.cursor_color
    }

    pub fn theme_light(&self) -> bool {
        self.light_theme
    }

    fn active_screen(&self) -> &Screen {
        if self.alt_active {
            &self.alt
        } else {
            &self.primary
        }
    }

    fn active_screen_mut(&mut self) -> &mut Screen {
        if self.alt_active {
            &mut self.alt
        } else {
            &mut self.primary
        }
    }

    pub fn palette_generation(&self) -> u64 {
        self.palette_generation
    }

    #[inline]
    pub(crate) fn touch_colors(&mut self) {
        self.palette_generation = next_color_generation();
    }

    fn mark_row(&mut self, row: usize) {
        self.dirty = true;
        if row < self.dirty_rows.len() {
            self.dirty_rows[row] = true;
        }
        if let Some(line) = self.active_screen_mut().lines.get_mut(row) {
            line.touch();
        }
    }

    pub(crate) fn mark_rows(&mut self, start: usize, end: usize) {
        let end = end.min(self.dirty_rows.len().saturating_sub(1));
        if start > end {
            return;
        }
        self.dirty = true;
        for row in &mut self.dirty_rows[start..=end] {
            *row = true;
        }
        for line in &mut self.active_screen_mut().lines[start..=end] {
            line.touch();
        }
    }

    pub(crate) fn mark_all_rows(&mut self) {
        self.dirty = true;
        self.dirty_rows.fill(true);
        for line in &mut self.active_screen_mut().lines {
            line.touch();
        }
    }

    /// Mark every visible row dirty without invalidating shaped-text
    /// generations. Used when rows are relocated or only styled (scroll,
    /// alternate-screen switch, palette/reverse-video changes).
    pub(crate) fn mark_all_dirty(&mut self) {
        self.dirty = true;
        self.dirty_rows.fill(true);
    }

    pub fn print_char(&mut self, ch: char) {
        let width = ch.width().unwrap_or(0);
        if width == 0 {
            // Combining marks attach to the previously printed cell.
            if matches!(ch, '\u{200d}' | '\u{fe0f}' | '\u{fe0e}' | '\u{20e3}') {
                self.append_combining(ch);
                return;
            }
            if ch.is_control() {
                return;
            }
            self.append_combining(ch);
            return;
        }
        if self.can_join_previous(ch) && self.join_previous_cluster(ch) {
            return;
        }
        let slot = {
            let s = self.active_screen_mut();
            s.single_shift.take().unwrap_or(s.gl)
        };
        let charset = self.active_screen().charsets[slot.min(3)];
        let ch = translate_charset(charset, ch);
        let width = if self.cols < 2 { 1 } else { width.min(2) };
        if self.wrap_pending(width) {
            self.do_wrap();
        }
        let cols = self.cols;
        let (left_m, right_m) = self.horizontal_margins();
        let x = self.active_screen().cursor_x;
        if x < left_m || x >= right_m {
            let screen = self.active_screen_mut();
            screen.cursor_x = if x < left_m {
                left_m
            } else {
                right_m.saturating_sub(1)
            };
        }
        let mut width = width;
        if width == 2 && right_m.saturating_sub(left_m) < 2 {
            // A double-width glyph cannot fit in a 1-column DECSLRM region.
            width = 1;
        }
        let x = self.active_screen().cursor_x;
        if width == 2 && x + 2 > right_m {
            if self.auto_wrap {
                self.do_wrap();
            } else {
                let screen = self.active_screen_mut();
                screen.cursor_x = right_m.saturating_sub(2).max(left_m);
            }
        }
        let x = self.active_screen().cursor_x;
        if width == 2 && x + 2 > right_m {
            width = 1;
        }
        let y = self.active_screen().cursor_y;
        if self.insert_mode {
            self.insert_blanks_at(x, width);
        }
        let pen = self.active_screen().pen;
        let auto_wrap = self.auto_wrap;
        {
            let screen = self.active_screen_mut();
            let line = &mut screen.lines[y];
            if x < cols {
                let mut cell = Cell::from_pen(&pen);
                cell.ch = ch;
                cell.width = width as u8;
                line.cells[x] = cell;
            }
            if width == 2 && x + 1 < cols {
                let mut spacer = Cell::from_pen(&pen);
                spacer.ch = ' ';
                spacer.width = 0;
                line.cells[x + 1] = spacer;
            }
            // If we overwrote half of an existing wide cell, clean its other half.
            if x > 0 && line.cells[x - 1].width == 2 {
                line.cells[x - 1] = Cell::blank(&pen);
            }
            if x + width < cols
                && line
                    .cells
                    .get(x + width)
                    .map(|c| c.is_spacer())
                    .unwrap_or(false)
            {
                line.cells[x + width] = Cell::blank(&pen);
            }
            screen.cursor_x += width;
            if screen.cursor_x >= right_m {
                screen.cursor_x = right_m.saturating_sub(1).min(cols.saturating_sub(1));
                screen.wrap_next = auto_wrap;
            }
            line.wrapped = false;
        }
        self.last_printed = Some(ch);
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
        self.mark_row(y);
    }

    fn previous_cell_target(&self) -> Option<(usize, usize)> {
        let s = self.active_screen();
        if !s.wrap_next && s.cursor_x == 0 {
            // No cell has been printed to the left on this row.
            return None;
        }
        let y = s.cursor_y;
        let candidate = if s.wrap_next {
            s.cursor_x.min(self.cols.saturating_sub(1))
        } else {
            s.cursor_x.saturating_sub(1)
        };
        let cell = s.lines.get(y)?.cells.get(candidate)?;
        let x = if cell.is_spacer() && candidate > 0 {
            candidate - 1
        } else {
            candidate
        };
        let cell = s.lines.get(y)?.cells.get(x)?;
        (cell.width != 0).then_some((x, y))
    }

    fn can_join_previous(&self, ch: char) -> bool {
        if !self.unicode_core {
            return false;
        }
        let Some((x, y)) = self.previous_cell_target() else {
            return false;
        };
        let Some(cell) = self
            .active_screen()
            .lines
            .get(y)
            .and_then(|line| line.cells.get(x))
        else {
            return false;
        };
        if cell.ch == ' ' && cell.extra.is_none() {
            return false;
        }
        if is_skin_tone_modifier(ch) {
            return true;
        }
        if cell
            .extra
            .as_deref()
            .is_some_and(|extra| extra.ends_with('\u{200d}'))
        {
            // A zero-width joiner joins the next base symbol into the cluster.
            return true;
        }
        is_regional_indicator(ch)
            && is_regional_indicator(cell.ch)
            && cell.extra.is_none()
    }

    fn join_previous_cluster(&mut self, ch: char) -> bool {
        let Some((x, y)) = self.previous_cell_target() else {
            return false;
        };
        self.append_to_cell(x, y, ch, true);
        true
    }

    fn append_to_cell(&mut self, x: usize, y: usize, ch: char, adjust_width: bool) {
        let cols = self.cols;
        let (left_m, right_m) = self.horizontal_margins();
        let auto_wrap = self.auto_wrap;
        let pen = self.active_screen().pen;
        let old_width = match self
            .active_screen()
            .lines
            .get(y)
            .and_then(|line| line.cells.get(x))
        {
            Some(cell) if cell.width != 0 => cell.width as usize,
            _ => return,
        };
        let new_width = if adjust_width {
            let mut combined = self.active_screen().lines[y].cells[x].text();
            combined.push(ch);
            let desired = combined.width().clamp(1, 2);
            if desired == 2 && old_width == 1 {
                if x + 2 <= right_m && x + 1 < cols {
                    2
                } else {
                    1
                }
            } else if desired == 1 && old_width == 2 {
                1
            } else {
                old_width
            }
        } else {
            old_width
        };
        {
            let screen = self.active_screen_mut();
            let Some(line) = screen.lines.get_mut(y) else {
                return;
            };
            let Some(cell) = line.cells.get_mut(x) else {
                return;
            };
            cell.append_extra(ch);
            if new_width != old_width {
                cell.width = new_width as u8;
            }
            if new_width != old_width {
                if new_width == 2 {
                    if let Some(next) = line.cells.get_mut(x + 1) {
                        let mut spacer = Cell::from_pen(&pen);
                        spacer.ch = ' ';
                        spacer.width = 0;
                        *next = spacer;
                    }
                } else if line
                    .cells
                    .get(x + 1)
                    .is_some_and(Cell::is_spacer)
                {
                    line.cells[x + 1] = Cell::blank(&pen);
                }
                let next_x = x + new_width;
                if next_x >= right_m {
                    screen.cursor_x = right_m
                        .saturating_sub(1)
                        .min(cols.saturating_sub(1))
                        .max(left_m);
                    screen.wrap_next = auto_wrap;
                } else {
                    screen.cursor_x = next_x;
                    screen.wrap_next = false;
                }
            }
        }
        self.mark_row(y);
    }

    fn append_combining(&mut self, ch: char) {
        let Some((target_x, y)) = self.previous_cell_target() else {
            return;
        };
        self.append_to_cell(target_x, y, ch, self.unicode_core);
    }

    fn wrap_pending(&self, _width: usize) -> bool {
        self.active_screen().wrap_next
    }

    fn do_wrap(&mut self) {
        let y = self.active_screen().cursor_y;
        let left = self.horizontal_margins().0;
        {
            let screen = self.active_screen_mut();
            screen.wrap_next = false;
            screen.cursor_x = left;
            if let Some(line) = screen.lines.get_mut(y) {
                line.wrapped = true;
                line.touch();
            }
        }
        self.line_feed_index();
        let y = self.active_screen().cursor_y;
        self.mark_row(y);
    }

    fn insert_blanks_at(&mut self, x: usize, count: usize) {
        let cols = self.cols;
        let (left, right) = self.horizontal_margins();
        let right = right.min(cols);
        let left = left.min(right);
        let y = self.active_screen().cursor_y;
        let pen = self.erase_pen();
        let screen = self.active_screen_mut();
        let line = &mut screen.lines[y];
        if x < left || x >= right {
            return;
        }
        let count = count.min(right - x);
        line.cells.truncate(cols);
        let tail: Vec<Cell> = line.cells[x..right - count].to_vec();
        for (i, cell) in tail.into_iter().enumerate() {
            line.cells[x + count + i] = cell;
        }
        for cell in &mut line.cells[x..x + count] {
            *cell = Cell::blank(&pen);
        }
        normalize_wide(line, &pen);
        line.touch();
    }

    fn line_feed_index(&mut self) {
        let y = self.active_screen().cursor_y;
        let bottom = self.active_screen().scroll_bottom.min(self.rows - 1);
        let top = self.active_screen().scroll_top.min(bottom);
        if y == bottom {
            self.scroll_up(1);
        } else if y + 1 < self.rows {
            self.active_screen_mut().cursor_y = y + 1;
        } else {
            let s = self.active_screen_mut();
            s.cursor_y = bottom;
        }
        let _ = top;
    }

    fn reverse_index(&mut self) {
        let y = self.active_screen().cursor_y;
        let top = self.active_screen().scroll_top;
        if y == top {
            self.scroll_down(1);
        } else if y > 0 {
            self.active_screen_mut().cursor_y = y - 1;
        }
    }

    /// Keep alt-screen image anchors tied to their rows when the absolute
    /// scrollback base (`scrolled_lines`) moves.
    fn shift_alt_placements(&mut self, delta: i64) {
        if delta == 0 {
            return;
        }
        for placement in &mut self.graphics.placements {
            if placement.alt_screen {
                let shifted = placement.abs_row as i64 + delta;
                placement.abs_row = shifted.max(0) as u64;
            }
        }
    }

    /// Move alt-screen image anchors with a scroll inside `top..=bottom`.
    fn scroll_alt_placements(&mut self, top: usize, bottom: usize, count: usize, up: bool) {
        if count == 0 || top > bottom {
            return;
        }
        let height = bottom - top + 1;
        let count = count.min(height) as u64;
        let base = self.scrolled_lines;
        let top_abs = base.saturating_add(top as u64);
        let bottom_abs = base.saturating_add(bottom as u64);
        self.graphics.placements.retain_mut(|placement| {
            if !placement.alt_screen
                || placement.abs_row < top_abs
                || placement.abs_row > bottom_abs
            {
                return true;
            }
            if up {
                if placement.abs_row < top_abs.saturating_add(count) {
                    return false;
                }
                placement.abs_row -= count;
                true
            } else {
                let shifted = placement.abs_row.saturating_add(count);
                if shifted > bottom_abs {
                    return false;
                }
                placement.abs_row = shifted;
                true
            }
        });
    }

    fn scroll_up(&mut self, count: usize) {
        let rows = self.rows;
        let cols = self.cols;
        let alt = self.alt_active;
        let old_scrolled = self.scrolled_lines;
        let top = self.active_screen().scroll_top.min(rows - 1);
        let bottom = self.active_screen().scroll_bottom.min(rows - 1).max(top);
        let count = count.min(bottom - top + 1);
        if count == 0 {
            return;
        }
        let (left, right) = self.horizontal_margins();
        let pen = self.erase_pen();
        if alt {
            scroll_region_up(&mut self.alt.lines, top, bottom, count, &pen, left, right);
            self.scroll_alt_placements(top, bottom, count, true);
        } else {
            for _ in 0..count {
                if top == 0
                    && bottom + 1 == rows
                    && left == 0
                    && right == cols
                    && !self.primary.lines.is_empty()
                {
                    // Full-width scroll at the top: move the line into history
                    // and append a blank row at the bottom.
                    let line = self.primary.lines.remove(0);
                    self.scrollback.push(line);
                    self.scrolled_lines += 1;
                    let cols = self.cols;
                    self.primary.lines.insert(bottom, Line::new(cols, &pen));
                } else {
                    scroll_region_up(&mut self.primary.lines, top, bottom, 1, &pen, left, right);
                }
            }
            let delta = self.scrolled_lines as i64 - old_scrolled as i64;
            if delta != 0 {
                self.shift_alt_placements(delta);
            }
        }
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
        self.mark_all_dirty();
    }

    fn scroll_down(&mut self, count: usize) {
        let rows = self.rows;
        let alt = self.alt_active;
        let top = self.active_screen().scroll_top.min(rows - 1);
        let bottom = self.active_screen().scroll_bottom.min(rows - 1).max(top);
        let count = count.min(bottom - top + 1);
        if count == 0 {
            return;
        }
        let (left, right) = self.horizontal_margins();
        let pen = self.erase_pen();
        if alt {
            scroll_region_down(&mut self.alt.lines, top, bottom, count, &pen, left, right);
            self.scroll_alt_placements(top, bottom, count, false);
        } else {
            for _ in 0..count {
                scroll_region_down(&mut self.primary.lines, top, bottom, 1, &pen, left, right);
            }
        }
        self.mark_all_dirty();
    }

    pub(crate) fn execute_byte(&mut self, byte: u8) {
        match byte {
            0x07 => self.bell_pending = true,
            0x08 => {
                let (left, right) = self.horizontal_margins();
                let reverse = self.reverse_wraparound;
                let y = self.active_screen().cursor_y;
                let s = self.active_screen_mut();
                s.wrap_next = false;
                if s.cursor_x > left {
                    s.cursor_x -= 1;
                } else if reverse
                    && s.cursor_x == left
                    && y > 0
                    && s.lines.get(y - 1).is_some_and(|line| line.wrapped)
                {
                    s.cursor_y = y - 1;
                    s.cursor_x = right.saturating_sub(1);
                }
            }
            0x09 => self.tab_forward(1),
            0x0a..=0x0c => {
                if self.newline_mode {
                    let left = self.horizontal_margins().0;
                    self.active_screen_mut().cursor_x = left;
                }
                self.line_feed_index();
                let y = self.active_screen().cursor_y;
                self.mark_row(y);
            }
            0x0d => {
                let left = self.horizontal_margins().0;
                let s = self.active_screen_mut();
                s.cursor_x = left;
                s.wrap_next = false;
            }
            0x0e => {
                // SO: shift out to G1.
                self.active_screen_mut().gl = 1;
            }
            0x0f => {
                // SI: shift in to G0.
                self.active_screen_mut().gl = 0;
            }
            0x18 | 0x1a => {}
            _ => {}
        }
    }

    fn tab_forward(&mut self, count: usize) {
        let cols = self.cols;
        let mut x = self.active_screen().cursor_x;
        for _ in 0..count {
            let mut next = cols.saturating_sub(1);
            for i in (x + 1)..cols {
                if self.tab_stops.get(i).copied().unwrap_or(false) {
                    next = i;
                    break;
                }
            }
            if next == x && x >= cols.saturating_sub(1) {
                break;
            }
            x = next;
        }
        let s = self.active_screen_mut();
        s.cursor_x = x;
        s.wrap_next = false;
    }

    fn tab_backward(&mut self, count: usize) {
        let mut x = self.active_screen().cursor_x;
        for _ in 0..count {
            let mut prev = 0;
            for i in (0..x).rev() {
                if self.tab_stops.get(i).copied().unwrap_or(false) {
                    prev = i;
                    break;
                }
            }
            if prev == x {
                break;
            }
            x = prev;
        }
        let s = self.active_screen_mut();
        s.cursor_x = x;
        s.wrap_next = false;
    }

    fn set_cursor(&mut self, x: usize, y: usize) {
        let cols = self.cols;
        let rows = self.rows;
        let origin = self.active_screen().origin_mode;
        let top = self.active_screen().scroll_top;
        let bottom = self.active_screen().scroll_bottom.min(rows - 1);
        let (mut x, mut y) = (x.min(cols - 1), y.min(rows - 1));
        let (left_m, right_m) = self.horizontal_margins();
        if self.slrm_enabled {
            if origin {
                x = x.saturating_add(left_m).min(right_m.saturating_sub(1));
            } else {
                x = x.clamp(left_m, right_m.saturating_sub(1));
            }
        }
        if origin {
            y = (y + top).min(bottom);
        }
        if y < top || y > bottom {
            y = if origin { top } else { y.min(rows - 1) };
        }
        let s = self.active_screen_mut();
        s.cursor_x = x;
        s.cursor_y = y;
        s.wrap_next = false;
        let _ = &mut x;
    }

    /// Place the cursor using physical screen coordinates, without applying
    /// DECOM origin-mode translation a second time. Used by graphics cursor
    /// advancement, which already computes physical rows.
    fn set_cursor_physical(&mut self, x: usize, y: usize) {
        let cols = self.cols;
        let rows = self.rows;
        let (left_m, right_m) = self.horizontal_margins();
        let nx = if self.slrm_enabled {
            x.clamp(left_m, right_m.saturating_sub(1))
        } else {
            x.min(cols - 1)
        };
        let ny = y.min(rows - 1);
        let s = self.active_screen_mut();
        s.cursor_x = nx;
        s.cursor_y = ny;
        s.wrap_next = false;
    }

    fn move_cursor_rel(&mut self, dx: i32, dy: i32) {
        let (x, y) = self.cursor_position();
        let cols = self.cols;
        let rows = self.rows;
        let top = self.active_screen().scroll_top;
        let bottom = self.active_screen().scroll_bottom.min(rows - 1);
        let (left_m, right_m) = self.horizontal_margins();
        let nx = if self.slrm_enabled {
            (x as i32 + dx).clamp(left_m as i32, right_m.saturating_sub(1) as i32) as usize
        } else {
            (x as i32 + dx).clamp(0, cols.saturating_sub(1) as i32) as usize
        };
        let ny = if dy == 0 {
            y
        } else {
            let raw = (y as i32 + dy).clamp(0, rows.saturating_sub(1) as i32) as usize;
            if dy < 0 {
                if y >= top { raw.max(top) } else { 0 }
            } else if y <= bottom {
                raw.min(bottom)
            } else {
                rows.saturating_sub(1)
            }
        };
        let s = self.active_screen_mut();
        s.cursor_x = nx;
        s.cursor_y = ny;
        s.wrap_next = false;
    }

    fn save_cursor(&mut self) {
        let s = self.active_screen_mut();
        s.saved_cursor = Some(SavedCursor {
            x: s.cursor_x,
            y: s.cursor_y,
            pen: s.pen,
            wrap_next: s.wrap_next,
            origin_mode: s.origin_mode,
            charsets: s.charsets,
            gl: s.gl,
            single_shift: s.single_shift,
        });
    }

    fn restore_cursor(&mut self) {
        let saved = self.active_screen().saved_cursor.clone();
        let cols = self.cols;
        let rows = self.rows;
        let s = self.active_screen_mut();
        if let Some(saved) = saved {
            s.cursor_x = saved.x.min(cols - 1);
            s.cursor_y = saved.y.min(rows - 1);
            s.pen = saved.pen;
            s.wrap_next = saved.wrap_next;
            s.origin_mode = saved.origin_mode;
            s.charsets = saved.charsets;
            s.gl = saved.gl;
            s.single_shift = saved.single_shift;
        } else {
            s.cursor_x = 0;
            s.cursor_y = 0;
            s.pen = Pen::default();
            s.wrap_next = false;
        }
    }

    /// Active horizontal margins as `(left, right)` with right exclusive.
    fn horizontal_margins(&self) -> (usize, usize) {
        let screen = self.active_screen();
        if self.slrm_enabled
            && screen.left_margin < screen.right_margin
            && screen.right_margin <= self.cols
        {
            (screen.left_margin, screen.right_margin)
        } else {
            (0, self.cols)
        }
    }

    /// Pen used to fill erased cells: only the background colour survives (BCE).
    fn erase_pen(&self) -> Pen {
        Pen {
            bg: self.active_screen().pen.bg,
            ..Pen::default()
        }
    }

    fn erase_cells(&mut self, y: usize, start: usize, end_exclusive: usize) {
        self.erase_cells_selective(y, start, end_exclusive, false);
    }

    fn erase_cells_selective(
        &mut self,
        y: usize,
        start: usize,
        end_exclusive: usize,
        selective: bool,
    ) {
        if y >= self.rows {
            return;
        }
        let cols = self.cols;
        let start = start.min(cols);
        let end = end_exclusive.min(cols);
        if start >= end {
            self.mark_row(y);
            return;
        }
        let pen = self.erase_pen();
        let screen = self.active_screen_mut();
        if let Some(line) = screen.lines.get_mut(y) {
            let full_line = start == 0 && end == cols;
            if selective {
                let len = line.cells.len();
                let mut kept_protected = false;
                for i in start..end {
                    if line.cells[i].attrs.protected {
                        kept_protected = true;
                        continue;
                    }
                    if line.cells[i].is_spacer()
                        && i > 0
                        && line.cells[i - 1].attrs.protected
                    {
                        kept_protected = true;
                        continue;
                    }
                    if line.cells[i].width == 2
                        && i + 1 < len
                        && line.cells[i + 1].attrs.protected
                    {
                        kept_protected = true;
                        continue;
                    }
                    line.cells[i] = Cell::blank(&pen);
                }
                if full_line && !kept_protected {
                    line.wrapped = false;
                    line.size_attr = LineSize::Normal;
                }
            } else {
                for cell in &mut line.cells[start..end] {
                    *cell = Cell::blank(&pen);
                }
                normalize_wide(line, &pen);
                if full_line {
                    line.wrapped = false;
                    line.size_attr = LineSize::Normal;
                }
            }
        }
        self.mark_row(y);
    }

    fn erase_display(&mut self, mode: u16) {
        self.erase_display_selective(mode, false);
    }

    fn erase_display_selective(&mut self, mode: u16, selective: bool) {
        let (x, y) = self.cursor_position();
        let cols = self.cols;
        let rows = self.rows;
        match mode {
            0 => {
                self.erase_cells_selective(y, x, cols, selective);
                for row in (y + 1)..rows {
                    self.erase_cells_selective(row, 0, cols, selective);
                }
            }
            1 => {
                for row in 0..y {
                    self.erase_cells_selective(row, 0, cols, selective);
                }
                self.erase_cells_selective(y, 0, x + 1, selective);
            }
            2 => {
                for row in 0..rows {
                    self.erase_cells_selective(row, 0, cols, selective);
                }
                if self.alt_active {
                    self.graphics
                        .placements
                        .retain(|p| !p.alt_screen);
                } else {
                    self.graphics
                        .placements
                        .retain(|p| p.alt_screen || p.abs_row < self.scrolled_lines);
                    // The visible grid is erased: drop prompt/command marks
                    // pinned to those rows so the gutter and prompt-jump
                    // targets do not outlive the text they described. Marks
                    // in scrollback stay valid.
                    self.prompt_markers.retain(|&m| m < self.scrolled_lines);
                    self.shell_marks
                        .retain(|mark| mark.abs_row < self.scrolled_lines);
                }
            }
            3 => {
                // ED 3 erases saved scrollback only; the visible screen (and
                // images pinned to it) stays. Rebase absolute line numbers so
                // the screen starts at zero again.
                let removed = self.scrolled_lines;
                self.graphics
                    .placements
                    .retain(|p| p.alt_screen || p.abs_row >= removed);
                for placement in &mut self.graphics.placements {
                    placement.abs_row = placement.abs_row.saturating_sub(removed);
                }
                self.prompt_markers.retain(|&m| m >= removed);
                for marker in &mut self.prompt_markers {
                    *marker -= removed;
                }
                self.shell_marks.retain(|mark| mark.abs_row >= removed);
                for mark in &mut self.shell_marks {
                    mark.abs_row -= removed;
                }
                self.scrollback.lines.clear();
                self.scrolled_lines = 0;
                self.scroll_offset = 0;
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn erase_line(&mut self, mode: u16) {
        self.erase_line_selective(mode, false);
    }

    fn erase_line_selective(&mut self, mode: u16, selective: bool) {
        let (x, y) = self.cursor_position();
        let (left, right) = self.horizontal_margins();
        match mode {
            0 => self.erase_cells_selective(y, x.max(left), right, selective),
            1 => self.erase_cells_selective(y, left, (x + 1).min(right), selective),
            2 => self.erase_cells_selective(y, left, right, selective),
            _ => {}
        }
    }

    fn enter_alt_screen(&mut self, save_cursor: bool, clear: bool) {
        let cols = self.cols;
        if !self.alt_active {
            if save_cursor {
                self.save_cursor();
            }
            self.alt_active = true;
            // Horizontal margins belong to each screen; alt apps start full-width.
            self.alt.left_margin = 0;
            self.alt.right_margin = cols;
            let pen = Pen::default();
            if clear {
                for line in &mut self.alt.lines {
                    line.clear(&pen);
                }
                self.alt.cursor_x = 0;
                self.alt.cursor_y = 0;
                self.graphics.placements.retain(|p| !p.alt_screen);
                self.alt.scroll_top = 0;
                self.alt.scroll_bottom = self.rows - 1;
                self.alt.wrap_next = false;
                self.alt.pen = pen;
            }
        } else if clear {
            let pen = self.active_screen().pen;
            for line in &mut self.alt.lines {
                line.clear(&pen);
            }
            self.alt.cursor_x = 0;
            self.alt.cursor_y = 0;
            self.alt.scroll_top = 0;
            self.alt.scroll_bottom = self.rows - 1;
            self.alt.left_margin = 0;
            self.alt.right_margin = cols;
        }
        self.mark_all_dirty();
    }

    fn leave_alt_screen(&mut self, restore_cursor: bool) {
        if self.alt_active {
            self.alt_active = false;
            if restore_cursor {
                self.restore_cursor();
            }
            self.scroll_offset = 0;
            self.mark_all_dirty();
        }
    }

    fn decaln(&mut self) {
        let cols = self.cols;
        let rows = self.rows;
        let pen = Pen::default();
        self.slrm_enabled = false;
        self.scroll_offset_clear();
        let screen = self.active_screen_mut();
        screen.scroll_top = 0;
        screen.scroll_bottom = rows.saturating_sub(1);
        screen.left_margin = 0;
        screen.right_margin = cols;
        screen.origin_mode = false;
        screen.cursor_x = 0;
        screen.cursor_y = 0;
        screen.wrap_next = false;
        for line in &mut screen.lines {
            for cell in &mut line.cells {
                *cell = Cell::blank(&pen);
                cell.ch = 'E';
            }
            line.wrapped = false;
            line.size_attr = LineSize::Normal;
        }
        self.last_printed = None;
        self.mark_all_rows();
    }

    fn decbi(&mut self) {
        let (left, right) = self.horizontal_margins();
        let (x, y) = self.cursor_position();
        if x > left {
            self.active_screen_mut().cursor_x -= 1;
            self.active_screen_mut().wrap_next = false;
            return;
        }
        let top = self.active_screen().scroll_top.min(self.rows - 1);
        let bottom = self
            .active_screen()
            .scroll_bottom
            .min(self.rows - 1)
            .max(top);
        let pen = self.erase_pen();
        {
            let screen = self.active_screen_mut();
            for row in top..=bottom {
                if let Some(line) = screen.lines.get_mut(row) {
                    shift_line_right(line, left, right, &pen);
                }
            }
            screen.wrap_next = false;
        }
        let _ = y;
        for row in top..=bottom {
            self.mark_row(row);
        }
    }

    fn decfi(&mut self) {
        let (left, right) = self.horizontal_margins();
        let (x, _) = self.cursor_position();
        if x + 1 < right {
            let max_x = self.cols.saturating_sub(1);
            let s = self.active_screen_mut();
            s.cursor_x = (x + 1).min(max_x);
            s.wrap_next = false;
            return;
        }
        let top = self.active_screen().scroll_top.min(self.rows - 1);
        let bottom = self
            .active_screen()
            .scroll_bottom
            .min(self.rows - 1)
            .max(top);
        let pen = self.erase_pen();
        {
            let screen = self.active_screen_mut();
            for row in top..=bottom {
                if let Some(line) = screen.lines.get_mut(row) {
                    shift_line_left(line, left, right, &pen);
                }
            }
            screen.wrap_next = false;
        }
        for row in top..=bottom {
            self.mark_row(row);
        }
    }

    fn reset(&mut self) {
        let cols = self.cols;
        let rows = self.rows;
        let pen = Pen::default();
        self.primary = Screen::new(cols, rows, &pen);
        self.alt = Screen::new(cols, rows, &pen);
        self.tab_stops = (0..cols).map(|i| i % 8 == 0).collect();
        self.synchronized_output = false;
        self.last_printed = None;
        self.alt_active = false;
        self.scroll_offset_clear();
        self.auto_wrap = true;
        self.insert_mode = false;
        self.newline_mode = false;
        self.cursor_visible = true;
        self.cursor_blink = true;
        self.cursor_shape = self.default_cursor_shape;
        self.app_cursor_keys = false;
        self.app_keypad = false;
        self.bracketed_paste = false;
        self.focus_reporting = false;
        self.mouse_mode = MouseMode::Off;
        self.mouse_encoding = MouseEncoding::X10;
        self.mouse_click = false;
        self.mouse_drag = false;
        self.mouse_move = false;
        self.kitty_keyboard_primary = KittyKeyboardState::default();
        self.kitty_keyboard_alt = KittyKeyboardState::default();
        self.color_scheme_updates = false;
        self.modify_other_keys = 0;
        self.reverse_wraparound = false;
        self.alternate_scroll = true;
        self.backarrow_bs = false;
        self.meta_sends_escape = true;
        self.alt_sends_escape = true;
        self.sgr_pixel_mouse = false;
        self.saved_private_modes.clear();
        self.sgr_stack.clear();
        self.unicode_core = false;
        self.sixel_scrolling = false;
        self.title_stack.clear();
        self.title_stack_kinds.clear();
        self.selection_bg = None;
        self.selection_fg = None;
        self.color_stack.clear();
        self.window_ops.clear();
        self.slrm_enabled = false;
        self.reverse_video = false;
        self.graphics.clear();
        self.hyperlinks.clear();
        self.hyperlink_ids.clear();
        self.prompt_markers.clear();
        self.shell_marks.clear();
        self.current_hyperlink = None;
        self.default_fg = self.base_fg;
        self.default_bg = self.base_bg;
        self.cursor_color = self.base_cursor;
        self.palette = self.base_palette;
        self.dirty = true;
        self.dirty_rows = vec![true; rows];
        self.touch_colors();
    }

    fn scroll_offset_clear(&mut self) {
        self.scroll_offset = 0;
    }

    fn soft_reset(&mut self) {
        self.auto_wrap = true;
        self.insert_mode = false;
        self.app_cursor_keys = false;
        self.app_keypad = false;
        self.cursor_visible = true;
        self.cursor_shape = self.default_cursor_shape;
        if self.alt_active {
            self.kitty_keyboard_alt = KittyKeyboardState::default();
        } else {
            self.kitty_keyboard_primary = KittyKeyboardState::default();
        }
        self.mouse_mode = MouseMode::Off;
        self.mouse_click = false;
        self.mouse_drag = false;
        self.mouse_move = false;
        self.bracketed_paste = false;
        self.focus_reporting = false;
        self.synchronized_output = false;
        self.modify_other_keys = 0;
        self.reverse_wraparound = false;
        self.alternate_scroll = true;
        self.backarrow_bs = false;
        self.meta_sends_escape = true;
        self.alt_sends_escape = true;
        self.sgr_pixel_mouse = false;
        self.saved_private_modes.clear();
        self.sgr_stack.clear();
        self.last_printed = None;
        let pen = Pen::default();
        self.primary.pen = pen;
        self.alt.pen = pen;
        self.primary.origin_mode = false;
        self.primary.charsets = [Charset::Ascii; 4];
        self.primary.gl = 0;
        self.primary.single_shift = None;
        self.alt.origin_mode = false;
        self.alt.charsets = [Charset::Ascii; 4];
        self.alt.gl = 0;
        self.alt.single_shift = None;
        self.active_screen_mut().scroll_top = 0;
        self.active_screen_mut().scroll_bottom = self.rows - 1;
        self.active_screen_mut().saved_cursor = None;
        self.slrm_enabled = false;
        let cols = self.cols;
        let screen = self.active_screen_mut();
        screen.left_margin = 0;
        screen.right_margin = cols;
    }

    pub(crate) fn esc_dispatch(&mut self, intermediates: &[u8], final_byte: u8) {
        if let Some(&inter) = intermediates.first() {
            match (inter, final_byte) {
                (b'(', b'0') => self.active_screen_mut().charsets[0] = Charset::DecSpecial,
                (b'(', b'A') => self.active_screen_mut().charsets[0] = Charset::Uk,
                (b'(', b'B') | (b'(', b'U') => {
                    self.active_screen_mut().charsets[0] = Charset::Ascii
                }
                (b')', b'0') => self.active_screen_mut().charsets[1] = Charset::DecSpecial,
                (b')', b'A') => self.active_screen_mut().charsets[1] = Charset::Uk,
                (b')', b'B') | (b')', b'U') => {
                    self.active_screen_mut().charsets[1] = Charset::Ascii
                }
                (b'*', b'0') => self.active_screen_mut().charsets[2] = Charset::DecSpecial,
                (b'*', b'A') => self.active_screen_mut().charsets[2] = Charset::Uk,
                (b'*', b'B') | (b'*', b'U') => {
                    self.active_screen_mut().charsets[2] = Charset::Ascii
                }
                (b'+', b'0') => self.active_screen_mut().charsets[3] = Charset::DecSpecial,
                (b'+', b'A') => self.active_screen_mut().charsets[3] = Charset::Uk,
                (b'+', b'B') | (b'+', b'U') => {
                    self.active_screen_mut().charsets[3] = Charset::Ascii
                }
                (b'#', b'3') => {
                    let y = self.active_screen().cursor_y;
                    if let Some(line) = self.active_screen_mut().lines.get_mut(y) {
                        line.size_attr = LineSize::DoubleHeightTop;
                    }
                    self.mark_row(y);
                }
                (b'#', b'4') => {
                    let y = self.active_screen().cursor_y;
                    if let Some(line) = self.active_screen_mut().lines.get_mut(y) {
                        line.size_attr = LineSize::DoubleHeightBottom;
                    }
                    self.mark_row(y);
                }
                (b'#', b'5') => {
                    let y = self.active_screen().cursor_y;
                    if let Some(line) = self.active_screen_mut().lines.get_mut(y) {
                        line.size_attr = LineSize::DoubleWidth;
                    }
                    self.mark_row(y);
                }
                (b'#', b'6') => {
                    let y = self.active_screen().cursor_y;
                    if let Some(line) = self.active_screen_mut().lines.get_mut(y) {
                        line.size_attr = LineSize::Normal;
                    }
                    self.mark_row(y);
                }
                (b'#', b'8') => self.decaln(),
                _ => {}
            }
            return;
        }
        match final_byte {
            b'6' => self.decbi(),
            b'9' => self.decfi(),
            b'n' => {
                // LS2: locking shift to G2.
                self.active_screen_mut().gl = 2;
            }
            b'o' => {
                // LS3: locking shift to G3.
                self.active_screen_mut().gl = 3;
            }
            b'N' => {
                // SS2: single shift to G2 for the next graphic character.
                self.active_screen_mut().single_shift = Some(2);
            }
            b'O' => {
                // SS3: single shift to G3 for the next graphic character.
                self.active_screen_mut().single_shift = Some(3);
            }
            b'7' => self.save_cursor(),
            b'8' => self.restore_cursor(),
            b'D' => {
                self.line_feed_index();
                let y = self.active_screen().cursor_y;
                self.mark_row(y);
            }
            b'E' => {
                let left = self.horizontal_margins().0;
                let s = self.active_screen_mut();
                s.cursor_x = left;
                self.line_feed_index();
                let y = self.active_screen().cursor_y;
                self.mark_row(y);
            }
            b'H' => {
                let x = self.active_screen().cursor_x;
                if x < self.tab_stops.len() {
                    self.tab_stops[x] = true;
                }
            }
            b'M' => {
                self.reverse_index();
                let y = self.active_screen().cursor_y;
                self.mark_row(y);
            }
            b'c' => self.reset(),
            b'=' => self.app_keypad = true,
            b'>' => self.app_keypad = false,
            b'Z' => {
                self.push_response(b"\x1b[?62;c");
            }
            _ => {}
        }
    }




























}





fn translate_charset(charset: Charset, ch: char) -> char {
    match charset {
        Charset::DecSpecial => match ch {
            '`' => '◆',
            'a' => '▒',
            'b' => '␉',
            'c' => '␌',
            'd' => '␍',
            'e' => '␊',
            'f' => '°',
            'g' => '±',
            'h' => '␤',
            'i' => '␋',
            'j' => '┘',
            'k' => '┐',
            'l' => '┌',
            'm' => '└',
            'n' => '┼',
            'o' => '⎺',
            'p' => '⎻',
            'q' => '─',
            'r' => '⎼',
            's' => '⎽',
            't' => '├',
            'u' => '┤',
            'v' => '┴',
            'w' => '┬',
            'x' => '│',
            'y' => '≤',
            'z' => '≥',
            '{' => 'π',
            '|' => '≠',
            '}' => '£',
            '~' => '·',
            other => other,
        },
        Charset::Uk => match ch {
            '#' => '£',
            other => other,
        },
        Charset::Ascii => ch,
    }
}

fn line_is_blank(line: &Line) -> bool {
    line.cells
        .iter()
        .all(|c| c.ch == ' ' && c.extra.is_none() && c.bg == Color::Default)
}



/// XTGETTCAP answers for capabilities Darky really implements. `Some(None)`
/// is a true boolean capability, `Some(Some(value))` a string/number one.
/// Capability names are case-sensitive terminfo names.
fn xtgettcap_value(name: &str) -> Option<Option<&'static str>> {
    match name {
        "TN" => Some(Some("darky")),
        "RGB" => Some(Some("8/8/8")),
        "Tc" | "Su" => Some(None),
        "Co" => Some(Some("256")),
        "Ms" => Some(Some("\x1b]52;%p1%s;%p2%s\x1b\\")),
        "Ss" => Some(Some("\x1b[%p1%d q")),
        "Se" => Some(Some("\x1b[0 q")),
        "Smulx" => Some(Some("\x1b[4:%p1%dm")),
        "Setulc" => Some(Some(
            "\x1b[58:2:%p1%{65536}%/%d:%p1%{256}%/%{255}%&%d:%p1%{255}%&%d%;m",
        )),
        "Sync" => Some(Some("\x1bP=%p1%ds\x1b\\")),
        _ => None,
    }
}

/// A width-2 cell must be followed by its spacer and a spacer must be
/// preceded by its head; blank any orphan left at an edit boundary.
fn normalize_wide(line: &mut Line, pen: &Pen) {
    let len = line.cells.len();
    for i in 0..len {
        let orphan = match line.cells[i].width {
            2 => i + 1 >= len || !line.cells[i + 1].is_spacer(),
            // Kitty OSC 66 covered cells also use width 0, but they carry
            // scale metadata and are owned by their origin cell.
            0 => {
                line.cells[i].scale_meta.is_none()
                    && (i == 0 || line.cells[i - 1].width != 2)
            }
            _ => false,
        };
        if orphan {
            line.cells[i] = Cell::blank(pen);
        }
    }
}

fn copy_line_segment(
    dst: &mut Line,
    src_cells: &[Cell],
    src_wrapped: bool,
    left: usize,
    right: usize,
    pen: &Pen,
) {
    dst.touch();
    let width = dst.cells.len().min(src_cells.len());
    let full_width = left == 0 && right >= width;
    let left = left.min(width);
    let right = right.min(width);
    dst.cells[left..right].clone_from_slice(&src_cells[left..right]);
    if full_width {
        dst.wrapped = src_wrapped;
    }
    normalize_wide(dst, pen);
}

fn blank_line_segment(line: &mut Line, left: usize, right: usize, pen: &Pen) {
    line.touch();
    let width = line.cells.len();
    let full_width = left == 0 && right >= width;
    let left = left.min(width);
    let right = right.min(width);
    for cell in &mut line.cells[left..right] {
        *cell = Cell::blank(pen);
    }
    if full_width {
        line.wrapped = false;
    }
    normalize_wide(line, pen);
}

fn shift_line_right(line: &mut Line, left: usize, right: usize, pen: &Pen) {
    line.touch();
    let width = line.cells.len();
    let left = left.min(width);
    let right = right.min(width);
    if left >= right {
        return;
    }
    for i in (left + 1..right).rev() {
        line.cells[i] = line.cells[i - 1].clone();
    }
    line.cells[left] = Cell::blank(pen);
    normalize_wide(line, pen);
}

fn shift_line_left(line: &mut Line, left: usize, right: usize, pen: &Pen) {
    line.touch();
    let width = line.cells.len();
    let left = left.min(width);
    let right = right.min(width);
    if left >= right {
        return;
    }
    for i in left..right.saturating_sub(1) {
        line.cells[i] = line.cells[i + 1].clone();
    }
    line.cells[right - 1] = Cell::blank(pen);
    normalize_wide(line, pen);
}

fn is_regional_indicator(ch: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&ch)
}

fn is_skin_tone_modifier(ch: char) -> bool {
    ('\u{1F3FB}'..='\u{1F3FF}').contains(&ch)
}

fn scroll_region_up(
    lines: &mut [Line],
    top: usize,
    bottom: usize,
    count: usize,
    pen: &Pen,
    left: usize,
    right: usize,
) {
    let rows = lines.len();
    if rows == 0 || top >= rows || bottom >= rows || top > bottom || left >= right {
        return;
    }
    let height = bottom - top + 1;
    let count = count.min(height);
    if count == 0 {
        return;
    }
    if count >= height {
        for line in &mut lines[top..=bottom] {
            blank_line_segment(line, left, right, pen);
        }
        return;
    }
    // Snapshot the source rows so overlapping shifts cannot clobber them.
    let sources: Vec<(Vec<Cell>, bool)> = lines[top + count..=bottom]
        .iter()
        .map(|line| (line.cells.clone(), line.wrapped))
        .collect();
    for (dst, (src_cells, src_wrapped)) in
        lines[top..=bottom - count].iter_mut().zip(sources.iter())
    {
        copy_line_segment(dst, src_cells, *src_wrapped, left, right, pen);
    }
    for line in &mut lines[bottom + 1 - count..=bottom] {
        blank_line_segment(line, left, right, pen);
    }
}

fn scroll_region_down(
    lines: &mut [Line],
    top: usize,
    bottom: usize,
    count: usize,
    pen: &Pen,
    left: usize,
    right: usize,
) {
    let rows = lines.len();
    if rows == 0 || top >= rows || bottom >= rows || top > bottom || left >= right {
        return;
    }
    let height = bottom - top + 1;
    let count = count.min(height);
    if count == 0 {
        return;
    }
    if count >= height {
        for line in &mut lines[top..=bottom] {
            blank_line_segment(line, left, right, pen);
        }
        return;
    }
    let sources: Vec<(Vec<Cell>, bool)> = lines[top..=bottom - count]
        .iter()
        .map(|line| (line.cells.clone(), line.wrapped))
        .collect();
    for (dst, (src_cells, src_wrapped)) in
        lines[top + count..=bottom].iter_mut().zip(sources.iter())
    {
        copy_line_segment(dst, src_cells, *src_wrapped, left, right, pen);
    }
    for line in &mut lines[top..top + count] {
        blank_line_segment(line, left, right, pen);
    }
}















fn default_palette() -> [Rgb; 256] {
    let mut pal = [[0u8; 3]; 256];
    let ansi16: [Rgb; 16] = [
        [0, 0, 0],
        [205, 49, 49],
        [13, 188, 121],
        [229, 229, 16],
        [36, 114, 200],
        [188, 63, 188],
        [17, 168, 205],
        [229, 229, 229],
        [102, 102, 102],
        [241, 76, 76],
        [35, 209, 139],
        [245, 245, 67],
        [59, 142, 234],
        [214, 112, 214],
        [41, 184, 219],
        [255, 255, 255],
    ];
    for (slot, rgb) in pal.iter_mut().zip(ansi16) {
        *slot = rgb;
    }
    let levels: [u8; 6] = [0, 95, 135, 175, 215, 255];
    for (i, slot) in pal.iter_mut().enumerate().take(232).skip(16) {
        let idx = i - 16;
        let r = levels[idx / 36];
        let g = levels[(idx / 6) % 6];
        let b = levels[idx % 6];
        *slot = [r, g, b];
    }
    for (i, slot) in pal.iter_mut().enumerate().skip(232) {
        let v = (8 + (i - 232) * 10) as u8;
        *slot = [v, v, v];
    }
    pal
}
