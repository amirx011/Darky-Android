//! Native terminal emulator: VT parser state, Kitty keyboard/graphics
//! protocols, scrollback, SGR, cursor and screen modes.

use crate::color::{Cell, Color, Pen, Rgb, TextScaleMeta, UnderlineStyle};
use crate::grid::{
    reflow_primary, Charset, Line, LineSize, SavedCursor, Screen, Scrollback,
};
use crate::kitty_graphics::KittyGraphics;
use crate::parser::Parser;
use crate::sixel::decode_sixel;
use unicode_width::UnicodeWidthChar;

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
    /// DECSLRM state: left margin (inclusive) and right margin (exclusive).
    slrm_enabled: bool,
    left_margin: usize,
    right_margin: usize,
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
            left_margin: 0,
            right_margin: cols,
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
        let pen = self.active_screen().pen;
        let old_rows = self.rows;
        let cols_changed = cols != self.cols;
        if !self.alt_active && cols_changed {
            let old_scrolled = self.scrolled_lines;
            let outcome = reflow_primary(
                &mut self.scrollback,
                &mut self.primary,
                self.scrolled_lines,
                cols,
                rows,
                &pen,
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
            self.alt.resize(cols, rows, &pen);
        } else {
            if !self.alt_active {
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
                        line.resize(cols, &pen);
                        self.primary.lines.insert(0, line);
                        self.primary.cursor_y += 1;
                        self.scrolled_lines = self.scrolled_lines.saturating_sub(1);
                    }
                }
            }
            self.primary.resize(cols, rows, &pen);
            self.alt.resize(cols, rows, &pen);
        }
        self.cols = cols;
        self.rows = rows;
        self.left_margin = 0;
        self.right_margin = cols;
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
        if self.alt_active {
            return self.alt.lines.get(row);
        }
        let history = self.scrollback.len();
        let start = history.saturating_sub(offset);
        let index = start + row;
        if index < history {
            self.scrollback.lines.get(index)
        } else {
            self.primary.lines.get(index - history)
        }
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
        self.default_fg = fg;
        self.default_bg = bg;
        self.cursor_color = cursor;
        self.base_palette = default_palette();
        for (i, rgb) in palette16.into_iter().enumerate() {
            self.base_palette[i] = rgb;
        }
        self.palette = self.base_palette;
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

    fn mark_row(&mut self, row: usize) {
        self.dirty = true;
        if row < self.dirty_rows.len() {
            self.dirty_rows[row] = true;
        }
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

    fn append_combining(&mut self, ch: char) {
        let (target_x, y) = {
            let s = self.active_screen();
            let y = s.cursor_y;
            let candidate = if s.wrap_next {
                s.cursor_x.min(self.cols.saturating_sub(1))
            } else {
                s.cursor_x.saturating_sub(1)
            };
            let tx = if s
                .lines
                .get(y)
                .and_then(|l| l.cells.get(candidate))
                .is_some_and(Cell::is_spacer)
                && candidate > 0
            {
                candidate - 1
            } else {
                candidate
            };
            (tx, y)
        };
        let screen = self.active_screen_mut();
        if let Some(line) = screen.lines.get_mut(y) {
            if let Some(cell) = line.cells.get_mut(target_x) {
                cell.append_extra(ch);
            }
        }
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

    fn scroll_up(&mut self, count: usize) {
        let rows = self.rows;
        let cols = self.cols;
        let alt = self.alt_active;
        let top = self.active_screen().scroll_top.min(rows - 1);
        let bottom = self.active_screen().scroll_bottom.min(rows - 1).max(top);
        let (left, right) = self.horizontal_margins();
        let pen = self.erase_pen();
        if alt {
            scroll_region_up(&mut self.alt.lines, top, bottom, count, &pen, left, right);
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
        }
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
        self.dirty = true;
        self.dirty_rows.fill(true);
    }

    fn scroll_down(&mut self, count: usize) {
        let rows = self.rows;
        let alt = self.alt_active;
        let top = self.active_screen().scroll_top.min(rows - 1);
        let bottom = self.active_screen().scroll_bottom.min(rows - 1).max(top);
        let (left, right) = self.horizontal_margins();
        let pen = self.erase_pen();
        if alt {
            scroll_region_down(&mut self.alt.lines, top, bottom, count, &pen, left, right);
        } else {
            for _ in 0..count {
                scroll_region_down(&mut self.primary.lines, top, bottom, 1, &pen, left, right);
            }
        }
        self.dirty = true;
        self.dirty_rows.fill(true);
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
        let mut ny = (y as i32 + dy).clamp(0, rows.saturating_sub(1) as i32) as usize;
        if ny < top {
            ny = top;
        }
        if ny > bottom {
            ny = bottom;
        }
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
        if self.slrm_enabled
            && self.left_margin < self.right_margin
            && self.right_margin <= self.cols
        {
            (self.left_margin, self.right_margin)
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
        let pen = self.erase_pen();
        let screen = self.active_screen_mut();
        if let Some(line) = screen.lines.get_mut(y) {
            if selective {
                let len = line.cells.len();
                for i in start..end {
                    if line.cells[i].attrs.protected {
                        continue;
                    }
                    if line.cells[i].is_spacer()
                        && i > 0
                        && line.cells[i - 1].attrs.protected
                    {
                        continue;
                    }
                    if line.cells[i].width == 2
                        && i + 1 < len
                        && line.cells[i + 1].attrs.protected
                    {
                        continue;
                    }
                    line.cells[i] = Cell::blank(&pen);
                }
            } else {
                for cell in &mut line.cells[start..end] {
                    *cell = Cell::blank(&pen);
                }
                normalize_wide(line, &pen);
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
                    if !placement.alt_screen {
                        placement.abs_row -= removed;
                    }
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
        if !self.alt_active {
            if save_cursor {
                self.save_cursor();
            }
            self.alt_active = true;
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
        }
        self.dirty = true;
        self.dirty_rows.fill(true);
    }

    fn leave_alt_screen(&mut self, restore_cursor: bool) {
        if self.alt_active {
            self.alt_active = false;
            if restore_cursor {
                self.restore_cursor();
            }
            self.scroll_offset = 0;
            self.dirty = true;
            self.dirty_rows.fill(true);
        }
    }

    fn decaln(&mut self) {
        let cols = self.cols;
        let rows = self.rows;
        let pen = Pen::default();
        self.slrm_enabled = false;
        self.left_margin = 0;
        self.right_margin = cols;
        self.scroll_offset_clear();
        let screen = self.active_screen_mut();
        screen.scroll_top = 0;
        screen.scroll_bottom = rows.saturating_sub(1);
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
        self.dirty = true;
        self.dirty_rows.fill(true);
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
        self.left_margin = 0;
        self.right_margin = cols;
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
        self.left_margin = 0;
        self.right_margin = self.cols;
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

    pub(crate) fn csi_dispatch(
        &mut self,
        prefix: &[u8],
        raw_params: &[u8],
        intermediates: &[u8],
        final_byte: u8,
    ) {
        let params = parse_params(raw_params);
        let raw_first = |idx: usize| -> u16 {
            params
                .get(idx)
                .and_then(|group| group.first().copied())
                .unwrap_or(0)
        };
        let prefix_char = prefix.first().copied();

        if intermediates == b"!" && final_byte == b'p' {
            self.soft_reset();
            return;
        }
        if intermediates == b"$" && final_byte == b'p' {
            // DECRQM
            let mode = raw_first(0);
            let private = prefix_char == Some(b'?');
            let state = self.mode_state(private, mode);
            let q = if private { "?" } else { "" };
            self.push_response(format!("\x1b[{q}{mode};{state}$y").as_bytes());
            return;
        }
        if let Some(&inter) = intermediates.first() {
            let mut handled = true;
            match inter {
                b'#' => {
                    if params.is_empty() {
                        match final_byte {
                            b'{' => {
                                if self.sgr_stack.len() < 16 {
                                    self.sgr_stack.push(self.active_screen().pen);
                                }
                            }
                            b'}' => {
                                if let Some(pen) = self.sgr_stack.pop() {
                                    self.active_screen_mut().pen = pen;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                b'"' => {
                    if final_byte == b'q' {
                        // DECSCA: 1 protects cells from DECSED/DECSEL; 0/2 clear.
                        let ps = raw_first(0);
                        self.active_screen_mut().pen.attrs.protected = ps == 1;
                    }
                }
                b'$' => self.csi_dollar(&params, final_byte),
                b'\'' => self.csi_apostrophe(&params, final_byte),
                b'*' => {
                    if final_byte == b'y' {
                        self.decrqcra(&params);
                    }
                }
                b'!' => {}
                b' ' => handled = false,
                _ => handled = false,
            }
            if handled {
                return;
            }
        }

        match prefix_char {
            Some(b'?') => self.csi_private(&params, final_byte),
            Some(b'>') => self.csi_gt(&params, final_byte),
            Some(b'<') => self.csi_lt(&params, final_byte),
            Some(b'=') => self.csi_eq(&params, final_byte),
            Some(b'!') => {}
            _ => self.csi_standard(&params, intermediates, final_byte, &raw_first),
        }
    }

    fn csi_standard(
        &mut self,
        params: &[Vec<u16>],
        intermediates: &[u8],
        final_byte: u8,
        raw_first: &dyn Fn(usize) -> u16,
    ) {
        let _ = raw_first;
        let p = |idx: usize, default: u16| -> usize {
            params
                .get(idx)
                .and_then(|g| g.first().copied())
                .filter(|v| *v != 0)
                .unwrap_or(default) as usize
        };
        match final_byte {
            b'@' => {
                // ICH
                let count = p(0, 1);
                let (x, y) = self.cursor_position();
                let (left, right) = self.horizontal_margins();
                let pen = self.erase_pen();
                let screen = self.active_screen_mut();
                if let Some(line) = screen.lines.get_mut(y) {
                    let len = line.cells.len();
                    let right = right.min(len);
                    let left = left.min(right);
                    let limit = right.saturating_sub(count).max(left);
                    if x >= left && x < limit {
                        let shifted = line.cells[x..limit].to_vec();
                        line.cells[x + count..limit + count].clone_from_slice(&shifted);
                    }
                    let blank_start = x.max(left);
                    let blank_end = (x.saturating_add(count)).min(right);
                    if blank_start < blank_end {
                        for cell in &mut line.cells[blank_start..blank_end] {
                            *cell = Cell::blank(&pen);
                        }
                    }
                    normalize_wide(line, &pen);
                }
                self.mark_row(y);
            }
            b'A' => {
                let n = p(0, 1);
                self.move_cursor_rel(0, -(n as i32));
            }
            b'B' => {
                let n = p(0, 1);
                self.move_cursor_rel(0, n as i32);
            }
            b'C' => {
                let n = p(0, 1);
                self.move_cursor_rel(n as i32, 0);
            }
            b'D' => {
                let n = p(0, 1);
                self.move_cursor_rel(-(n as i32), 0);
            }
            b'E' => {
                let n = p(0, 1);
                self.move_cursor_rel(0, n as i32);
                let left = self.horizontal_margins().0;
                self.active_screen_mut().cursor_x = left;
            }
            b'F' => {
                let n = p(0, 1);
                self.move_cursor_rel(0, -(n as i32));
                let left = self.horizontal_margins().0;
                self.active_screen_mut().cursor_x = left;
            }
            b'G' | b'`' => {
                let col = p(0, 1).saturating_sub(1);
                let y = self.active_screen().cursor_y;
                self.set_cursor(col, y);
            }
            b'H' | b'f' => {
                let row = p(0, 1).saturating_sub(1);
                let col = p(1, 1).saturating_sub(1);
                self.set_cursor(col, row);
            }
            b'I' => {
                self.tab_forward(p(0, 1));
            }
            b'J' => self.erase_display(p(0, 0) as u16),
            b'K' => self.erase_line(p(0, 0) as u16),
            b'L' => {
                // IL
                let count = p(0, 1);
                let y = self.active_screen().cursor_y;
                let top = self.active_screen().scroll_top;
                let bottom = self.active_screen().scroll_bottom.min(self.rows - 1);
                let (left, right) = self.horizontal_margins();
                let pen = self.erase_pen();
                let screen = self.active_screen_mut();
                if y >= top && y <= bottom {
                    scroll_region_down(&mut screen.lines, y, bottom, count, &pen, left, right);
                }
                self.active_screen_mut().cursor_x = left;
                self.active_screen_mut().wrap_next = false;
                let end = bottom.min(self.dirty_rows.len().saturating_sub(1));
                if y <= end {
                    self.dirty_rows[y..=end].fill(true);
                }
                self.dirty = true;
            }
            b'M' => {
                // DL
                let count = p(0, 1);
                let y = self.active_screen().cursor_y;
                let top = self.active_screen().scroll_top;
                let bottom = self.active_screen().scroll_bottom.min(self.rows - 1);
                let (left, right) = self.horizontal_margins();
                let pen = self.erase_pen();
                let screen = self.active_screen_mut();
                if y >= top && y <= bottom {
                    scroll_region_up(&mut screen.lines, y, bottom, count, &pen, left, right);
                }
                self.active_screen_mut().cursor_x = left;
                self.active_screen_mut().wrap_next = false;
                let end = bottom.min(self.dirty_rows.len().saturating_sub(1));
                if y <= end {
                    self.dirty_rows[y..=end].fill(true);
                }
                self.dirty = true;
            }
            b'P' => {
                // DCH
                let count = p(0, 1);
                let (x, y) = self.cursor_position();
                let (left, right) = self.horizontal_margins();
                let pen = self.erase_pen();
                let screen = self.active_screen_mut();
                if let Some(line) = screen.lines.get_mut(y) {
                    let len = line.cells.len();
                    let right = right.min(len);
                    let start = x.max(left.min(right));
                    for i in start..right {
                        line.cells[i] = if i + count < right {
                            line.cells[i + count].clone()
                        } else {
                            Cell::blank(&pen)
                        };
                    }
                    normalize_wide(line, &pen);
                }
                self.mark_row(y);
            }
            b'S' => {
                let n = p(0, 1);
                self.scroll_up(n);
            }
            b'T' => {
                let n = p(0, 1);
                self.scroll_down(n);
            }
            b'X' => {
                let count = p(0, 1);
                let (x, y) = self.cursor_position();
                let (_, right) = self.horizontal_margins();
                let end = (x + count).min(right);
                self.erase_cells(y, x, end);
            }
            b'Z' => self.tab_backward(p(0, 1)),
            b'a' => {
                let n = p(0, 1);
                self.move_cursor_rel(n as i32, 0);
            }
            b'b' => {
                // REP repeat last printed char
                let count = p(0, 1);
                if let Some(ch) = self.last_printed {
                    for _ in 0..count {
                        self.print_char(ch);
                    }
                }
            }
            b'c' => {
                if params.is_empty() {
                    self.push_response(b"\x1b[?62;c");
                } else {
                    let arg = params.first().and_then(|g| g.first()).copied().unwrap_or(0);
                    if arg == 0 {
                        self.push_response(b"\x1b[?62;c");
                    }
                }
            }
            b'd' => {
                let row = p(0, 1).saturating_sub(1);
                let x = self.active_screen().cursor_x;
                self.set_cursor(x, row);
            }
            b'e' => {
                let n = p(0, 1);
                self.move_cursor_rel(0, n as i32);
            }
            b'g' => {
                let mode = p(0, 0);
                match mode {
                    0 => {
                        let x = self.active_screen().cursor_x;
                        if x < self.tab_stops.len() {
                            self.tab_stops[x] = false;
                        }
                    }
                    3 => {
                        self.tab_stops.fill(false);
                    }
                    _ => {}
                }
            }
            b'h' => {
                let modes: Vec<u16> = params.iter().filter_map(|g| g.first().copied()).collect();
                for mode in modes {
                    self.set_ansi_mode(mode, true);
                }
            }
            b'l' => {
                let modes: Vec<u16> = params.iter().filter_map(|g| g.first().copied()).collect();
                for mode in modes {
                    self.set_ansi_mode(mode, false);
                }
            }
            b'm' => self.apply_sgr(params),
            b'n' => {
                let arg = p(0, 0);
                match arg {
                    5 => self.push_response(b"\x1b[0n"),
                    6 => {
                        let (x, y) = self.cursor_position();
                        let origin = self.active_screen().origin_mode;
                        let top = self.active_screen().scroll_top;
                        let y = if origin { y.saturating_sub(top) } else { y };
                        let x = if origin && self.slrm_enabled {
                            x.saturating_sub(self.horizontal_margins().0)
                        } else {
                            x
                        };
                        self.push_response(format!("\x1b[{};{}R", y + 1, x + 1).as_bytes());
                    }
                    _ => {}
                }
            }
            b'q' => {
                if !intermediates.is_empty() && intermediates != b" " {
                    return;
                }
                // DECSCUSR
                let style = p(0, 0);
                match style {
                    0 => {
                        self.cursor_shape = self.default_cursor_shape;
                        self.cursor_blink = true;
                    }
                    1 => {
                        self.cursor_shape = CursorShape::Block;
                        self.cursor_blink = true;
                    }
                    2 => {
                        self.cursor_shape = CursorShape::Block;
                        self.cursor_blink = false;
                    }
                    3 => {
                        self.cursor_shape = CursorShape::Underline;
                        self.cursor_blink = true;
                    }
                    4 => {
                        self.cursor_shape = CursorShape::Underline;
                        self.cursor_blink = false;
                    }
                    5 => {
                        self.cursor_shape = CursorShape::Bar;
                        self.cursor_blink = true;
                    }
                    6 => {
                        self.cursor_shape = CursorShape::Bar;
                        self.cursor_blink = false;
                    }
                    _ => {}
                }
            }
            b'r' => {
                // DECSTBM
                let top = p(0, 1).saturating_sub(1).min(self.rows - 1);
                let bottom = params
                    .get(1)
                    .and_then(|g| g.first().copied())
                    .filter(|v| *v != 0)
                    .map(|v| (v as usize).saturating_sub(1))
                    .unwrap_or(self.rows - 1)
                    .min(self.rows - 1);
                if top < bottom {
                    let left = self.horizontal_margins().0;
                    let s = self.active_screen_mut();
                    s.scroll_top = top;
                    s.scroll_bottom = bottom;
                    if s.origin_mode {
                        s.cursor_x = left;
                        s.cursor_y = top;
                    } else {
                        s.cursor_x = left;
                        s.cursor_y = 0;
                    }
                    s.wrap_next = false;
                }
            }
            b's' => {
                if intermediates.is_empty() && self.slrm_enabled && !params.is_empty() {
                    // DECSLRM: CSI Pl ; Pr s (1-based, inclusive).
                    let left =
                        params.first().and_then(|g| g.first()).copied().unwrap_or(0) as usize;
                    let right =
                        params.get(1).and_then(|g| g.first()).copied().unwrap_or(0) as usize;
                    let left = if left == 0 { 1 } else { left };
                    let right = if right == 0 {
                        self.cols
                    } else {
                        right.min(self.cols)
                    };
                    if left < right && right <= self.cols {
                        let left0 = left - 1;
                        self.left_margin = left0;
                        self.right_margin = right;
                        let s = self.active_screen_mut();
                        s.cursor_x = left0;
                        s.cursor_y = 0;
                        s.wrap_next = false;
                    }
                } else if params.is_empty() && intermediates.is_empty() {
                    self.save_cursor();
                }
            }
            b't' => {
                // Window manipulation and title stack (XTerm).
                let arg = p(0, 0);
                let ps = params
                    .get(1)
                    .and_then(|g| g.first().copied())
                    .unwrap_or(0);
                match arg {
                    10 => {
                        let op = match ps {
                            0 => Some(WindowOp::Fullscreen(false)),
                            1 => Some(WindowOp::Fullscreen(true)),
                            2 => Some(WindowOp::Toggle),
                            _ => None,
                        };
                        if let Some(op) = op {
                            if self.window_ops.len() < 16 {
                                self.window_ops.push(op);
                            }
                        }
                    }
                    11 => self.push_response(b"\x1b[1t"),
                    13 => self.push_response(b"\x1b[3;0;0t"),
                    14 => {
                        let (w, h) = self.screen_px;
                        self.push_response(format!("\x1b[4;{h};{w}t").as_bytes());
                    }
                    16 => {
                        let (w, h) = self.cell_px;
                        self.push_response(format!("\x1b[6;{h};{w}t").as_bytes());
                    }
                    18 => {
                        let rows = self.rows;
                        let cols = self.cols;
                        self.push_response(format!("\x1b[8;{rows};{cols}t").as_bytes());
                    }
                    19 => {
                        let rows = self.rows;
                        let cols = self.cols;
                        self.push_response(format!("\x1b[9;{rows};{cols}t").as_bytes());
                    }
                    20 => {
                        let icon = self.icon_title.clone();
                        self.push_response(format!("\x1b]L{}\x1b\\", icon).as_bytes());
                    }
                    21 => {
                        let title = self.title.clone();
                        self.push_response(format!("\x1b]l{}\x1b\\", title).as_bytes());
                    }
                    22 => {
                        if ps <= 2 {
                            if self.title_stack.len() >= 32 {
                                self.title_stack.remove(0);
                                if !self.title_stack_kinds.is_empty() {
                                    self.title_stack_kinds.remove(0);
                                }
                            }
                            self.title_stack
                                .push((self.icon_title.clone(), self.title.clone()));
                            self.title_stack_kinds.push(ps as u8);
                        }
                    }
                    23 => {
                        if ps <= 2 {
                            if let Some((icon, title)) = self.title_stack.pop() {
                                let kind = self.title_stack_kinds.pop().unwrap_or(0);
                                match kind {
                                    0 => {
                                        self.icon_title = icon;
                                        self.title = title;
                                    }
                                    1 => self.icon_title = icon,
                                    2 => self.title = title,
                                    _ => {}
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            b'u' if params.is_empty() && intermediates.is_empty() => {
                self.restore_cursor();
            }
            _ => {}
        }
    }

    fn csi_dollar(&mut self, params: &[Vec<u16>], final_byte: u8) {
        let val = |idx: usize| -> u16 {
            params
                .get(idx)
                .and_then(|g| g.first().copied())
                .unwrap_or(0)
        };
        match final_byte {
            b'v' => {
                // DECCRA: copy a source rectangle to a destination position.
                let get1 = |idx: usize| val(idx).max(1) as usize;
                let rows = self.rows;
                let cols = self.cols;
                let src_top = get1(0).saturating_sub(1).min(rows - 1);
                let src_left = get1(1).saturating_sub(1).min(cols - 1);
                let src_bottom = get1(2).saturating_sub(1).min(rows - 1);
                let src_right = get1(3).saturating_sub(1).min(cols - 1);
                if src_bottom < src_top || src_right < src_left {
                    return;
                }
                let snapshot: Vec<Vec<Cell>> = {
                    let s = self.active_screen();
                    (src_top..=src_bottom)
                        .map(|y| s.lines[y].cells[src_left..=src_right].to_vec())
                        .collect()
                };
                let dst_top = get1(5).saturating_sub(1).min(rows - 1);
                let dst_left = get1(6).saturating_sub(1).min(cols - 1);
                let pen = self.erase_pen();
                let mut changed = Vec::new();
                {
                    let s = self.active_screen_mut();
                    for (dr, row) in snapshot.iter().enumerate() {
                        let y = dst_top + dr;
                        if y >= rows {
                            break;
                        }
                        let line = &mut s.lines[y];
                        for (dc, cell) in row.iter().enumerate() {
                            let x = dst_left + dc;
                            if x >= cols {
                                break;
                            }
                            line.cells[x] = cell.clone();
                        }
                        normalize_wide(line, &pen);
                        changed.push(y);
                    }
                }
                for y in changed {
                    self.mark_row(y);
                }
            }
            b'x' => {
                // DECFRA: fill a rectangle with a character.
                let code = val(0);
                let ch = char::from_u32(code as u32)
                    .filter(|c| !c.is_control())
                    .unwrap_or(' ');
                let cols = self.cols;
                let rows = self.rows;
                let Some((x1, y1, x2, y2)) = param_rect(params, 1, cols, rows) else {
                    return;
                };
                let pen = self.active_screen().pen;
                let erase = self.erase_pen();
                let wide = ch.width().unwrap_or(1) >= 2;
                let mut changed = Vec::new();
                {
                    let s = self.active_screen_mut();
                    for y in y1..=y2 {
                        let line = &mut s.lines[y];
                        for cell in &mut line.cells[x1..=x2] {
                            *cell = Cell::blank(&pen);
                        }
                        let mut x = x1;
                        while x <= x2 {
                            let mut cell = Cell::from_pen(&pen);
                            cell.ch = ch;
                            if wide && x + 1 <= x2 && x + 1 < cols {
                                cell.width = 2;
                                line.cells[x] = cell;
                                let mut spacer = Cell::from_pen(&pen);
                                spacer.ch = ' ';
                                spacer.width = 0;
                                line.cells[x + 1] = spacer;
                                x += 2;
                            } else {
                                cell.width = 1;
                                line.cells[x] = cell;
                                x += 1;
                            }
                        }
                        normalize_wide(line, &erase);
                        changed.push(y);
                    }
                }
                for y in changed {
                    self.mark_row(y);
                }
            }
            b'z' | b'{' => {
                // DECERA / DECSERA: erase (optionally selective) a rectangle.
                let selective = final_byte == b'{';
                let cols = self.cols;
                let rows = self.rows;
                let Some((x1, y1, x2, y2)) = param_rect(params, 0, cols, rows) else {
                    return;
                };
                for y in y1..=y2 {
                    self.erase_cells_selective(y, x1, x2 + 1, selective);
                }
            }
            b'r' | b't' => {
                // DECCARA / DECRARA: change or toggle attributes in a rectangle.
                let toggle = final_byte == b't';
                let cols = self.cols;
                let rows = self.rows;
                let Some((x1, y1, x2, y2)) = param_rect(params, 0, cols, rows) else {
                    return;
                };
                let ops: Vec<(u16, u16)> = params
                    .iter()
                    .skip(4)
                    .map(|g| (g.first().copied().unwrap_or(0), g.get(1).copied().unwrap_or(0)))
                    .collect();
                if ops.is_empty() {
                    return;
                }
                let mut changed = Vec::new();
                {
                    let s = self.active_screen_mut();
                    for y in y1..=y2 {
                        let line = &mut s.lines[y];
                        for cell in &mut line.cells[x1..=x2] {
                            for &(code, sub) in &ops {
                                apply_dec_attr(&mut cell.attrs, code, sub, toggle);
                            }
                        }
                        changed.push(y);
                    }
                }
                for y in changed {
                    self.mark_row(y);
                }
            }
            _ => {}
        }
    }

    fn csi_apostrophe(&mut self, params: &[Vec<u16>], final_byte: u8) {
        if final_byte != b'}' && final_byte != b'~' {
            return;
        }
        let count = params
            .first()
            .and_then(|g| g.first().copied())
            .filter(|v| *v != 0)
            .unwrap_or(1) as usize;
        let (left, right) = self.horizontal_margins();
        let (cursor_x, _) = self.cursor_position();
        let top = self.active_screen().scroll_top.min(self.rows - 1);
        let bottom = self
            .active_screen()
            .scroll_bottom
            .min(self.rows - 1)
            .max(top);
        let pen = self.erase_pen();
        {
            let s = self.active_screen_mut();
            for row in top..=bottom {
                let Some(line) = s.lines.get_mut(row) else {
                    continue;
                };
                let width = line.cells.len();
                let left = left.min(width);
                let right = right.min(width);
                if left >= right {
                    continue;
                }
                let x = cursor_x.clamp(left, right - 1);
                let available = right - x;
                let n = count.min(available);
                if n == 0 {
                    continue;
                }
                if final_byte == b'}' {
                    // DECIC: insert blank columns at the cursor.
                    let tail: Vec<Cell> = line.cells[x..right - n].to_vec();
                    for (i, cell) in tail.into_iter().enumerate() {
                        line.cells[x + n + i] = cell;
                    }
                    for cell in &mut line.cells[x..x + n] {
                        *cell = Cell::blank(&pen);
                    }
                } else {
                    // DECDC: delete columns at the cursor.
                    for i in x..right - n {
                        line.cells[i] = line.cells[i + n].clone();
                    }
                    for cell in &mut line.cells[right - n..right] {
                        *cell = Cell::blank(&pen);
                    }
                }
                normalize_wide(line, &pen);
            }
        }
        for row in top..=bottom {
            self.mark_row(row);
        }
    }

    fn decrqcra(&mut self, params: &[Vec<u16>]) {
        let pid = params
            .first()
            .and_then(|g| g.first().copied())
            .unwrap_or(0);
        let cols = self.cols;
        let rows = self.rows;
        let mut sum: u16 = 0;
        if let Some((x1, y1, x2, y2)) = param_rect(params, 2, cols, rows) {
            let s = self.active_screen();
            for y in y1..=y2 {
                for x in x1..=x2 {
                    sum = sum.wrapping_add(s.lines[y].cells[x].ch as u32 as u16);
                }
            }
        }
        self.push_response(format!("\x1bP{}!~{:04X}\x1b\\", pid, sum).as_bytes());
    }

    fn csi_private(&mut self, params: &[Vec<u16>], final_byte: u8) {
        let values: Vec<u16> = params.iter().filter_map(|g| g.first().copied()).collect();
        let first = values.first().copied().unwrap_or(0);
        let arg =
            |idx: usize, def: u16| values.get(idx).copied().filter(|v| *v != 0).unwrap_or(def);
        match final_byte {
            b's' => {
                // XTSAVE: save the listed private modes.
                for mode in values {
                    if let Some(on) = self.private_mode_enabled(mode) {
                        if self.saved_private_modes.len() < 256 {
                            self.saved_private_modes.insert(mode, on);
                        }
                    }
                }
            }
            b'r' => {
                // XTRESTORE: restore previously saved private modes.
                for mode in values {
                    if let Some(on) = self.saved_private_modes.get(&mode).copied() {
                        self.set_private_mode(mode, on);
                    }
                }
            }
            b'm' if first == 4 => {
                // XTerm modifyOtherKeys query.
                self.push_response(format!("\x1b[>4;{}m", self.modify_other_keys).as_bytes());
            }
            b'h' => {
                for mode in values {
                    self.set_private_mode(mode, true);
                }
            }
            b'l' => {
                for mode in values {
                    self.set_private_mode(mode, false);
                }
            }
            b'J' => self.erase_display_selective(arg(0, 0), true),
            b'K' => self.erase_line_selective(arg(0, 0), true),
            b'n' => match first {
                6 => {
                    let (x, y) = self.cursor_position();
                    let origin = self.active_screen().origin_mode;
                    let top = self.active_screen().scroll_top;
                    let y = if origin { y.saturating_sub(top) } else { y };
                    let x = if origin && self.slrm_enabled {
                        x.saturating_sub(self.horizontal_margins().0)
                    } else {
                        x
                    };
                    self.push_response(format!("\x1b[?{};{}R", y + 1, x + 1).as_bytes());
                }
                15 => self.push_response(b"\x1b[?13n"),
                25 => self.push_response(b"\x1b[?20n"),
                996 => {
                    let code = if self.light_theme { 2 } else { 1 };
                    self.push_response(format!("\x1b[?997;{code}n").as_bytes());
                }
                _ => {}
            },
            b'S' => {
                // XTSMGRAPHICS: Pi=1 color registers, Pi=2 Sixel geometry.
                let pa = values.get(1).copied().unwrap_or(1);
                match first {
                    1 if pa != 3 => {
                        self.push_response(b"\x1b[?1;0;256S");
                    }
                    2 if pa != 3 => {
                        let (w, h) = self.screen_px;
                        self.push_response(format!("\x1b[?2;0;{w};{h}S").as_bytes());
                    }
                    _ => {}
                }
            }
            b'c' => {
                // DA1
                self.push_response(b"\x1b[?62;4;6;22c");
            }
            b'u' => {
                // Kitty keyboard query
                let flags = self.kitty_keyboard().flags;
                self.push_response(format!("\x1b[?{}u", flags).as_bytes());
            }
            b'p' => {
                if first == 1 {
                    // DECRQM? ignore
                }
            }
            _ => {}
        }
    }

    fn csi_gt(&mut self, params: &[Vec<u16>], final_byte: u8) {
        let values: Vec<u16> = params.iter().filter_map(|g| g.first().copied()).collect();
        match final_byte {
            b'u' => {
                let flags = values.first().copied().unwrap_or(0).min(31) as u8;
                const MAX_KITTY_KB_STACK: usize = 64;
                let kb = self.kitty_keyboard_mut();
                if kb.stack.len() >= MAX_KITTY_KB_STACK {
                    kb.stack.remove(0);
                }
                kb.stack.push(kb.flags);
                kb.flags = flags;
            }
            b'c' => {
                // DA2
                self.push_response(b"\x1b[>0;2;0c");
            }
            b'q' => {
                // XTVERSION
                self.push_response(
                    format!("\x1bP>|darky({})\x1b\\", env!("CARGO_PKG_VERSION")).as_bytes(),
                );
            }
            b'm' => {
                // modifyOtherKeys: CSI > 4 ; Ps m sets 0..=2; CSI > 4 m resets.
                let level = values
                    .get(1)
                    .copied()
                    .filter(|v| *v != 0)
                    .unwrap_or(0)
                    .min(2) as u8;
                if values.first().copied() == Some(4) {
                    self.modify_other_keys = level;
                }
            }
            _ => {}
        }
    }

    fn csi_lt(&mut self, params: &[Vec<u16>], final_byte: u8) {
        let values: Vec<u16> = params.iter().filter_map(|g| g.first().copied()).collect();
        if final_byte == b'u' {
            let count = values.first().copied().unwrap_or(1).max(1) as usize;
            for _ in 0..count {
                let kb = self.kitty_keyboard_mut();
                if let Some(flags) = kb.stack.pop() {
                    kb.flags = flags;
                } else {
                    kb.flags = 0;
                    break;
                }
            }
        }
    }

    fn csi_eq(&mut self, params: &[Vec<u16>], final_byte: u8) {
        let values: Vec<u16> = params.iter().filter_map(|g| g.first().copied()).collect();
        if final_byte == b'u' {
            let flags = values.first().copied().unwrap_or(0).min(31) as u8;
            let mode = values.get(1).copied().unwrap_or(1);
            let kb = self.kitty_keyboard_mut();
            match mode {
                2 => kb.flags |= flags,
                3 => kb.flags &= !flags,
                _ => kb.flags = flags,
            }
        }
    }

    /// DECRQM answer: 0 = unknown, 1 = set, 2 = reset.
    fn mode_state(&self, private: bool, mode: u16) -> u8 {
        let on = |b: bool| if b { 1 } else { 2 };
        if !private {
            return match mode {
                4 => on(self.insert_mode),
                20 => on(self.newline_mode),
                _ => 0,
            };
        }
        match mode {
            1 => on(self.app_cursor_keys),
            6 => on(self.active_screen().origin_mode),
            45 => on(self.reverse_wraparound),
            67 => on(self.backarrow_bs),
            69 => on(self.slrm_enabled),
            7 => on(self.auto_wrap),
            12 => on(self.cursor_blink),
            25 => on(self.cursor_visible),
            47 | 1047 | 1049 => on(self.alt_active),
            1000 => on(self.mouse_click),
            1002 => on(self.mouse_drag),
            1003 => on(self.mouse_move),
            1004 => on(self.focus_reporting),
            1005 => on(self.mouse_encoding == MouseEncoding::Utf8),
            1006 => on(self.mouse_encoding == MouseEncoding::Sgr),
            1007 => on(self.alternate_scroll),
            1015 => on(self.mouse_encoding == MouseEncoding::Urxvt),
            1016 => on(self.sgr_pixel_mouse),
            1036 => on(self.meta_sends_escape),
            1039 => on(self.alt_sends_escape),
            2004 => on(self.bracketed_paste),
            2026 => on(self.synchronized_output),
            2027 => on(self.unicode_core),
            2031 => on(self.color_scheme_updates),
            8452 => on(self.sixel_scrolling),
            _ => 0,
        }
    }

    fn private_mode_enabled(&self, mode: u16) -> Option<bool> {
        let state = self.mode_state(true, mode);
        match state {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }

    fn set_ansi_mode(&mut self, mode: u16, on: bool) {
        match mode {
            4 => self.insert_mode = on,
            20 => self.newline_mode = on,
            _ => {}
        }
    }

    fn set_private_mode(&mut self, mode: u16, on: bool) {
        match mode {
            1 => self.app_cursor_keys = on,
            5 => {
                // DECSCNM reverse video swaps the default fg/bg colours.
                if on {
                    self.default_fg = self.base_bg;
                    self.default_bg = self.base_fg;
                } else {
                    self.default_fg = self.base_fg;
                    self.default_bg = self.base_bg;
                }
                self.dirty = true;
                self.dirty_rows.fill(true);
            }
            6 => {
                let left = self.horizontal_margins().0;
                let s = self.active_screen_mut();
                s.origin_mode = on;
                s.cursor_x = left;
                s.cursor_y = if on { s.scroll_top } else { 0 };
                s.wrap_next = false;
            }
            7 => self.auto_wrap = on,
            45 => self.reverse_wraparound = on,
            67 => self.backarrow_bs = on,
            69 => {
                self.slrm_enabled = on;
                if !on {
                    self.left_margin = 0;
                    self.right_margin = self.cols;
                }
            }
            12 => self.cursor_blink = on,
            25 => self.cursor_visible = on,
            47 => {
                if on {
                    self.enter_alt_screen(false, false);
                } else {
                    self.leave_alt_screen(false);
                }
            }
            1000 => {
                self.mouse_click = on;
                self.update_mouse_mode();
            }
            1002 => {
                self.mouse_drag = on;
                self.update_mouse_mode();
            }
            1003 => {
                self.mouse_move = on;
                self.update_mouse_mode();
            }
            1004 => self.focus_reporting = on,
            1005 => {
                self.sgr_pixel_mouse = false;
                self.mouse_encoding = if on {
                    MouseEncoding::Utf8
                } else {
                    MouseEncoding::X10
                }
            }
            1006 => {
                self.sgr_pixel_mouse = false;
                self.mouse_encoding = if on {
                    MouseEncoding::Sgr
                } else {
                    MouseEncoding::X10
                }
            }
            1007 => self.alternate_scroll = on,
            1015 => {
                self.sgr_pixel_mouse = false;
                self.mouse_encoding = if on {
                    MouseEncoding::Urxvt
                } else {
                    MouseEncoding::X10
                }
            }
            1016 => {
                self.sgr_pixel_mouse = on;
                self.mouse_encoding = if on {
                    MouseEncoding::SgrPixel
                } else {
                    MouseEncoding::X10
                }
            }
            1036 => self.meta_sends_escape = on,
            1039 => self.alt_sends_escape = on,
            1047 => {
                if on {
                    self.enter_alt_screen(false, true);
                } else {
                    self.leave_alt_screen(false);
                }
            }
            1048 => {
                if on {
                    self.save_cursor();
                } else {
                    self.restore_cursor();
                }
            }
            1049 => {
                if on {
                    self.enter_alt_screen(true, true);
                } else {
                    self.leave_alt_screen(true);
                }
            }
            2004 => self.bracketed_paste = on,
            2026 => {
                self.synchronized_output = on;
                if !on {
                    self.dirty = true;
                    self.dirty_rows.fill(true);
                }
            }
            2027 => self.unicode_core = on,
            2031 => self.color_scheme_updates = on,
            8452 => self.sixel_scrolling = on,
            _ => {}
        }
    }

    fn apply_sgr(&mut self, params: &[Vec<u16>]) {
        let groups: Vec<Vec<u16>> = if params.is_empty() {
            vec![vec![0]]
        } else {
            params.to_vec()
        };
        let mut i = 0;
        while i < groups.len() {
            let group = &groups[i];
            let code = group.first().copied().unwrap_or(0);
            let mut consumed = 0usize;
            let pen = self.active_screen_mut();
            match code {
                0 => pen.pen.reset(),
                1 => pen.pen.attrs.bold = true,
                2 => pen.pen.attrs.dim = true,
                3 => pen.pen.attrs.italic = true,
                4 => {
                    let style = group.get(1).copied().unwrap_or(1);
                    pen.pen.attrs.underline = match style {
                        0 => UnderlineStyle::None,
                        1 => UnderlineStyle::Single,
                        2 => UnderlineStyle::Double,
                        3 => UnderlineStyle::Curly,
                        4 => UnderlineStyle::Dotted,
                        5 => UnderlineStyle::Dashed,
                        _ => UnderlineStyle::Single,
                    };
                }
                5 | 6 => pen.pen.attrs.blink = true,
                7 => pen.pen.attrs.reverse = true,
                8 => pen.pen.attrs.hidden = true,
                9 => pen.pen.attrs.strike = true,
                21 => pen.pen.attrs.underline = UnderlineStyle::Double,
                22 => {
                    pen.pen.attrs.bold = false;
                    pen.pen.attrs.dim = false;
                }
                23 => pen.pen.attrs.italic = false,
                24 => pen.pen.attrs.underline = UnderlineStyle::None,
                25 => pen.pen.attrs.blink = false,
                27 => pen.pen.attrs.reverse = false,
                28 => pen.pen.attrs.hidden = false,
                29 => pen.pen.attrs.strike = false,
                30..=37 => pen.pen.fg = Color::Indexed((code - 30) as u8),
                38 => {
                    if let Some((color, used)) = parse_extended_color(&groups, i, true) {
                        pen.pen.fg = color;
                        consumed = used;
                    }
                }
                39 => pen.pen.fg = Color::Default,
                40..=47 => pen.pen.bg = Color::Indexed((code - 40) as u8),
                48 => {
                    if let Some((color, used)) = parse_extended_color(&groups, i, false) {
                        pen.pen.bg = color;
                        consumed = used;
                    }
                }
                49 => pen.pen.bg = Color::Default,
                53 => pen.pen.attrs.overline = true,
                55 => pen.pen.attrs.overline = false,
                58 => {
                    if let Some((color, used)) = parse_extended_color(&groups, i, true) {
                        pen.pen.underline_color = color;
                        consumed = used;
                    }
                }
                59 => pen.pen.underline_color = Color::Default,
                90..=97 => pen.pen.fg = Color::Indexed((code - 90 + 8) as u8),
                100..=107 => pen.pen.bg = Color::Indexed((code - 100 + 8) as u8),
                _ => {}
            }
            i += 1 + consumed;
        }
    }

    /// Drop hyperlink targets no live cell references. Without this the map
    /// grows for the lifetime of the terminal.
    fn prune_hyperlinks(&mut self) {
        if self.hyperlinks.len() < 4096 {
            return;
        }
        let mut used = std::collections::HashSet::new();
        let screens = [&self.primary.lines, &self.alt.lines];
        for lines in screens {
            for line in lines {
                for cell in &line.cells {
                    if let Some(id) = cell.hyperlink {
                        used.insert(id);
                    }
                }
            }
        }
        for line in &self.scrollback.lines {
            for cell in &line.cells {
                if let Some(id) = cell.hyperlink {
                    used.insert(id);
                }
            }
        }
        self.hyperlinks.retain(|id, _| used.contains(id));
        let hyperlinks = &self.hyperlinks;
        self.hyperlink_ids
            .retain(|_, id| hyperlinks.contains_key(id));
    }

    pub(crate) fn osc_dispatch(&mut self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        let mut parts = text.splitn(2, ';');
        let code = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("");
        match code {
            "0" => {
                self.title = rest.to_string();
                self.icon_title = rest.to_string();
            }
            "1" => {
                self.icon_title = rest.to_string();
            }
            "2" => {
                self.title = rest.to_string();
            }
            "7" => {
                if !rest.is_empty() {
                    let path = rest.strip_prefix("file://").unwrap_or(rest);
                    // file://hostname/path -> /path
                    let path = if let Some(idx) = path.find('/') {
                        &path[idx..]
                    } else {
                        path
                    };
                    self.cwd = Some(percent_decode(path));
                }
            }
            "8" => {
                let mut it = rest.splitn(2, ';');
                let params = it.next().unwrap_or("");
                let uri = it.next().unwrap_or("");
                if uri.is_empty() {
                    self.current_hyperlink = None;
                    self.active_screen_mut().pen.hyperlink = None;
                } else {
                    let client_id = params
                        .split(':')
                        .find_map(|p| p.strip_prefix("id="))
                        .filter(|v| !v.is_empty());
                    self.prune_hyperlinks();
                    // Client ids are arbitrary strings and must never collide
                    // with internal ids; map them to private ones.
                    let link_id = match client_id {
                        Some(cid) => {
                            if let Some(&id) = self.hyperlink_ids.get(cid) {
                                self.hyperlinks.insert(id, uri.to_string());
                                id
                            } else {
                                let id = self.next_hyperlink;
                                self.next_hyperlink = self.next_hyperlink.wrapping_add(1).max(1);
                                self.hyperlinks.insert(id, uri.to_string());
                                self.hyperlink_ids.insert(cid.to_string(), id);
                                id
                            }
                        }
                        None => {
                            let id = self.next_hyperlink;
                            self.next_hyperlink = self.next_hyperlink.wrapping_add(1).max(1);
                            self.hyperlinks.insert(id, uri.to_string());
                            id
                        }
                    };
                    self.current_hyperlink = Some(link_id);
                    self.active_screen_mut().pen.hyperlink = Some(link_id);
                }
            }
            "10" | "11" | "12" | "17" | "19" | "117" | "119" => {
                self.handle_osc_color(code, rest);
            }
            "30001" => {
                // Kitty dynamic color stack: push palette and dynamic colours.
                if self.color_stack.len() >= 10 {
                    self.color_stack.remove(0);
                }
                self.color_stack.push(ColorSnapshot {
                    palette: self.palette,
                    default_fg: self.default_fg,
                    default_bg: self.default_bg,
                    cursor_color: self.cursor_color,
                    selection_bg: self.selection_bg,
                    selection_fg: self.selection_fg,
                });
            }
            "30101" => {
                // Kitty dynamic color stack pop.
                if let Some(snap) = self.color_stack.pop() {
                    self.palette = snap.palette;
                    self.default_fg = snap.default_fg;
                    self.default_bg = snap.default_bg;
                    self.cursor_color = snap.cursor_color;
                    self.selection_bg = snap.selection_bg;
                    self.selection_fg = snap.selection_fg;
                    self.dirty = true;
                    self.dirty_rows.fill(true);
                }
            }
            "4" => {
                self.handle_osc_palette(rest);
            }
            "52" => {
                let mut it = rest.splitn(2, ';');
                let raw_targets = it.next().unwrap_or("c");
                let targets: String = raw_targets
                    .chars()
                    .filter(|c| matches!(c, 'c' | 'p' | 's' | '0'..='7'))
                    .take(16)
                    .collect();
                let targets = if targets.is_empty() {
                    "c".to_string()
                } else {
                    targets
                };
                let data = it.next().unwrap_or("");
                // Any program in the pane can reach this: cap payload size,
                // base64 length and queue depth.
                if self.clipboard_requests.len() >= 4 {
                    return;
                }
                if data == "?" {
                    self.clipboard_requests
                        .push(ClipboardRequest::Read { targets });
                } else if data.len() <= 1_400_000 {
                    use base64::engine::general_purpose::STANDARD;
                    use base64::Engine as _;
                    if let Ok(decoded) = STANDARD.decode(data) {
                        self.clipboard_requests.push(ClipboardRequest::Write {
                            targets,
                            data: decoded,
                        });
                    }
                }
            }
            "5522" => self.handle_osc5522(rest),
            "104" => {
                if rest.is_empty() {
                    self.palette = self.base_palette;
                } else {
                    for idx in rest.split(';').filter_map(|s| s.parse::<usize>().ok()) {
                        if idx < 256 {
                            self.palette[idx] = self.base_palette[idx];
                        }
                    }
                }
            }
            "110" => self.default_fg = self.base_fg,
            "111" => self.default_bg = self.base_bg,
            "112" => self.cursor_color = self.base_cursor,
            "133" => {
                // Shell integration markers: mark prompt rows for the UI.
                // Forms: `A`, `B`, `C`, `D`, `D;<exit_code>` (optionally with
                // extra `;aid=...` parameters after the exit code).
                let mut parts = rest.split(';');
                let marker = parts.next().and_then(|p| p.chars().next()).unwrap_or(' ');
                if matches!(marker, 'A' | 'B' | 'C' | 'D') {
                    let y = self.cursor_position().1;
                    let absolute = self.scrolled_lines + y as u64;
                    let oldest = self
                        .scrolled_lines
                        .saturating_sub(self.scrollback.len() as u64);
                    if marker == 'A' {
                        self.prompt_markers.push(absolute);
                        self.prompt_markers.retain(|&m| m >= oldest);
                        while self.prompt_markers.len() > 64 {
                            self.prompt_markers.remove(0);
                        }
                    }
                    let exit_code = if marker == 'D' {
                        parts
                            .next()
                            .and_then(|p| p.split(':').next())
                            .and_then(|p| p.trim().parse::<i32>().ok())
                    } else {
                        None
                    };
                    self.shell_marks.push(ShellMark {
                        kind: marker,
                        abs_row: absolute,
                        exit_code,
                    });
                    self.shell_marks.retain(|m| m.abs_row >= oldest);
                    while self.shell_marks.len() > 512 {
                        self.shell_marks.remove(0);
                    }
                }
            }
            "9" => {
                self.push_notification(String::new(), rest.to_string());
            }
            "66" => self.handle_osc66(rest),
            "99" => self.handle_osc99(rest),
            "777" => {
                let mut parts = rest.splitn(3, ';');
                if parts.next() == Some("notify") {
                    let title = parts.next().unwrap_or("");
                    let body = parts.next().unwrap_or("");
                    if !title.is_empty() || !body.is_empty() {
                        self.push_notification(title.to_string(), body.to_string());
                    }
                }
            }
            "22" => {
                let name = rest.split(';').next().unwrap_or("").trim();
                if name.is_empty() || name.eq_ignore_ascii_case("default") {
                    self.pointer_shape = PointerShape::Default;
                } else if let Some(shape) = PointerShape::from_name(name) {
                    self.pointer_shape = shape;
                }
            }
            "50" => {
                for part in rest.split(';') {
                    let part = part.trim();
                    if let Some(name) = part
                        .strip_prefix("Profile=")
                        .or_else(|| part.strip_prefix("SetProfile="))
                    {
                        let name = name.trim();
                        if !name.is_empty() {
                            self.profile_changes.push(format!("profile={name}"));
                        }
                    } else if let Some(theme) = part.strip_prefix("colors=") {
                        let theme = theme.trim();
                        if !theme.is_empty() {
                            self.profile_changes.push(format!("colors={theme}"));
                        }
                    }
                }
            }
            "633" => {}
            _ => {}
        }
    }

    fn push_notification(&mut self, title: String, body: String) {
        self.push_notification_event(NotificationEvent {
            title,
            body,
            id: None,
            urgency: 1,
            action: NotificationAction::Focus,
            close_reporting: false,
            occasion: NotificationOccasion::Always,
        });
    }

    fn push_notification_event(&mut self, mut event: NotificationEvent) {
        event.title = sanitize_notification(&event.title, 256);
        event.body = sanitize_notification(&event.body, 4096);
        if event.title.is_empty() && event.body.is_empty() {
            return;
        }
        if self.notification_events.len() >= 16 {
            self.notification_events.remove(0);
        }
        self.notification_events.push(event);
    }

    fn handle_osc66(&mut self, rest: &str) {
        use unicode_width::UnicodeWidthChar;

        let mut split = rest.splitn(2, ';');
        let metadata = split.next().unwrap_or("");
        let payload = split.next().unwrap_or("");
        if payload.is_empty() {
            return;
        }
        let mut scale: u8 = 1;
        let mut width: u8 = 0;
        let mut num: u8 = 1;
        let mut den: u8 = 1;
        let mut valign: u8 = 0;
        let mut halign: u8 = 0;
        for part in metadata.split(':') {
            let Some((key, value)) = part.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key {
                "s" => {
                    scale = value.parse::<u8>().unwrap_or(1).clamp(1, 7);
                }
                "w" => {
                    width = value.parse::<u8>().unwrap_or(0).min(255);
                }
                "n" => {
                    num = value.parse::<u8>().unwrap_or(1).max(1);
                }
                "d" => {
                    den = value.parse::<u8>().unwrap_or(1).max(1);
                }
                "v" => {
                    valign = value.parse::<u8>().unwrap_or(0).min(2);
                }
                "h" => {
                    halign = value.parse::<u8>().unwrap_or(0).min(2);
                }
                _ => {}
            }
        }
        let text: String = payload.chars().filter(|c| *c == '\t' || !c.is_control()).collect();
        if text.is_empty() {
            return;
        }
        let eff_scale = (scale as f32 * num as f32 / den as f32).max(1.0);
        let text_cols: usize = text
            .chars()
            .map(|c| c.width().unwrap_or(1).max(1))
            .sum::<usize>()
            .max(1);
        let cols = self.cols;
        let (left_m, right_m) = self.horizontal_margins();
        let usable = right_m.saturating_sub(left_m).max(1);
        let natural_span = if width > 0 {
            width as usize
        } else {
            (text_cols as f32 * eff_scale).ceil() as usize
        }
        .clamp(1, usable)
        .min(cols.max(1))
        .min(u16::MAX as usize);
        let span_rows = (scale as usize).clamp(1, self.rows.max(1));
        // Inline scaled text wraps to the next line when it does not fit.
        {
            let x = self.active_screen().cursor_x;
            if x + natural_span > right_m && self.auto_wrap {
                self.do_wrap();
            }
        }
        let x = self.active_screen().cursor_x.clamp(left_m, right_m.saturating_sub(1));
        let span_cols = natural_span.min(right_m.saturating_sub(x).max(1));
        let y = self.active_screen().cursor_y;
        let overflow = (y + span_rows).saturating_sub(self.rows);
        if overflow > 0 {
            self.scroll_up(overflow);
        }
        let y = self.active_screen().cursor_y;
        let span_rows = span_rows.min(self.rows.saturating_sub(y).max(1));
        let pen = self.active_screen().pen;
        let origin_meta = TextScaleMeta {
            scale,
            width,
            num,
            den,
            valign,
            halign,
            is_origin: true,
            span_cols: span_cols as u16,
            span_rows: span_rows as u8,
            text: text.clone(),
        };
        let covered_meta = TextScaleMeta {
            scale,
            width,
            num,
            den,
            valign,
            halign,
            is_origin: false,
            span_cols: span_cols as u16,
            span_rows: span_rows as u8,
            text: String::new(),
        };
        let auto_wrap = self.auto_wrap;
        {
            let screen = self.active_screen_mut();
            for row_offset in 0..span_rows {
                let Some(line) = screen.lines.get_mut(y + row_offset) else {
                    break;
                };
                for col_offset in 0..span_cols {
                    let Some(cell) = line.cells.get_mut(x + col_offset) else {
                        break;
                    };
                    let mut fresh = Cell::blank(&pen);
                    if row_offset == 0 && col_offset == 0 {
                        fresh.ch = text.chars().next().unwrap_or(' ');
                        fresh.width = 1;
                        fresh.scale_meta = Some(Box::new(origin_meta.clone()));
                    } else {
                        fresh.ch = ' ';
                        fresh.width = 0;
                        fresh.scale_meta = Some(Box::new(covered_meta.clone()));
                    }
                    *cell = fresh;
                }
            }
            let end = x + span_cols;
            screen.cursor_x = if end >= right_m {
                right_m.saturating_sub(1).max(left_m)
            } else {
                end
            };
            screen.wrap_next = end >= right_m && auto_wrap;
        }
        for row_offset in 0..span_rows {
            if let Some(row) = self.dirty_rows.get_mut(y + row_offset) {
                *row = true;
            }
        }
        self.dirty = true;
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
        self.last_printed = text.chars().last();
    }

    fn handle_osc99(&mut self, rest: &str) {
        use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
        use base64::Engine as _;

        let mut split = rest.splitn(2, ';');
        let metadata = split.next().unwrap_or("");
        let raw_payload = split.next().unwrap_or("");
        let mut id: Option<String> = None;
        let mut done = true;
        let mut part = "body";
        let mut base64_payload = false;
        let mut urgency: Option<u8> = None;
        let mut action: Option<NotificationAction> = None;
        let mut close_reporting: Option<bool> = None;
        let mut occasion: Option<NotificationOccasion> = None;
        for item in metadata.split(':') {
            let Some((key, value)) = item.split_once('=') else {
                continue;
            };
            match key {
                "i" => {
                    let clean: String = value
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(64)
                        .collect();
                    if !clean.is_empty() {
                        id = Some(clean);
                    }
                }
                "d" => done = value != "0",
                "p" => part = value,
                "e" => base64_payload = value == "1",
                "u" => {
                    urgency = match value {
                        "0" => Some(0),
                        "1" => Some(1),
                        "2" => Some(2),
                        _ => value.parse::<u8>().ok().map(|v| v.min(2)),
                    };
                }
                "a" => {
                    action = if value.split(',').any(|v| v.trim() == "report") {
                        Some(NotificationAction::Report)
                    } else if value.split(',').any(|v| v.trim() == "focus") {
                        Some(NotificationAction::Focus)
                    } else {
                        None
                    };
                }
                "c" => {
                    close_reporting = Some(matches!(value, "1" | "true" | "yes"));
                }
                "o" => {
                    occasion = match value {
                        "unfocused" => Some(NotificationOccasion::Unfocused),
                        "invisible" => Some(NotificationOccasion::Invisible),
                        "always" => Some(NotificationOccasion::Always),
                        _ => None,
                    };
                }
                _ => {}
            }
        }
        let reply_id = id.clone().unwrap_or_else(|| "0".to_string());
        match part {
            "?" => {
                self.push_response(
                    format!(
                        "\x1b]99;i={reply_id}:p=?;a=focus,report:o=always,unfocused:u=0,1,2:p=title,body,close,alive\x1b\\"
                    )
                    .as_bytes(),
                );
                return;
            }
            "close" => {
                if let Some(id) = &id {
                    self.osc99_pending.retain(|pending| &pending.id != id);
                } else {
                    self.osc99_pending.clear();
                }
                return;
            }
            "alive" => {
                return;
            }
            _ => {}
        }
        let decoded = if base64_payload {
            if raw_payload.is_empty() {
                String::new()
            } else if let Ok(bytes) = STANDARD.decode(raw_payload) {
                String::from_utf8_lossy(&bytes).into_owned()
            } else if let Ok(bytes) = STANDARD_NO_PAD.decode(raw_payload) {
                String::from_utf8_lossy(&bytes).into_owned()
            } else {
                return;
            }
        } else {
            raw_payload.to_string()
        };
        let payload: String = decoded
            .chars()
            .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
            .collect();

        if let Some(id) = id {
            let index = match self
                .osc99_pending
                .iter()
                .position(|pending| pending.id == id)
            {
                Some(index) => index,
                None => {
                    if self.osc99_pending.len() >= 8 {
                        self.osc99_pending.remove(0);
                    }
                    self.osc99_pending.push(PendingNotification {
                        id: id.clone(),
                        event: NotificationEvent {
                            title: String::new(),
                            body: String::new(),
                            id: Some(id.clone()),
                            urgency: 1,
                            action: NotificationAction::Focus,
                            close_reporting: false,
                            occasion: NotificationOccasion::Always,
                        },
                    });
                    self.osc99_pending.len() - 1
                }
            };
            {
                let event = &mut self.osc99_pending[index].event;
                if let Some(urgency) = urgency {
                    event.urgency = urgency;
                }
                if let Some(action) = action {
                    event.action = action;
                }
                if let Some(close_reporting) = close_reporting {
                    event.close_reporting = close_reporting;
                }
                if let Some(occasion) = occasion {
                    event.occasion = occasion;
                }
                if part == "title" {
                    append_capped(&mut event.title, &payload, 256);
                } else {
                    append_capped(&mut event.body, &payload, 4096);
                }
            }
            if done {
                let pending = self.osc99_pending.remove(index);
                self.push_notification_event(pending.event);
            }
        } else {
            let event = NotificationEvent {
                title: if part == "title" {
                    payload.clone()
                } else {
                    String::new()
                },
                body: if part == "title" {
                    String::new()
                } else {
                    payload
                },
                id: None,
                urgency: urgency.unwrap_or(1),
                action: action.unwrap_or(NotificationAction::Focus),
                close_reporting: close_reporting.unwrap_or(false),
                occasion: occasion.unwrap_or(NotificationOccasion::Always),
            };
            self.push_notification_event(event);
        }
    }

    fn handle_osc5522(&mut self, rest: &str) {
        use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
        use base64::Engine as _;

        let mut kind = "";
        let mut mime = "text/plain".to_string();
        let mut id: Option<String> = None;
        let mut total: Option<usize> = None;
        let mut last = false;
        let mut payload = String::new();
        let mut payload_started = false;
        for field in rest.split(';') {
            if !payload_started {
                if let Some((key, value)) = field.split_once('=') {
                    match key {
                        "type" => {
                            kind = value;
                            continue;
                        }
                        "mime" | "m" => {
                            mime = value.to_string();
                            continue;
                        }
                        "id" => {
                            if !value.is_empty() && value.len() <= 64 {
                                id = Some(value.to_string());
                            }
                            continue;
                        }
                        "len" | "size" => {
                            total = value.parse::<usize>().ok();
                            continue;
                        }
                        "f" | "final" | "last" | "done" | "end" => {
                            last = value != "0";
                            continue;
                        }
                        "data" => {
                            payload.push_str(value);
                            payload_started = true;
                            continue;
                        }
                        _ => {}
                    }
                }
            }
            payload_started = true;
            payload.push_str(field);
        }
        let mime: String = mime
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '+' | '-' | '.'))
            .take(64)
            .collect();
        let mime = if mime.is_empty() {
            "text/plain".to_string()
        } else {
            mime
        };
        let decoded = if payload.is_empty() {
            None
        } else if let Ok(bytes) = STANDARD.decode(&payload) {
            Some(bytes)
        } else {
            STANDARD_NO_PAD.decode(&payload).ok()
        };
        const MAX_MIME_BYTES: usize = 4 * 1024 * 1024;
        match kind {
            "write" => {
                let bytes = decoded.unwrap_or_default();
                let had_payload = !payload.is_empty() || !bytes.is_empty();
                self.mime_write = Some((mime.clone(), bytes, total));
                let complete = last
                    || self
                        .mime_write
                        .as_ref()
                        .is_some_and(|(_, data, len)| match len {
                            Some(expected) => data.len() >= *expected,
                            None => had_payload,
                        });
                if complete {
                    if let Some((mime, data, _)) = self.mime_write.take() {
                        self.push_mime_write(mime, data);
                    }
                }
            }
            "wdata" => {
                let Some(bytes) = decoded else { return };
                if self.mime_write.is_none() {
                    self.mime_write = Some((mime.clone(), Vec::new(), total));
                }
                let mut flush = last;
                if let Some((_, data, len)) = &mut self.mime_write {
                    if data.len().saturating_add(bytes.len()) <= MAX_MIME_BYTES {
                        data.extend_from_slice(&bytes);
                    } else {
                        flush = true;
                    }
                    if len.is_some_and(|n| data.len() >= n) {
                        flush = true;
                    }
                }
                if flush {
                    if let Some((mime, data, _)) = self.mime_write.take() {
                        self.push_mime_write(mime, data);
                    }
                }
            }
            "read" => {
                if self.mime_clipboard_requests.len() < 4 {
                    self.mime_clipboard_requests
                        .push(MimeClipboardRequest::Read { mime, id });
                }
            }
            // `rdata` is a terminal-to-application reply; apps may echo it in
            // tests but it carries no request for the host.
            "rdata" => {}
            _ => {}
        }
    }

    fn push_mime_write(&mut self, mime: String, data: Vec<u8>) {
        const MAX_MIME_BYTES: usize = 4 * 1024 * 1024;
        if data.len() <= MAX_MIME_BYTES && self.mime_clipboard_requests.len() < 4 {
            self.mime_clipboard_requests
                .push(MimeClipboardRequest::Write { mime, data });
        }
    }

    fn handle_osc_color(&mut self, code: &str, rest: &str) {
        match code {
            "10" => {
                if rest == "?" {
                    let rgb = self.default_fg;
                    self.push_response(format!("\x1b]10;{}\x1b\\", format_rgb_osc(rgb)).as_bytes());
                } else if let Some(rgb) = parse_osc_color(rest) {
                    self.default_fg = rgb;
                }
            }
            "11" => {
                if rest == "?" {
                    let rgb = self.default_bg;
                    self.push_response(format!("\x1b]11;{}\x1b\\", format_rgb_osc(rgb)).as_bytes());
                } else if let Some(rgb) = parse_osc_color(rest) {
                    self.default_bg = rgb;
                }
            }
            "12" => {
                if rest == "?" {
                    let rgb = self.cursor_color;
                    self.push_response(format!("\x1b]12;{}\x1b\\", format_rgb_osc(rgb)).as_bytes());
                } else if let Some(rgb) = parse_osc_color(rest) {
                    self.cursor_color = rgb;
                }
            }
            "17" => {
                if rest == "?" {
                    let rgb = self.selection_bg.unwrap_or(self.base_bg);
                    self.push_response(format!("\x1b]17;{}\x1b\\", format_rgb_osc(rgb)).as_bytes());
                } else if let Some(rgb) = parse_osc_color(rest) {
                    self.selection_bg = Some(rgb);
                    self.dirty = true;
                }
            }
            "19" => {
                if rest == "?" {
                    let rgb = self.selection_fg.unwrap_or(self.base_fg);
                    self.push_response(format!("\x1b]19;{}\x1b\\", format_rgb_osc(rgb)).as_bytes());
                } else if let Some(rgb) = parse_osc_color(rest) {
                    self.selection_fg = Some(rgb);
                    self.dirty = true;
                }
            }
            "117" => {
                self.selection_bg = None;
                self.dirty = true;
            }
            "119" => {
                self.selection_fg = None;
                self.dirty = true;
            }
            _ => {}
        }
    }

    fn handle_osc_palette(&mut self, rest: &str) {
        let mut out = String::new();
        let mut parts = rest.split(';');
        while let Some(idx_str) = parts.next() {
            let Ok(idx) = idx_str.parse::<usize>() else {
                continue;
            };
            let Some(spec) = parts.next() else {
                break;
            };
            if idx >= 256 {
                continue;
            }
            if spec == "?" {
                out.push_str(&format!(
                    "\x1b]4;{};{}\x1b\\",
                    idx,
                    format_rgb_osc(self.palette[idx])
                ));
            } else if let Some(rgb) = parse_osc_color(spec) {
                self.palette[idx] = rgb;
            }
        }
        if !out.is_empty() {
            self.push_response(out.as_bytes());
        }
    }

    pub(crate) fn apc_dispatch(&mut self, bytes: &[u8]) {
        if bytes.first() == Some(&b'G') {
            let cursor = self.cursor_position();
            let absolute = self.scrolled_lines + cursor.1 as u64;
            let advance = self.graphics.handle_apc(
                bytes,
                cursor,
                absolute,
                self.cell_px,
                self.alt_active,
            );
            if let Some((cols, rows, true)) = advance {
                let cols_n = self.cols.max(1) as u64;
                let rows_n = self.rows.max(1) as u64;
                let eff_cols = (cols as u64).min(cols_n);
                let eff_rows = (rows.max(1) as u64).min(rows_n);
                let total = cursor.0 as u64 + eff_cols;
                let mut y = cursor.1 as u64 + (eff_rows - 1) + total / cols_n;
                let x = (total % cols_n) as usize;
                let overflow = y.saturating_sub(rows_n - 1).min(rows_n);
                if overflow > 0 {
                    self.scroll_up(overflow as usize);
                    y = y.saturating_sub(overflow).min(rows_n - 1);
                }
                self.set_cursor(x, y as usize);
            }
            self.dirty = true;
        }
    }

    pub(crate) fn dcs_dispatch(&mut self, bytes: &[u8]) {
        if let Some(arg) = bytes
            .strip_prefix(b"=")
            .and_then(|rest| rest.strip_suffix(b"s"))
        {
            match arg {
                b"1" => {
                    self.synchronized_output = true;
                    return;
                }
                b"0" => {
                    self.synchronized_output = false;
                    self.dirty = true;
                    self.dirty_rows.fill(true);
                    return;
                }
                _ => {}
            }
        }
        if let Some(query) = bytes.strip_prefix(b"$q") {
            // DECRQSS: report the current setting of a control function.
            match query {
                b"m" => {
                    let sgr = sgr_report(&self.active_screen().pen);
                    self.push_response(format!("\x1bP1$r{}m\x1b\\", sgr).as_bytes());
                }
                b"r" => {
                    let s = self.active_screen();
                    let top = s.scroll_top + 1;
                    let bottom = s.scroll_bottom.min(self.rows - 1) + 1;
                    self.push_response(format!("\x1bP1$r{};{}r\x1b\\", top, bottom).as_bytes());
                }
                b"s" => {
                    let (left, right) = self.horizontal_margins();
                    self.push_response(format!("\x1bP1$r{};{}s\x1b\\", left + 1, right).as_bytes());
                }
                b"\"q" => {
                    let prot = if self.active_screen().pen.attrs.protected {
                        1
                    } else {
                        0
                    };
                    self.push_response(format!("\x1bP1$r{}\"q\x1b\\", prot).as_bytes());
                }
                b"q" | b" q" => {
                    let style = match (self.cursor_shape, self.cursor_blink) {
                        (CursorShape::Block, true) => 1,
                        (CursorShape::Block, false) => 2,
                        (CursorShape::Underline, true) => 3,
                        (CursorShape::Underline, false) => 4,
                        (CursorShape::Bar, true) => 5,
                        (CursorShape::Bar, false) => 6,
                    };
                    self.push_response(format!("\x1bP1$r{} q\x1b\\", style).as_bytes());
                }
                _ => self.push_response(b"\x1bP0$r\x1b\\"),
            }
            return;
        }
        if let Some(query) = bytes.strip_prefix(b"+q") {
            // XTGETTCAP: names and values are hex encoded, one reply per name.
            for name_hex in query.split(|b| *b == b';').filter(|part| !part.is_empty()) {
                let Some(name) = decode_hex(name_hex) else {
                    self.push_response(b"\x1bP0+r\x1b\\");
                    continue;
                };
                let value = std::str::from_utf8(&name).ok().and_then(xtgettcap_value);
                match value {
                    Some(Some(value)) => {
                        self.push_response(b"\x1bP1+r");
                        self.push_response(&encode_hex(&name));
                        self.push_response(b"=");
                        self.push_response(&encode_hex(value.as_bytes()));
                        self.push_response(b"\x1b\\");
                    }
                    Some(None) => {
                        self.push_response(b"\x1bP1+r");
                        self.push_response(&encode_hex(&name));
                        self.push_response(b"\x1b\\");
                    }
                    None => {
                        self.push_response(b"\x1bP0+r");
                        self.push_response(&encode_hex(&name));
                        self.push_response(b"\x1b\\");
                    }
                }
            }
            return;
        }
        if let Some(q_pos) = bytes.iter().position(|&b| b == b'q') {
            let header = &bytes[..q_pos];
            let valid_header = header
                .iter()
                .all(|b| b.is_ascii_digit() || *b == b';');
            if valid_header {
                self.handle_sixel(bytes);
            }
        }
    }

    fn handle_sixel(&mut self, bytes: &[u8]) {
        let bg = self.default_bg;
        let Some(image) = decode_sixel(bytes, bg) else {
            return;
        };
        let cursor = self.cursor_position();
        let absolute = self.scrolled_lines + cursor.1 as u64;
        let Some(_) = self.graphics.insert_raw_placement(
            image.width,
            image.height,
            image.rgba,
            cursor,
            absolute,
            self.cell_px,
            self.alt_active,
        ) else {
            return;
        };
        let cw = self.cell_px.0.max(1) as usize;
        let ch = self.cell_px.1.max(1) as usize;
        let img_cols = (image.width as usize).div_ceil(cw).max(1);
        let img_rows = (image.height as usize).div_ceil(ch).max(1);
        if self.sixel_scrolling {
            let (cx, cy) = cursor;
            let y = (cy + img_rows - 1).min(self.rows - 1);
            let x = (cx + img_cols).min(self.cols - 1);
            self.set_cursor(x, y);
        } else {
            let mut y = cursor.1 + img_rows;
            if y >= self.rows {
                let overflow = y - (self.rows - 1);
                self.scroll_up(overflow);
                y = self.rows - 1;
            }
            self.set_cursor(0, y);
        }
        self.dirty = true;
        self.dirty_rows.fill(true);
    }

    /// Encode a key event using the current Kitty keyboard protocol stack,
    /// falling back to legacy xterm escape sequences when flags are zero.
    pub fn encode_key(&self, input: &KeyInput) -> Vec<u8> {
        let flags = self.kitty_keyboard().flags;
        let special = is_special_key(input.code);
        let has_mods = input.mods != 0;
        if flags != 0
            && ((flags & KITTY_KB_ALL_KEYS) != 0
                || has_mods
                || special
                || input.event_type != KeyEventType::Press)
        {
            // Under disambiguate-only mode the plain Enter, Tab and
            // Backspace keys keep their legacy encoding; only modified
            // presses or the "report all keys" flag use CSI-u. This matters
            // for full-screen shells like fish that enable disambiguation.
            if (flags & KITTY_KB_ALL_KEYS) == 0
                && !has_mods
                && input.event_type == KeyEventType::Press
            {
                match input.code {
                    KITTY_KEY_ENTER => return b"\r".to_vec(),
                    KITTY_KEY_TAB => return b"\t".to_vec(),
                    KITTY_KEY_BACKSPACE => return vec![0x7f],
                    _ => {}
                }
            }
            return encode_kitty_key(input, flags);
        }
        if self.modify_other_keys > 0 && has_mods {
            if let Some(seq) = encode_modify_other_keys(input) {
                return seq;
            }
        }
        if let Some(text) = &input.text {
            if !text.is_empty() && !(input.mods & (KITTY_MOD_CTRL | KITTY_MOD_ALT) != 0) {
                return text.as_bytes().to_vec();
            }
        }
        // Legacy encoding.
        let code = input.code;
        if let Some(seq) = legacy_special(code, self.app_cursor_keys, input.mods) {
            return seq;
        }
        if let Some(ch) = input.text.as_ref().and_then(|t| t.chars().next()) {
            if input.mods & KITTY_MOD_CTRL != 0 {
                if let Some(byte) = ctrl_byte(ch) {
                    return if input.mods & KITTY_MOD_ALT != 0 {
                        vec![0x1b, byte]
                    } else {
                        vec![byte]
                    };
                }
            }
            let mut out = Vec::new();
            if input.mods & KITTY_MOD_ALT != 0 {
                out.push(0x1b);
            }
            let mut buf = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
            return out;
        }
        if code >= 32 && input.mods == 0 {
            if let Some(ch) = char::from_u32(code) {
                let mut buf = [0u8; 4];
                return ch.encode_utf8(&mut buf).as_bytes().to_vec();
            }
        }
        if input.mods & KITTY_MOD_ALT != 0 {
            vec![0x1b]
        } else {
            Vec::new()
        }
    }
}

/// Parse `Pt;Pl;Pb;Pr` (1-based inclusive, zero/omitted = full extent).
fn param_rect(
    params: &[Vec<u16>],
    base: usize,
    cols: usize,
    rows: usize,
) -> Option<(usize, usize, usize, usize)> {
    if cols == 0 || rows == 0 {
        return None;
    }
    let raw = |idx: usize| -> usize {
        params
            .get(base + idx)
            .and_then(|g| g.first().copied())
            .unwrap_or(0) as usize
    };
    let top = raw(0).max(1).min(rows) - 1;
    let left = raw(1).max(1).min(cols) - 1;
    let bottom = if raw(2) == 0 {
        rows - 1
    } else {
        raw(2).min(rows) - 1
    };
    let right = if raw(3) == 0 {
        cols - 1
    } else {
        raw(3).min(cols) - 1
    };
    if bottom < top || right < left {
        return None;
    }
    Some((left, top, right, bottom))
}

fn apply_dec_attr(attrs: &mut crate::color::Attrs, code: u16, sub: u16, toggle: bool) {
    match code {
        0 if !toggle => {
            attrs.bold = false;
            attrs.dim = false;
            attrs.underline = UnderlineStyle::None;
            attrs.blink = false;
            attrs.reverse = false;
        }
        1 => attrs.bold = if toggle { !attrs.bold } else { true },
        4 => {
            let style = match sub {
                0 => UnderlineStyle::None,
                2 => UnderlineStyle::Double,
                3 => UnderlineStyle::Curly,
                4 => UnderlineStyle::Dotted,
                5 => UnderlineStyle::Dashed,
                _ => UnderlineStyle::Single,
            };
            if toggle {
                attrs.underline = if attrs.underline == UnderlineStyle::None {
                    style
                } else {
                    UnderlineStyle::None
                };
            } else {
                attrs.underline = style;
            }
        }
        5 => attrs.blink = if toggle { !attrs.blink } else { true },
        7 => attrs.reverse = if toggle { !attrs.reverse } else { true },
        21 if !toggle => attrs.underline = UnderlineStyle::Double,
        22 if !toggle => {
            attrs.bold = false;
            attrs.dim = false;
        }
        24 if !toggle => attrs.underline = UnderlineStyle::None,
        25 if !toggle => attrs.blink = false,
        27 if !toggle => attrs.reverse = false,
        _ => {}
    }
}

fn push_sgr_color(parts: &mut Vec<String>, color: Color, fg_base: u16, ext: u16) {
    match color {
        Color::Default => {}
        Color::Indexed(n) if n < 8 => parts.push((fg_base + n as u16).to_string()),
        Color::Indexed(n) if n < 16 => {
            parts.push((fg_base + 52 + (n - 8) as u16).to_string())
        }
        Color::Indexed(n) => {
            parts.push(ext.to_string());
            parts.push("5".to_string());
            parts.push(n.to_string());
        }
        Color::Rgb(r, g, b) => {
            parts.push(ext.to_string());
            parts.push("2".to_string());
            parts.push(r.to_string());
            parts.push(g.to_string());
            parts.push(b.to_string());
        }
    }
}

fn sgr_report(pen: &Pen) -> String {
    let mut parts: Vec<String> = vec!["0".to_string()];
    let a = &pen.attrs;
    if a.bold {
        parts.push("1".into());
    }
    if a.dim {
        parts.push("2".into());
    }
    if a.italic {
        parts.push("3".into());
    }
    match a.underline {
        UnderlineStyle::None => {}
        UnderlineStyle::Single => parts.push("4".into()),
        UnderlineStyle::Double => parts.push("21".into()),
        UnderlineStyle::Curly => parts.push("4:3".into()),
        UnderlineStyle::Dotted => parts.push("4:4".into()),
        UnderlineStyle::Dashed => parts.push("4:5".into()),
    }
    if a.blink {
        parts.push("5".into());
    }
    if a.reverse {
        parts.push("7".into());
    }
    if a.hidden {
        parts.push("8".into());
    }
    if a.strike {
        parts.push("9".into());
    }
    if a.overline {
        parts.push("53".into());
    }
    push_sgr_color(&mut parts, pen.fg, 30, 38);
    push_sgr_color(&mut parts, pen.bg, 40, 48);
    if pen.underline_color != Color::Default {
        push_sgr_color(&mut parts, pen.underline_color, 30, 58);
    }
    parts.join(";")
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

fn decode_hex(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let nibble = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    };
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        out.push(nibble(bytes[i])? << 4 | nibble(bytes[i + 1])?);
        i += 2;
    }
    Some(out)
}

fn encode_hex(bytes: &[u8]) -> Vec<u8> {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = Vec::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize]);
        out.push(DIGITS[(byte & 0x0f) as usize]);
    }
    out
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

fn parse_params(raw: &[u8]) -> Vec<Vec<u16>> {
    if raw.is_empty() {
        return Vec::new();
    }
    let s = String::from_utf8_lossy(raw);
    let mut out = Vec::new();
    for group in s.split(';') {
        let mut vals = Vec::new();
        for part in group.split(':') {
            let v = if part.is_empty() {
                0
            } else {
                part.parse::<u32>().unwrap_or(0).min(u16::MAX as u32) as u16
            };
            vals.push(v);
        }
        out.push(vals);
    }
    out
}

fn parse_extended_color(groups: &[Vec<u16>], index: usize, _fg: bool) -> Option<(Color, usize)> {
    let group = groups.get(index)?;
    let mode = group.get(1).copied();
    if let Some(mode) = mode {
        match mode {
            2 => {
                if group.len() >= 6 {
                    return Some((
                        Color::Rgb(group[3] as u8, group[4] as u8, group[5] as u8),
                        0,
                    ));
                }
                if group.len() >= 5 {
                    return Some((
                        Color::Rgb(group[2] as u8, group[3] as u8, group[4] as u8),
                        0,
                    ));
                }
            }
            5 => {
                if let Some(v) = group.get(2) {
                    return Some((Color::Indexed(*v as u8), 0));
                }
            }
            _ => {}
        }
    }
    // Semicolon form: 38;5;n or 38;2;r;g;b
    let mode = groups.get(index + 1)?.first().copied()?;
    match mode {
        5 => {
            let idx = groups.get(index + 2)?.first().copied()? as u8;
            Some((Color::Indexed(idx), 2))
        }
        2 => {
            let r = groups.get(index + 2)?.first().copied()? as u8;
            let g = groups.get(index + 3)?.first().copied()? as u8;
            let b = groups.get(index + 4)?.first().copied()? as u8;
            Some((Color::Rgb(r, g, b), 4))
        }
        _ => None,
    }
}

fn is_special_key(code: u32) -> bool {
    matches!(
        code,
        KITTY_KEY_ESCAPE
            | KITTY_KEY_ENTER
            | KITTY_KEY_TAB
            | KITTY_KEY_BACKSPACE
            | KITTY_KEY_INSERT
            | KITTY_KEY_DELETE
            | KITTY_KEY_LEFT
            | KITTY_KEY_RIGHT
            | KITTY_KEY_UP
            | KITTY_KEY_DOWN
            | KITTY_KEY_PAGE_UP
            | KITTY_KEY_PAGE_DOWN
            | KITTY_KEY_HOME
            | KITTY_KEY_END
    ) || (57364..=57375).contains(&code)
}

enum KittyFunctional {
    Final(u8, u16),
    Tilde(u16),
}

fn kitty_functional_key(code: u32) -> Option<KittyFunctional> {
    use KittyFunctional::{Final, Tilde};
    const TILDE_F5_F12: [u16; 8] = [15, 17, 18, 19, 20, 21, 23, 24];
    Some(match code {
        KITTY_KEY_UP => Final(b'A', 1),
        KITTY_KEY_DOWN => Final(b'B', 1),
        KITTY_KEY_RIGHT => Final(b'C', 1),
        KITTY_KEY_LEFT => Final(b'D', 1),
        KITTY_KEY_HOME => Final(b'H', 1),
        KITTY_KEY_END => Final(b'F', 1),
        KITTY_KEY_F1 => Final(b'P', 1),
        KITTY_KEY_F2 => Final(b'Q', 1),
        KITTY_KEY_F4 => Final(b'S', 1),
        KITTY_KEY_INSERT => Tilde(2),
        KITTY_KEY_DELETE => Tilde(3),
        KITTY_KEY_PAGE_UP => Tilde(5),
        KITTY_KEY_PAGE_DOWN => Tilde(6),
        code if (KITTY_KEY_F1 + 4..=KITTY_KEY_F1 + 11).contains(&code) => {
            Tilde(TILDE_F5_F12[(code - (KITTY_KEY_F1 + 4)) as usize])
        }
        _ => return None,
    })
}

fn encode_kitty_key(input: &KeyInput, flags: u8) -> Vec<u8> {
    let event_num = match input.event_type {
        KeyEventType::Press => 1,
        KeyEventType::Repeat => 2,
        KeyEventType::Release => 3,
    };
    let report_events = flags & KITTY_KB_REPORT_EVENTS != 0;
    let needs_mods = input.mods != 0 || input.event_type != KeyEventType::Press || report_events;
    let modifier_field = || -> String {
        if !needs_mods {
            return String::new();
        }
        let mut field = format!("{}", 1 + input.mods as u16);
        if report_events {
            field.push(':');
            field.push_str(&event_num.to_string());
        }
        field
    };

    // F3 is special-cased so its unmodified press is not confused with a
    // cursor position report (`CSI row ; col R`).
    if input.code == KITTY_KEY_F3 {
        if !needs_mods {
            return b"\x1b[13~".to_vec();
        }
        let mut seq = String::from("\x1b[1");
        if needs_mods {
            seq.push(';');
            seq.push_str(&modifier_field());
        }
        seq.push('R');
        return seq.into_bytes();
    }

    if let Some(functional) = kitty_functional_key(input.code) {
        return match functional {
            KittyFunctional::Final(final_byte, number) => {
                if !needs_mods {
                    vec![0x1b, b'[', final_byte]
                } else {
                    let mut seq = format!("\x1b[{number};{}", modifier_field());
                    seq.push(final_byte as char);
                    seq.into_bytes()
                }
            }
            KittyFunctional::Tilde(number) => {
                if !needs_mods {
                    format!("\x1b[{number}~").into_bytes()
                } else {
                    format!("\x1b[{number};{}~", modifier_field()).into_bytes()
                }
            }
        };
    }

    let mut seq = String::from("\x1b[");
    seq.push_str(&input.code.to_string());
    if flags & KITTY_KB_ALTERNATE_KEYS != 0
        && (input.shifted.is_some() || input.base_layout.is_some())
    {
        seq.push(':');
        if let Some(shifted) = input.shifted {
            seq.push_str(&shifted.to_string());
        }
        if let Some(base) = input.base_layout {
            seq.push(':');
            seq.push_str(&base.to_string());
        }
    }
    let mut wrote_modifiers = false;
    if needs_mods {
        seq.push(';');
        seq.push_str(&modifier_field());
        wrote_modifiers = true;
    }
    if flags & KITTY_KB_ASSOCIATED_TEXT != 0 && input.event_type != KeyEventType::Release {
        if let Some(text) = &input.text {
            if !text.is_empty() {
                if !wrote_modifiers {
                    seq.push_str(if report_events { ";1:1" } else { ";1" });
                }
                seq.push(';');
                for (i, ch) in text.chars().enumerate() {
                    if i > 0 {
                        seq.push(':');
                    }
                    seq.push_str(&(ch as u32).to_string());
                }
            }
        }
    }
    seq.push('u');
    seq.into_bytes()
}

fn encode_modify_other_keys(input: &KeyInput) -> Option<Vec<u8>> {
    if input.event_type == KeyEventType::Release {
        return None;
    }
    let mods = input.mods;
    let mut bits = 0u8;
    if mods & KITTY_MOD_SHIFT != 0 {
        bits |= 1;
    }
    if mods & KITTY_MOD_ALT != 0 {
        bits |= 2;
    }
    if mods & KITTY_MOD_CTRL != 0 {
        bits |= 4;
    }
    if mods & (KITTY_MOD_SUPER | KITTY_MOD_META | KITTY_MOD_HYPER) != 0 {
        bits |= 8;
    }
    if bits == 0 {
        return None;
    }
    let basic_special = matches!(
        input.code,
        KITTY_KEY_ESCAPE | KITTY_KEY_ENTER | KITTY_KEY_TAB | KITTY_KEY_BACKSPACE
    );
    let text_char = input.text.as_ref().and_then(|t| t.chars().next());
    let non_plain_mod = mods & (KITTY_MOD_CTRL | KITTY_MOD_ALT | KITTY_MOD_SUPER | KITTY_MOD_META | KITTY_MOD_HYPER) != 0;
    let ambiguous_printable = text_char.is_some_and(|c| !c.is_control()) && non_plain_mod;
    if !basic_special && !ambiguous_printable {
        return None;
    }
    let key = if input.code != 0 {
        input.code
    } else {
        text_char? as u32
    };
    Some(format!("\x1b[27;{};{}~", 1 + bits, key).into_bytes())
}

fn ctrl_byte(ch: char) -> Option<u8> {
    match ch {
        'a'..='z' => Some(ch as u8 - b'a' + 1),
        'A'..='Z' => Some(ch as u8 - b'A' + 1),
        '@' | ' ' | '2' => Some(0x00),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '/' | '7' => Some(0x1f),
        '8' | '?' => Some(0x7f),
        _ => None,
    }
}

fn legacy_special(code: u32, app_cursor: bool, mods: u8) -> Option<Vec<u8>> {
    let modifier = 1 + mods as u16;
    // Tilde-style keys (Insert/Delete/PageUp/PageDown/F5..F12).
    let tilde = match code {
        KITTY_KEY_INSERT => Some(2),
        KITTY_KEY_DELETE => Some(3),
        KITTY_KEY_PAGE_UP => Some(5),
        KITTY_KEY_PAGE_DOWN => Some(6),
        57368 => Some(15),
        57369 => Some(17),
        57370 => Some(18),
        57371 => Some(19),
        57372 => Some(20),
        57373 => Some(21),
        57374 => Some(23),
        57375 => Some(24),
        _ => None,
    };
    if let Some(number) = tilde {
        return Some(if mods == 0 {
            format!("\x1b[{number}~").into_bytes()
        } else {
            format!("\x1b[{number};{modifier}~").into_bytes()
        });
    }
    // SS3-style keys: F1..F4 and cursor/home/end in application mode.
    let final_byte = match code {
        57364 => b'P',
        57365 => b'Q',
        57366 => b'R',
        57367 => b'S',
        KITTY_KEY_UP => b'A',
        KITTY_KEY_DOWN => b'B',
        KITTY_KEY_RIGHT => b'C',
        KITTY_KEY_LEFT => b'D',
        KITTY_KEY_HOME => b'H',
        KITTY_KEY_END => b'F',
        _ => return None,
    };
    let is_function_key = (57364..=57367).contains(&code);
    if mods != 0 {
        let mut out = format!("\x1b[1;{modifier}").into_bytes();
        out.push(final_byte);
        Some(out)
    } else if app_cursor || is_function_key {
        Some(vec![0x1b, b'O', final_byte])
    } else {
        Some(vec![0x1b, b'[', final_byte])
    }
}

fn sanitize_notification(input: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    for ch in input.chars() {
        if count >= max_chars {
            break;
        }
        if ch == '\n' || ch == '\t' || !ch.is_control() {
            out.push(ch);
            count += 1;
        }
    }
    out.trim().to_string()
}

fn append_capped(target: &mut String, text: &str, max_chars: usize) {
    let mut count = target.chars().count();
    for ch in text.chars() {
        if count >= max_chars {
            break;
        }
        target.push(ch);
        count += 1;
    }
}

fn parse_osc_color(spec: &str) -> Option<Rgb> {
    let spec = spec.trim();
    if let Some(hex) = spec.strip_prefix('#') {
        if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some([r, g, b]);
        }
        if spec == "#?" {
            return None;
        }
    }
    if let Some(rest) = spec.strip_prefix("rgb:") {
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() == 3 {
            let scale = |s: &str| -> Option<u8> {
                if s.is_empty() || s.len() > 4 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                let value = u32::from_str_radix(s, 16).ok()?;
                let max = (1u32 << (4 * s.len())) - 1;
                Some(((value * 255 + max / 2) / max) as u8)
            };
            return Some([scale(parts[0])?, scale(parts[1])?, scale(parts[2])?]);
        }
    }
    None
}

fn format_rgb_osc(rgb: Rgb) -> String {
    format!(
        "rgb:{:04x}/{:04x}/{:04x}",
        rgb[0] as u16 * 257,
        rgb[1] as u16 * 257,
        rgb[2] as u16 * 257
    )
}

fn percent_decode(s: &str) -> String {
    fn hex(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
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
