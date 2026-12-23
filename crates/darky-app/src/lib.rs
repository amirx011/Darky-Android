//! Darky — native GPU terminal app (winit + wgpu + darky-term).

#[cfg(target_os = "android")]
mod android;
mod appearance;
mod helper_proto;
mod hints;
mod i18n;
mod icons;
mod integrations;
mod rc;
mod ui;
mod unicode_picker;
mod zmodem;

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
use darky_render::theme::{
    is_valid_mode, next_osc52_read_policy, resolve_theme, COLOR_THEMES,
};
use darky_render::{configure_surface, hex_to_rgb, presets, Config, PresetFile, Renderer, Scene};
use darky_term::terminal::{
    KITTY_KB_ALL_KEYS, KITTY_KB_REPORT_EVENTS, KITTY_KEY_BACKSPACE,
    KITTY_KEY_CAPS_LOCK, KITTY_KEY_DELETE, KITTY_KEY_DOWN, KITTY_KEY_END, KITTY_KEY_ENTER,
    KITTY_KEY_ESCAPE, KITTY_KEY_F1, KITTY_KEY_HOME, KITTY_KEY_INSERT,
    KITTY_KEY_ISO_LEVEL5_SHIFT, KITTY_KEY_LEFT, KITTY_KEY_LEFT_ALT, KITTY_KEY_LEFT_CONTROL,
    KITTY_KEY_LEFT_HYPER, KITTY_KEY_LEFT_META, KITTY_KEY_LEFT_SHIFT, KITTY_KEY_LEFT_SUPER,
    KITTY_KEY_MENU, KITTY_KEY_MEDIA_FAST_FORWARD, KITTY_KEY_MEDIA_PAUSE, KITTY_KEY_MEDIA_PLAY,
    KITTY_KEY_MEDIA_PLAY_PAUSE, KITTY_KEY_MEDIA_RECORD,
    KITTY_KEY_MEDIA_REWIND, KITTY_KEY_MEDIA_STOP, KITTY_KEY_MEDIA_TRACK_NEXT,
    KITTY_KEY_MEDIA_TRACK_PREVIOUS, KITTY_KEY_NUM_LOCK, KITTY_KEY_PAGE_DOWN, KITTY_KEY_PAGE_UP,
    KITTY_KEY_PAUSE, KITTY_KEY_PRINT_SCREEN, KITTY_KEY_RIGHT, KITTY_KEY_RIGHT_ALT,
    KITTY_KEY_RIGHT_CONTROL, KITTY_KEY_RIGHT_HYPER, KITTY_KEY_RIGHT_META, KITTY_KEY_RIGHT_SHIFT,
    KITTY_KEY_RIGHT_SUPER, KITTY_KEY_SCROLL_LOCK, KITTY_KEY_TAB, KITTY_KEY_UP, KITTY_MOD_ALT,
    KITTY_MOD_CTRL, KITTY_MOD_SHIFT, KITTY_MOD_SUPER,
};
use darky_term::{
    ClipboardRequest, CursorShape, Image, KeyEventType, KeyInput, Line,
    MimeClipboardRequest, MouseEncoding, MouseMode, NotificationEvent, NotificationOccasion,
    PointerShape, Rgb, ShellMark, Terminal, WindowOp,
};
use i18n::{detect_lang, fmt_arg, fmt_num, messages, Lang};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use ui::{
    compute_layout, FrameBuilder, FrameOverlays, HintBadge, HintsOverlay, HitAction, HitBox,
    Insets, Layout, ListOverlay, ListOverlayItem, MeasureCache, MobileKey, PaletteOverlay,
    PaneView, Rect, SearchMatch, SearchOverlay, SelectionHandle, SliderKind, SplitHandleUi,
    UiState,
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
const SCROLLBACK_LINES: usize = 10_000;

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

/// Target pane indices for `send_active`, skipping read-only panes and panes
/// without a PTY. `tabs` entries are `(tab_id, group, has_pty, read_only)`.
fn broadcast_target_indices(
    tabs: &[(usize, usize, bool, bool)],
    active: usize,
    mode: &BroadcastMode,
) -> Vec<usize> {
    let active_group = tabs.get(active).map(|tab| tab.1);
    tabs.iter()
        .enumerate()
        .filter(|(index, tab)| {
            let selected = match mode {
                BroadcastMode::Off => *index == active,
                BroadcastMode::CurrentGroupPanes => Some(tab.1) == active_group,
                BroadcastMode::AllTabs => true,
                BroadcastMode::Custom(ids) => ids.contains(&tab.0),
            };
            selected && !tab.3 && tab.2
        })
        .map(|(index, _)| index)
        .collect()
}

/// Update a tab's flow-paused state for Ctrl+S (0x13) / Ctrl+Q (0x11). Only
/// Ctrl+S with IXON enabled on the PTY line discipline pauses output.
fn flow_control_transition(data: &[u8], ixon: bool) -> Option<bool> {
    if data.contains(&0x13) && ixon {
        Some(true)
    } else if data.contains(&0x11) {
        Some(false)
    } else {
        None
    }
}

fn finish_notice_messages(title: &str, code: Option<i32>) -> (String, String) {
    let title = format!("Command finished in {title}");
    let body = match code {
        Some(code) => format!("Exit code {code}"),
        None => "Command finished".to_string(),
    };
    (title, body)
}

fn bell_notification_messages(title: &str) -> (String, String) {
    (format!("Bell in {title}"), "The terminal rang the bell".to_string())
}

fn activity_notification_messages(title: &str) -> (String, String) {
    (
        format!("Activity in {title}"),
        "New output arrived in a monitored tab".to_string(),
    )
}

fn silence_notification_messages(title: &str, secs: u64) -> (String, String) {
    (
        format!("Tab '{title}' has been silent for {secs}s"),
        "Monitored tab produced no output".to_string(),
    )
}

fn effective_tab_title(custom_title: Option<&str>, fallback: &str) -> String {
    custom_title
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

fn tab_display_title(tab: &Tab) -> String {
    effective_tab_title(tab.custom_title.as_deref(), &tab.title)
}

/// Whether a monitored tab has been silent for its configured duration.
fn silence_due(last_output_at: Instant, secs: u64, notified: bool, now: Instant) -> bool {
    !notified && now.saturating_duration_since(last_output_at) >= Duration::from_secs(secs)
}

fn next_silence_monitor(current: Option<u64>) -> Option<u64> {
    match current {
        None => Some(10),
        Some(10) => Some(30),
        Some(30) => Some(60),
        _ => None,
    }
}

/// Whether a background tab should post an activity alert for new output.
fn activity_alert_due(
    index: usize,
    active_index: usize,
    monitor_activity: bool,
    has_unread_activity: bool,
) -> bool {
    index != active_index && monitor_activity && !has_unread_activity
}

/// Most recent OSC 133 `D` marker among the newly arrived shell marks.
fn new_finish_mark(marks: &[ShellMark], seen: usize) -> Option<Option<i32>> {
    let start = if marks.len() < seen { 0 } else { seen };
    marks[start..]
        .iter()
        .rev()
        .find(|mark| mark.kind == 'D')
        .map(|mark| mark.exit_code)
}

/// Visual bell state `(badge, flash)` for a tab that just rang.
fn bell_visual_state(active: bool, mode: BellMode) -> (bool, bool) {
    (!active, active && mode == BellMode::Visual)
}

/// Whether a bell should also post a system notification.
fn bell_notifies(focused: bool) -> bool {
    !focused
}

const TAB_COLORS: [Option<Rgb>; 6] = [
    Some([245, 158, 11]),
    Some([96, 165, 250]),
    Some([192, 132, 252]),
    Some([74, 222, 128]),
    Some([251, 113, 133]),
    None,
];

fn next_tab_color(current: Option<Rgb>) -> Option<Rgb> {
    let index = match current {
        None => 0,
        Some(color) => TAB_COLORS
            .iter()
            .position(|candidate| *candidate == Some(color))
            .map(|i| (i + 1) % TAB_COLORS.len())
            .unwrap_or(0),
    };
    TAB_COLORS[index]
}

/// Resolve a Konsole-style theme name (`blue`, `blue-light`, or a custom
/// preset key) to its base colour and optional forced appearance mode.
fn resolve_profile_theme(theme: &str, presets: &PresetFile) -> Option<(String, Option<&'static str>)> {
    let theme = theme.trim();
    if theme.is_empty() {
        return None;
    }
    let base = theme.strip_suffix("-light").unwrap_or(theme);
    if !COLOR_THEMES.contains(&base) && !presets.themes.contains_key(theme) {
        return None;
    }
    let mode = if theme.ends_with("-light") {
        Some("light")
    } else if presets.themes.contains_key(theme) {
        Some("dark")
    } else {
        None
    };
    Some((base.to_string(), mode))
}

fn parse_hex_color(value: &str) -> Option<Rgb> {
    let value = value.trim().trim_start_matches('#');
    if value.is_empty() || !value.is_ascii() {
        return None;
    }
    let parse = |s: &str| u8::from_str_radix(s, 16).ok();
    if value.len() >= 6 {
        Some([
            parse(&value[0..2])?,
            parse(&value[2..4])?,
            parse(&value[4..6])?,
        ])
    } else if value.len() == 3 {
        Some([
            parse(&value[0..1])? * 17,
            parse(&value[1..2])? * 17,
            parse(&value[2..3])? * 17,
        ])
    } else {
        None
    }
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

type PtyQueue = Arc<Mutex<VecDeque<(usize, PtyEvent)>>>;
type ShellInstallSlot = Arc<Mutex<Option<(String, Result<std::path::PathBuf, String>)>>>;
type StarshipInstallSlot = Arc<Mutex<Option<Result<std::path::PathBuf, String>>>>;

/// Pixels scrolled per wheel notch in the settings panel.
const SETTINGS_WHEEL_STEP: f32 = 96.0;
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

/// Next scroll offset for the settings panel. Kept pure so the speed and
/// clamping rules are covered by unit tests.
fn settings_scroll_target(current: f32, delta_lines: f32, scale: f32, max: f32) -> f32 {
    (current - delta_lines * SETTINGS_WHEEL_STEP * scale).clamp(0.0, max.max(0.0))
}

/// Scroll the settings panel by a raw pixel drag (touch or touchpad).
/// Positive `delta_y` moves the finger down and therefore scrolls content up.
fn settings_scroll_by_pixels(current: f32, delta_y: f32, max: f32) -> f32 {
    let max = if max.is_finite() { max.max(0.0) } else { 0.0 };
    let next = current - delta_y;
    if next.is_finite() {
        next.clamp(0.0, max)
    } else {
        current.clamp(0.0, max)
    }
}

/// Map a winit wheel/touchpad event to a settings scroll offset. Line
/// deltas keep the DPI-aware notch step; pixel deltas track the content 1:1
/// instead of being amplified through the wheel-line conversion.
fn settings_scroll_from_delta(current: f32, delta: MouseScrollDelta, scale: f32, max: f32) -> f32 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => settings_scroll_target(current, y, scale, max),
        MouseScrollDelta::PixelDelta(pos) => settings_scroll_by_pixels(current, pos.y as f32, max),
        _ => current.clamp(0.0, max.max(0.0)),
    }
}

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
    bell_flash_until: Option<Instant>,
    read_only: bool,
    custom_title: Option<String>,
    tab_color: Option<Rgb>,
    flow_paused: bool,
    /// Number of OSC 133 marks already inspected for finish monitors.
    seen_shell_marks: usize,
    /// Held-back PTY tail that may begin a split ZModem marker.
    zmodem_tail: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SplitAxis {
    Columns,
    Rows,
}

#[derive(Clone, Debug)]
enum SplitNode {
    Leaf {
        tab: usize,
    },
    Split {
        axis: SplitAxis,
        ratio: f32,
        first: Box<SplitNode>,
        second: Box<SplitNode>,
    },
}

impl SplitNode {
    fn contains(&self, tab: usize) -> bool {
        match self {
            SplitNode::Leaf { tab: t } => *t == tab,
            SplitNode::Split { first, second, .. } => first.contains(tab) || second.contains(tab),
        }
    }

    fn collect(
        &self,
        area: Rect,
        gap: f32,
        rects: &mut Vec<(usize, Rect)>,
        handles: &mut Vec<SplitHandleUi>,
        path: Vec<bool>,
    ) {
        match self {
            SplitNode::Leaf { tab } => rects.push((*tab, area)),
            SplitNode::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let ratio = ratio.clamp(0.1, 0.9);
                let (a, b, divider) = match axis {
                    SplitAxis::Columns => {
                        let first_w = ((area.w - gap) * ratio).max(1.0);
                        let second_w = (area.w - gap - first_w).max(1.0);
                        (
                            Rect::new(area.x, area.y, first_w, area.h),
                            Rect::new(area.x + first_w + gap, area.y, second_w, area.h),
                            Rect::new(area.x + first_w, area.y, gap, area.h),
                        )
                    }
                    SplitAxis::Rows => {
                        let first_h = ((area.h - gap) * ratio).max(1.0);
                        let second_h = (area.h - gap - first_h).max(1.0);
                        (
                            Rect::new(area.x, area.y, area.w, first_h),
                            Rect::new(area.x, area.y + first_h + gap, area.w, second_h),
                            Rect::new(area.x, area.y + first_h, area.w, gap),
                        )
                    }
                };
                handles.push(SplitHandleUi {
                    path: path.clone(),
                    columns: *axis == SplitAxis::Columns,
                    area,
                    rect: divider,
                });
                let mut first_path = path.clone();
                first_path.push(false);
                first.collect(a, gap, rects, handles, first_path);
                let mut second_path = path;
                second_path.push(true);
                second.collect(b, gap, rects, handles, second_path);
            }
        }
    }

    fn replace_leaf(&mut self, tab: usize, replacement: SplitNode) -> bool {
        match self {
            SplitNode::Leaf { tab: t } => {
                if *t == tab {
                    *self = replacement;
                    true
                } else {
                    false
                }
            }
            SplitNode::Split { first, second, .. } => {
                first.replace_leaf(tab, replacement.clone())
                    || second.replace_leaf(tab, replacement)
            }
        }
    }

    fn remove_tab(self, tab: usize) -> Option<SplitNode> {
        match self {
            SplitNode::Leaf { tab: t } => {
                if t == tab {
                    None
                } else {
                    Some(SplitNode::Leaf { tab: t })
                }
            }
            SplitNode::Split {
                axis,
                ratio,
                first,
                second,
            } => match (first.remove_tab(tab), second.remove_tab(tab)) {
                (Some(a), Some(b)) => Some(SplitNode::Split {
                    axis,
                    ratio,
                    first: Box::new(a),
                    second: Box::new(b),
                }),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            },
        }
    }

    /// Reset every split in the tree to an even 50/50 ratio.
    fn equalize(&mut self) {
        match self {
            SplitNode::Leaf { .. } => {}
            SplitNode::Split {
                ratio,
                first,
                second,
                ..
            } => {
                *ratio = 0.5;
                first.equalize();
                second.equalize();
            }
        }
    }

    /// Flip Columns <-> Rows along the path to `tab`.
    fn rotate_axis(&mut self, tab: usize) {
        if let SplitNode::Split {
            axis,
            first,
            second,
            ..
        } = self
        {
            if first.contains(tab) {
                first.rotate_axis(tab);
                *axis = match axis {
                    SplitAxis::Columns => SplitAxis::Rows,
                    SplitAxis::Rows => SplitAxis::Columns,
                };
            } else if second.contains(tab) {
                second.rotate_axis(tab);
                *axis = match axis {
                    SplitAxis::Columns => SplitAxis::Rows,
                    SplitAxis::Rows => SplitAxis::Columns,
                };
            }
        }
    }

    /// Exchange the positions of two leaves without dropping either pane.
    fn swap_tabs(&mut self, a: usize, b: usize) {
        match self {
            SplitNode::Leaf { tab } => {
                if *tab == a {
                    *tab = b;
                } else if *tab == b {
                    *tab = a;
                }
            }
            SplitNode::Split { first, second, .. } => {
                first.swap_tabs(a, b);
                second.swap_tabs(a, b);
            }
        }
    }

    fn set_ratio(&mut self, path: &[bool], ratio: f32) {
        let Some((&head, tail)) = path.split_first() else {
            if let SplitNode::Split { ratio: r, .. } = self {
                *r = ratio.clamp(0.1, 0.9);
            }
            return;
        };
        if let SplitNode::Split { first, second, .. } = self {
            if head {
                second.set_ratio(tail, ratio);
            } else {
                first.set_ratio(tail, ratio);
            }
        }
    }

    fn leaf_tabs(&self, out: &mut Vec<usize>) {
        match self {
            SplitNode::Leaf { tab } => out.push(*tab),
            SplitNode::Split { first, second, .. } => {
                first.leaf_tabs(out);
                second.leaf_tabs(out);
            }
        }
    }

    fn to_json(&self, tab_ids: &[usize]) -> serde_json::Value {
        match self {
            SplitNode::Leaf { tab } => {
                let index = tab_ids.iter().position(|id| id == tab).unwrap_or(0);
                serde_json::json!({ "leaf": index })
            }
            SplitNode::Split {
                axis,
                ratio,
                first,
                second,
            } => serde_json::json!({
                "axis": if *axis == SplitAxis::Columns { "columns" } else { "rows" },
                "ratio": ratio,
                "first": first.to_json(tab_ids),
                "second": second.to_json(tab_ids),
            }),
        }
    }

    fn from_json(value: &serde_json::Value, tab_ids: &[usize]) -> Option<SplitNode> {
        let obj = value.as_object()?;
        if let Some(index) = obj.get("leaf").and_then(|v| v.as_u64()) {
            let tab = *tab_ids.get(index as usize)?;
            return Some(SplitNode::Leaf { tab });
        }
        let axis = match obj.get("axis").and_then(|v| v.as_str())? {
            "columns" => SplitAxis::Columns,
            "rows" => SplitAxis::Rows,
            _ => return None,
        };
        let ratio = obj.get("ratio").and_then(|v| v.as_f64()).unwrap_or(0.5) as f32;
        let first = Box::new(SplitNode::from_json(obj.get("first")?, tab_ids)?);
        let second = Box::new(SplitNode::from_json(obj.get("second")?, tab_ids)?);
        Some(SplitNode::Split {
            axis,
            ratio,
            first,
            second,
        })
    }
}

struct PendingGroup<'a> {
    cwds: Vec<Option<String>>,
    active: usize,
    split: Option<&'a serde_json::Value>,
}

#[derive(Clone)]
struct SplitDrag {
    path: Vec<bool>,
    axis: SplitAxis,
    area: Rect,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExportFormat {
    Txt,
    Html,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListMode {
    Snippets,
    SshHosts,
    Unicode,
}

#[derive(Clone, Debug)]
struct ListEntry {
    label: String,
    sub: String,
    value: String,
    auto_enter: bool,
    /// Direct argument vector (SSH bookmarks) used instead of typing `value`.
    argv: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
enum ListAction {
    Send { text: String, enter: bool },
    Ssh { label: String, argv: Vec<String> },
    InsertGlyph(String),
    CopyGlyph(String),
}

fn list_action(mode: ListMode, entry: &ListEntry, copy: bool) -> ListAction {
    match mode {
        ListMode::Snippets => ListAction::Send {
            text: entry.value.clone(),
            enter: entry.auto_enter,
        },
        ListMode::SshHosts => match entry.argv.clone() {
            Some(argv) => ListAction::Ssh {
                label: entry.label.clone(),
                argv,
            },
            None => ListAction::Send {
                text: entry.value.clone(),
                enter: true,
            },
        },
        ListMode::Unicode => {
            if copy {
                ListAction::CopyGlyph(entry.value.clone())
            } else {
                ListAction::InsertGlyph(entry.value.clone())
            }
        }
    }
}

fn hint_pick_for(
    matches: &[hints::HintMatch],
    filter: &str,
    picked: Option<usize>,
) -> Option<usize> {
    if filter.is_empty() {
        return None;
    }
    if let Some(index) = matches.iter().position(|hint| hint.label == filter) {
        return Some(index);
    }
    let keep = picked.is_some_and(|index| {
        matches
            .get(index)
            .is_some_and(|hint| hint.label.starts_with(filter))
    });
    keep.then_some(picked.unwrap())
}

fn hint_target_for(
    matches: &[hints::HintMatch],
    filter: &str,
    picked: Option<usize>,
) -> Option<usize> {
    if let Some(index) = picked {
        if let Some(hint) = matches.get(index) {
            if filter.is_empty() || hint.label.starts_with(filter) {
                return Some(index);
            }
        }
    }
    if filter.is_empty() {
        return None;
    }
    if let Some(index) = matches.iter().position(|hint| hint.label == filter) {
        return Some(index);
    }
    let mut candidates = matches
        .iter()
        .enumerate()
        .filter(|(_, hint)| hint.label.starts_with(filter));
    let (index, _) = candidates.next()?;
    if candidates.next().is_none() {
        Some(index)
    } else {
        None
    }
}

const KEYBAR_PAGES: u8 = 3;

fn keybar_swipe_page(page: u8, delta: i32) -> u8 {
    (page as i32 + delta).rem_euclid(KEYBAR_PAGES as i32) as u8
}

fn encode_mobile_key_bytes(
    terminal: &Terminal,
    code: u32,
    text: Option<String>,
    mods: u8,
) -> Vec<u8> {
    let flags = terminal.kitty_keyboard_flags();
    let input = KeyInput {
        code,
        shifted: None,
        base_layout: None,
        text,
        mods,
        event_type: KeyEventType::Press,
        keypad: false,
    };
    let mut bytes = terminal.encode_key(&input);
    if flags & KITTY_KB_REPORT_EVENTS != 0 {
        let release = KeyInput {
            code,
            shifted: None,
            base_layout: None,
            text: None,
            mods,
            event_type: KeyEventType::Release,
            keypad: false,
        };
        bytes.extend_from_slice(&terminal.encode_key(&release));
    }
    bytes
}

fn collect_pane_rects(
    tree: &SplitNode,
    active_id: usize,
    term_area: Rect,
    gap: f32,
    zoomed: bool,
) -> (Vec<(usize, Rect)>, Vec<SplitHandleUi>) {
    let mut rects = Vec::new();
    let mut handles = Vec::new();
    tree.collect(term_area, gap, &mut rects, &mut handles, Vec::new());
    if zoomed {
        // Zoom shows only the active pane full-area; siblings stay alive in
        // the split tree and return on unzoom.
        return (vec![(active_id, term_area)], Vec::new());
    }
    (rects, handles)
}

fn list_selection_step(current: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        0
    } else {
        (current as isize + delta).rem_euclid(len as isize) as usize
    }
}

fn list_entries_for(
    mode: ListMode,
    raw_query: &str,
    data: &snippets::SnippetsFile,
    ssh_config_hosts: &[snippets::SshHost],
) -> Vec<ListEntry> {
    let query = raw_query.trim().to_lowercase();
    let mut entries: Vec<ListEntry> = match mode {
        ListMode::Snippets => data
            .snippets
            .iter()
            .map(|snippet| ListEntry {
                label: snippet.name.clone(),
                sub: if snippet.group.trim().is_empty() {
                    snippet.command.clone()
                } else {
                    format!("{}  ·  {}", snippet.group.trim(), snippet.command)
                },
                value: snippet.command.clone(),
                auto_enter: snippet.auto_enter,
                argv: None,
            })
            .collect(),
        ListMode::SshHosts => {
            let mut hosts = data.ssh_hosts.clone();
            for host in ssh_config_hosts {
                if !hosts.iter().any(|existing| existing.name == host.name) {
                    hosts.push(host.clone());
                }
            }
            hosts
                .into_iter()
                .map(|host| {
                    let command = host.command();
                    let argv = host.argv();
                    ListEntry {
                        label: host.name,
                        sub: command.clone(),
                        value: command,
                        auto_enter: true,
                        argv: Some(argv),
                    }
                })
                .collect()
        }
        ListMode::Unicode => {
            let mut list = Vec::new();
            if let Some(ch) = unicode_picker::parse_codepoint_entry(raw_query.trim()) {
                let glyph = ch.to_string();
                if !ch.is_control()
                    && !unicode_picker::UNICODE_TABLE
                        .iter()
                        .any(|entry| entry.glyph == glyph)
                {
                    let cp = ch as u32;
                    list.push(ListEntry {
                        label: format!("{}  U+{:04X}", glyph, cp),
                        sub: format!("U+{:04X}", cp),
                        value: glyph,
                        auto_enter: false,
                        argv: None,
                    });
                }
            }
            for entry in unicode_picker::search(raw_query.trim()) {
                let cp = entry.glyph.chars().next().map(|c| c as u32).unwrap_or(0);
                list.push(ListEntry {
                    label: format!("{}  {}", entry.glyph, entry.name),
                    sub: format!("U+{:04X}", cp),
                    value: entry.glyph.to_string(),
                    auto_enter: false,
                    argv: None,
                });
            }
            list
        }
    };
    if mode != ListMode::Unicode && !query.is_empty() {
        entries.retain(|entry| {
            entry.label.to_lowercase().contains(&query)
                || entry.sub.to_lowercase().contains(&query)
                || entry.value.to_lowercase().contains(&query)
        });
    }
    entries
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
    pty_events: PtyQueue,
    shell_install_slot: ShellInstallSlot,
    starship_install_slot: StarshipInstallSlot,
    starship_installing: bool,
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
    /// Kitty OSC 99 notification id -> originating tab id.
    notification_tabs: BTreeMap<String, usize>,
    /// Whether the app window currently has focus (used for OSC 99 occasion).
    focused: bool,
    modifiers: ModifiersState,
    save_deadline: Option<Instant>,
    save_dirty: bool,
    sync_started: Option<Instant>,
    next_cwd_poll: Instant,
    last_input: Instant,
    last_drawn_blink_phase: bool,
    toast_until: Option<Instant>,
    selection_drag: bool,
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
    /// System-bar bottom inset observed while the IME was hidden (Android).
    #[cfg(target_os = "android")]
    ime_base_bottom: Option<f32>,
    /// Current immersive (fullscreen) state on Android.
    #[cfg(target_os = "android")]
    immersive: bool,
    /// Fractional rows left over from touchpad / smooth wheel scrolling.
    scroll_remainder: f32,
    config_stamp: Option<(SystemTime, u64)>,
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
    last_ctrl_tap: Option<Instant>,
    last_alt_tap: Option<Instant>,
    /// Active ZModem relay, if any.
    zmodem: Option<zmodem::ZmodemBridge>,
    /// Pending Android file-picker result for a ZModem upload.
    zmodem_pick: Option<ZmodemPick>,
    /// Last pointer icon id sent to Android (avoids repeated JNI calls).
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    last_pointer_icon: Option<i32>,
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
    /// Touch started inside the mobile keybar.
    keybar: bool,
    /// A horizontal keybar swipe already changed the page.
    keybar_swiped: bool,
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

fn new_tab_size(
    active: Option<(usize, usize)>,
    last_cols: usize,
    last_rows: usize,
) -> (usize, usize) {
    let (cols, rows) = active.unwrap_or((last_cols, last_rows));
    (cols.max(2), rows.max(2))
}

fn split_pane_size(cols: usize, rows: usize, axis: SplitAxis) -> (usize, usize) {
    let cols = cols.max(4);
    let rows = rows.max(4);
    match axis {
        SplitAxis::Columns => ((cols / 2).max(2), rows),
        SplitAxis::Rows => (cols, (rows / 2).max(2)),
    }
}

fn config_stamp() -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(app_config::config_path()).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn effective_mono(config: &Config) -> String {
    let name = config.font_family.trim();
    if name.is_empty() {
        "monospace".to_string()
    } else {
        name.to_string()
    }
}

fn cursor_shape_from_config(style: &str) -> CursorShape {
    match style {
        "bar" => CursorShape::Bar,
        "underline" => CursorShape::Underline,
        _ => CursorShape::Block,
    }
}

fn theme_rgb(hex: &str) -> Rgb {
    hex_to_rgb(hex)
}

fn directory_title(path: &str) -> String {
    let clean = path.trim_end_matches(['/', '\\']);
    if clean.is_empty() {
        return "/".to_string();
    }
    clean
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("/")
        .to_string()
}

/// Ceiling for decoded background images to keep phone memory bounded.
const MAX_BACKGROUND_PIXELS: usize = 64 * 1024 * 1024;
const MAX_BACKGROUND_DIM: u32 = 8192;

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

fn load_background_png(path: &str) -> Result<(u32, u32, Vec<u8>), String> {
    let bytes = std::fs::read(path).map_err(|err| format!("{path}: {err}"))?;
    decode_background_png(&bytes).ok_or_else(|| format!("{path}: unsupported or oversized PNG"))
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

fn logo_image(id: u32, bytes: &[u8]) -> Option<Image> {
    let (width, height, pixels) = decode_png_rgba(bytes)?;
    Some(Image {
        id,
        width,
        height,
        generation: 0,
        pixels,
        frames: Vec::new(),
        anim_state: darky_term::AnimState::Stopped,
        root_pixels: None,
        root_gap_ms: 100,
        displayed_frame: 0,
        loading_next_tick: None,
    })
}

fn window_icon() -> Option<Icon> {
    let (width, height, rgba) =
        decode_png_rgba(include_bytes!("../../../assets/icons/128x128.png"))?;
    let icon: Icon = RgbaIcon::new(rgba, width, height).ok()?.into();
    Some(icon)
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
        let now = Instant::now();
        let config_stamp = config_stamp();

        let save_dirty = false;

        let window_icon_sources = icons::WindowIconSources::load();
        let mut ui = UiState::default();
        ui.window_icons = window_icon_sources.availability();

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
        let window_icon_generation = 1;
        logos.extend(window_icon_sources.images(icon_fg, icon_bg, window_icon_generation));
        #[cfg(target_os = "android")]
        crate::android::set_event_proxy(proxy.clone());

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
            pty_events: Arc::new(Mutex::new(VecDeque::new())),
            shell_install_slot: Arc::new(Mutex::new(None)),
            starship_install_slot: Arc::new(Mutex::new(None)),
            starship_installing: false,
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
            window_icon_generation,
            clipboard: Clipboard::new().ok(),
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
            sync_started: None,
            next_cwd_poll: now + Duration::from_millis(450),
            last_input: now,
            last_drawn_blink_phase: true,
            toast_until: None,
            selection_drag: false,
            selection_drag_keep: false,
            selection_handle_drag: None,
            mouse_button_down: None,
            last_mouse_cell: None,
            last_click: None,
            last_topbar_click: None,
            last_cols: 80,
            last_rows: 24,
            last_cell_px: (8, 16),
            #[cfg(target_os = "android")]
            ime_base_bottom: None,
            #[cfg(target_os = "android")]
            immersive: false,
            scroll_remainder: 0.0,
            config_stamp,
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
            background: None,
            background_path: String::new(),
            background_generation: 0,
            profiles: load_profiles(),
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
            zmodem: None,
            zmodem_pick: None,
            last_pointer_icon: None,
        }
    }

    fn request_redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn schedule_save(&mut self) {
        self.save_dirty = true;
        self.save_deadline = Some(Instant::now() + Duration::from_millis(250));
    }

    fn flush_save(&mut self) {
        if !self.save_dirty {
            return;
        }
        self.save_dirty = false;
        self.save_deadline = None;
        let existing = app_config::load_config();
        let json = self.config.to_json_merged(existing.as_deref());
        if let Err(err) = app_config::save_config(&json) {
            eprintln!("darky: could not save config: {err}");
        }
        self.config_stamp = config_stamp();
    }

    /// Pick up edits to `config.json` (manual or from `darky-theme`) without
    /// restarting the app.
    fn poll_config(&mut self, now: Instant) -> bool {
        if now < self.next_config_poll {
            return false;
        }
        self.next_config_poll = now + Duration::from_millis(500);
        if self.save_dirty {
            return false;
        }
        let stamp = config_stamp();
        if stamp == self.config_stamp {
            return false;
        }
        self.config_stamp = stamp;
        let Some(raw) = app_config::load_config() else {
            return false;
        };
        self.config = Config::from_json(&raw, &self.presets);
        self.apply_config();
        true
    }

    fn blink_on(&self, now: Instant) -> bool {
        let term_blink = self
            .tabs
            .get(self.active)
            .map(|tab| tab.terminal.cursor_blink)
            .unwrap_or(true);
        if !self.config.cursor_blink || !term_blink {
            return true;
        }
        let elapsed = now.saturating_duration_since(self.last_input).as_millis() as u64;
        (elapsed / 530).is_multiple_of(2)
    }

    fn show_toast(&mut self, text: impl Into<String>, is_error: bool) {
        self.ui.toast = Some((text.into(), is_error));
        self.toast_until = Some(Instant::now() + TOAST_DURATION);
        self.request_redraw();
    }

    fn clipboard_store(&mut self, text: String) -> bool {
        if self.clipboard.is_none() {
            self.clipboard = Clipboard::new().ok();
        }
        match &mut self.clipboard {
            Some(clipboard) => match clipboard.set_text(text) {
                Ok(()) => true,
                Err(err) => {
                    eprintln!("darky: clipboard write failed: {err}");
                    false
                }
            },
            None => false,
        }
    }

    fn clipboard_fetch(&mut self) -> Option<String> {
        if self.clipboard.is_none() {
            self.clipboard = Clipboard::new().ok();
        }
        self.clipboard.as_mut().and_then(|cb| cb.get_text().ok())
    }

    /// Reload the PNG background when `backgroundImage` changes. Rendering
    /// lives in the renderer; this only keeps one decoded frame per path.
    fn sync_background(&mut self) {
        let desired = self.config.background_image.trim().to_string();
        if desired == self.background_path {
            return;
        }
        self.background_path = desired.clone();
        self.background_generation = self.background_generation.wrapping_add(1);
        if desired.is_empty() {
            self.background = None;
        } else {
            match load_background_png(&desired) {
                Ok((width, height, pixels)) => {
                    self.background = Some(BackgroundImage {
                        generation: self.background_generation,
                        width,
                        height,
                        pixels: Some(pixels),
                    });
                }
                Err(err) => {
                    eprintln!("darky: background image: {err}");
                    self.background = None;
                }
            }
        }
        if self.background.is_none() {
            if let Some(renderer) = &mut self.renderer {
                renderer.clear_background();
            }
        }
        self.request_redraw();
    }

    fn apply_config(&mut self) {
        let mono = effective_mono(&self.config);
        if let Some(renderer) = &mut self.renderer {
            renderer.mono_family = mono;
        }
        let theme = resolve_theme(
            &self.presets,
            &self.config.theme,
            &self.config.mode,
            self.system_light,
        )
        .cloned();
        if let Some(theme) = theme {
            let fg = theme_rgb(&theme.foreground);
            let bg = theme_rgb(&theme.background);
            let cursor = theme_rgb(&theme.cursor);
            let mut palette = [bg; 16];
            for (i, color) in theme.palette.iter().take(16).enumerate() {
                palette[i] = theme_rgb(color);
            }
            let shape = cursor_shape_from_config(&self.config.cursor_style);
            for tab in &mut self.tabs {
                tab.terminal
                    .set_theme_colors(fg, bg, cursor, palette, theme.light);
                tab.terminal.cursor_shape = shape;
                tab.terminal.default_cursor_shape = shape;
                if tab.profile_name.is_empty() {
                    tab.terminal.set_scrollback_limit(self.config.scrollback_lines);
                }
            }
            self.refresh_window_icons(fg, bg);
        }
        for index in 0..self.tabs.len() {
            self.process_tab_effects(index);
        }
        self.sync_background();
        self.request_redraw();
    }

    fn update_system_light(&mut self, system_light: Option<bool>) {
        if system_light == self.system_light {
            return;
        }
        self.system_light = system_light;
        if self.config.mode == "system" {
            self.apply_config();
        } else {
            self.request_redraw();
        }
    }

    #[cfg(target_os = "android")]
    fn refresh_system_light_from_system(&mut self) {
        let system_light = appearance::detect_system_light();
        self.update_system_light(system_light);
    }

    fn refresh_window_icons(&mut self, fg: [u8; 3], bg: [u8; 3]) {
        if self.window_icon_palette == Some((fg, bg)) {
            return;
        }
        self.window_icon_palette = Some((fg, bg));
        self.window_icon_generation = self.window_icon_generation.wrapping_add(1);
        self.logos.retain(|img| img.id == icons::LOGO_SMALL_ID);
        self.logos.extend(
            self.window_icon_sources
                .images(fg, bg, self.window_icon_generation),
        );
    }

    fn add_tab(&mut self) {
        let (cols, rows) = new_tab_size(
            self.tabs
                .get(self.active)
                .map(|tab| (tab.terminal.cols, tab.terminal.rows)),
            self.last_cols,
            self.last_rows,
        );
        let group = self.next_group_id;
        self.next_group_id += 1;
        if self.add_tab_at(None, cols, rows, group, true).is_some() {
            self.save_session();
            self.request_redraw();
        }
    }

    fn add_tab_with_profile(&mut self, profile: &Profile) -> Option<usize> {
        let (cols, rows) = new_tab_size(
            self.tabs
                .get(self.active)
                .map(|tab| (tab.terminal.cols, tab.terminal.rows)),
            self.last_cols,
            self.last_rows,
        );
        let group = self.next_group_id;
        self.next_group_id += 1;
        self.reload_profiles();
        let profile = self
            .profiles
            .iter()
            .find(|p| p.name == profile.name)
            .cloned()
            .unwrap_or_else(|| profile.clone());
        let cwd = profile.initial_cwd.clone();
        self.apply_profile_config(&profile);
        let index = self.add_tab_at_profile(
            cwd.as_deref(),
            cols,
            rows,
            group,
            true,
            Some(&profile),
        )?;
        self.save_session();
        self.request_redraw();
        Some(index)
    }

    fn next_profile(&self) -> Option<Profile> {
        if self.profiles.is_empty() {
            return None;
        }
        let current = self
            .tabs
            .get(self.active)
            .map(|tab| tab.profile_name.as_str())
            .unwrap_or("");
        self.profiles
            .iter()
            .find(|profile| profile.name != current)
            .or_else(|| self.profiles.first())
            .cloned()
    }

    fn reload_profiles(&mut self) {
        let loaded = load_profiles();
        if !loaded.is_empty() {
            self.profiles = loaded;
        }
    }

    /// Apply profile-level config options (theme/font/cursor) globally.
    fn apply_profile_config(&mut self, profile: &Profile) {
        let mut changed = false;
        if let Some(theme) = &profile.theme {
            if let Some((base, mode)) = resolve_profile_theme(theme, &self.presets) {
                if self.config.theme != base {
                    self.config.theme = base;
                    changed = true;
                }
                if let Some(mode) = mode {
                    if self.config.mode != mode {
                        self.config.mode = mode.to_string();
                        changed = true;
                    }
                }
            }
        }
        if let Some(size) = profile.font_size {
            let size = size.round().clamp(10.0, 22.0);
            if (self.config.font_size - size).abs() > f32::EPSILON {
                self.config.font_size = size;
                changed = true;
            }
        }
        if let Some(style) = &profile.cursor_style {
            let style = style.trim();
            if matches!(style, "block" | "bar" | "underline") && self.config.cursor_style != style
            {
                self.config.cursor_style = style.to_string();
                changed = true;
            }
        }
        if changed {
            self.apply_config();
            self.schedule_save();
        }
    }

    /// Create a pane positioned at `cwd` (or the initial directory) with its
    /// own PTY inside `group`. When `select` is false the caller decides
    /// which pane is active.
    fn add_tab_at(
        &mut self,
        cwd: Option<&str>,
        cols: usize,
        rows: usize,
        group: usize,
        select: bool,
    ) -> Option<usize> {
        self.add_tab_at_profile(cwd, cols, rows, group, select, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn add_tab_at_profile(
        &mut self,
        cwd: Option<&str>,
        cols: usize,
        rows: usize,
        group: usize,
        select: bool,
        profile: Option<&Profile>,
    ) -> Option<usize> {
        self.next_tab_id += 1;
        let tab_id = self.next_tab_id;
        let initial_cwd = PtyManager::initial_cwd(cwd);
        let title = directory_title(&initial_cwd);
        let scrollback_limit = profile
            .map(|p| p.scrollback_limit)
            .unwrap_or(self.config.scrollback_lines);
        let mut terminal = Terminal::new(cols, rows, scrollback_limit);
        terminal.cwd = Some(initial_cwd.clone());
        terminal.cell_px = self.last_cell_px;
        terminal.graphics.path_resolver =
            Some(Box::new(|path| Some(darky_core::pty::guest_to_host(path))));
        terminal.screen_px = (
            (cols as f32 * self.last_cell_px.0 as f32).round() as u32,
            (rows as f32 * self.last_cell_px.1 as f32).round() as u32,
        );
        let (pixel_w, pixel_h) = terminal.screen_px;

        let shell = {
            let profile_shell = profile.and_then(|p| p.shell.as_deref()).map(str::trim);
            let value = profile_shell
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| self.config.shell.trim());
            if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            }
        };
        let command = profile.and_then(|p| p.command.clone());
        let env: Vec<(String, String)> = profile
            .map(|p| p.env.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();

        let light_theme = resolve_theme(
            &self.presets,
            &self.config.theme,
            &self.config.mode,
            self.system_light,
        )
        .is_some_and(|t| t.light);
        let queued = Arc::clone(&self.pty_events);
        let proxy = self.proxy.clone();
        let pty_id = match self.pty.spawn(
            shell,
            Some(initial_cwd.clone()),
            command,
            env,
            cols as u16,
            rows as u16,
            pixel_w.min(u16::MAX as u32) as u16,
            pixel_h.min(u16::MAX as u32) as u16,
            light_theme,
            move |event| {
                if let Ok(mut queue) = queued.lock() {
                    queue.push_back((tab_id, event));
                }
                // Back-pressure: let the kernel buffer fill so the child slows down.
                while queued.lock().map(|q| q.len() > 256).unwrap_or(false) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                proxy.wake_up();
            },
        ) {
            Ok(id) => Some(id),
            Err(err) => {
                let message = format!(
                    "\r\n\x1b[31m{}{}\x1b[0m\r\n",
                    messages(self.lang).could_not_start_shell,
                    err
                );
                terminal.feed(message.as_bytes());
                None
            }
        };
        // A spawn failure is shown as an in-terminal error and keeps the tab
        // open; only a real shell exit event marks the tab exited (close-on-exit).
        let exited = false;

        let tab = Tab {
            id: tab_id,
            group,
            terminal,
            pty: pty_id,
            exited,
            title,
            cwd: initial_cwd,
            selection: None,
            pty_size: (
                cols as u16,
                rows as u16,
                pixel_w.min(u16::MAX as u32) as u16,
                pixel_h.min(u16::MAX as u32) as u16,
            ),
            pending_resize: None,
            profile_name: profile.map(|p| p.name.clone()).unwrap_or_default(),
            bell_mode: profile.map(|p| p.bell_mode).unwrap_or_default(),
            monitor_activity: false,
            monitor_silence_secs: None,
            monitor_finish: false,
            last_output_at: Instant::now(),
            silence_notified: false,
            has_unread_activity: false,
            has_bell_badge: false,
            bell_flash_until: None,
            read_only: false,
            custom_title: None,
            tab_color: profile
                .and_then(|p| p.tab_color.as_deref())
                .and_then(parse_hex_color),
            flow_paused: false,
            seen_shell_marks: 0,
            zmodem_tail: Vec::new(),
        };
        self.tabs.push(tab);
        let index = self.tabs.len() - 1;
        if select {
            self.active = index;
        }
        self.group_focus.entry(group).or_insert(tab_id);
        if select {
            self.group_focus.insert(group, tab_id);
        }
        self.apply_config();
        Some(index)
    }

    fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let closing_id = self.tabs[index].id;
        if self
            .zmodem
            .as_ref()
            .is_some_and(|bridge| bridge.tab_id == closing_id)
        {
            self.finish_zmodem_bridge();
        }
        if self
            .zmodem_pick
            .as_ref()
            .is_some_and(|pending| pending.tab_id == closing_id)
        {
            self.zmodem_pick = None;
        }
        let tab = self.tabs.remove(index);
        let tab_id = tab.id;
        let group = tab.group;
        if let Some(id) = tab.pty {
            let _ = self.pty.close(id);
        }
        let group_remaining: Vec<usize> = self
            .tabs
            .iter()
            .filter(|t| t.group == group)
            .map(|t| t.id)
            .collect();
        if let Some(tree) = self.split_trees.remove(&group) {
            match tree.remove_tab(tab_id) {
                Some(node @ SplitNode::Split { .. }) if group_remaining.len() > 1 => {
                    self.split_trees.insert(group, node);
                }
                _ => {}
            }
        }
        if group_remaining.is_empty() {
            self.group_focus.remove(&group);
        }
        if self.tabs.is_empty() {
            self.active = 0;
            self.flush_save();
            self.save_session();
            return;
        }
        if index < self.active {
            self.active -= 1;
        } else if index == self.active {
            let remembered = self
                .group_focus
                .get(&group)
                .copied()
                .and_then(|id| self.tabs.iter().position(|t| t.id == id));
            self.active = remembered
                .or_else(|| self.tabs.iter().position(|t| t.group == group))
                .unwrap_or(index.min(self.tabs.len() - 1));
        }
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        if let Some(tab) = self.tabs.get(self.active) {
            self.group_focus.insert(tab.group, tab.id);
        }
        self.selection_drag = false;
        self.selection_drag_keep = false;
        self.selection_handle_drag = None;
        self.split_drag = None;
        if self.search_open {
            self.recompute_search();
        }
        self.save_session();
        self.request_redraw();
    }

    fn select_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            let group = self.tabs[index].group;
            let id = self.tabs[index].id;
            self.group_focus.insert(group, id);
            if self.active != index {
                self.active = index;
                self.tabs[index].has_unread_activity = false;
                self.tabs[index].has_bell_badge = false;
                self.selection_drag = false;
                self.selection_drag_keep = false;
                self.selection_handle_drag = None;
                self.mouse_button_down = None;
                self.last_input = Instant::now();
                if self.search_open {
                    self.recompute_search();
                }
                self.request_redraw();
            }
        }
    }

    /// Group ids in the order their first pane was opened.
    fn group_ids(&self) -> Vec<usize> {
        let mut out = Vec::new();
        for tab in &self.tabs {
            if !out.contains(&tab.group) {
                out.push(tab.group);
            }
        }
        out
    }

    fn active_group(&self) -> Option<usize> {
        self.tabs.get(self.active).map(|tab| tab.group)
    }

    fn group_rep_index(&self, groups: &[usize], group_pos: usize) -> Option<usize> {
        let group = *groups.get(group_pos)?;
        if self.active_group() == Some(group) {
            return Some(self.active);
        }
        let remembered = self.group_focus.get(&group).copied().and_then(|id| {
            self.tabs
                .iter()
                .position(|t| t.id == id && t.group == group)
        });
        remembered.or_else(|| self.tabs.iter().position(|t| t.group == group))
    }

    fn select_group(&mut self, group_pos: usize) {
        let groups = self.group_ids();
        let Some(index) = self.group_rep_index(&groups, group_pos) else {
            return;
        };
        if index != self.active {
            self.select_tab(index);
        }
    }

    fn close_group_at(&mut self, group_pos: usize) {
        let groups = self.group_ids();
        let Some(group) = groups.get(group_pos).copied() else {
            return;
        };
        let indices: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, tab)| tab.group == group)
            .map(|(index, _)| index)
            .collect();
        for index in indices {
            self.close_tab(index);
        }
    }

    fn send_active(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let table: Vec<(usize, usize, bool, bool)> = self
            .tabs
            .iter()
            .map(|tab| (tab.id, tab.group, tab.pty.is_some(), tab.read_only))
            .collect();
        let targets =
            broadcast_target_indices(&table, self.active, &self.broadcast);
        let active_read_only = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.read_only);
        if data.contains(&0x13) || data.contains(&0x11) {
            let ixon = self
                .tabs
                .get(self.active)
                .and_then(|tab| tab.pty)
                .map(|id| self.pty.flow_control_enabled(id))
                .unwrap_or(false);
            if let Some(tab) = self.tabs.get_mut(self.active) {
                if !tab.read_only {
                    if let Some(paused) = flow_control_transition(data, ixon) {
                        tab.flow_paused = paused;
                        self.request_redraw();
                    }
                }
            }
        }
        let pty = Arc::clone(&self.pty);
        let mut ids: Vec<u32> = Vec::new();
        for index in targets {
            if let Some(id) = self.tabs.get(index).and_then(|tab| tab.pty) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        for id in ids {
            if let Err(err) = pty.write_bytes(id, data) {
                eprintln!("darky: write failed: {err}");
            }
        }
        if active_read_only {
            let msg = messages(self.lang);
            self.show_toast(msg.read_only_toast, true);
        }
    }

    fn process_tab_effects(&mut self, index: usize) {
        let (
            responses,
            clipboard_requests,
            mime_requests,
            notifications,
            window_ops,
            bell,
            profile_changes,
            tab_id,
            pty_id,
            finish_notice,
        ) = {
            let Some(tab) = self.tabs.get_mut(index) else {
                return;
            };
            let responses = tab.terminal.take_responses();
            let clipboard_requests = tab.terminal.take_clipboard_requests();
            let mime_requests = tab.terminal.take_mime_clipboard_requests();
            let notifications = tab.terminal.take_notification_events();
            let window_ops = tab.terminal.take_window_ops();
            let bell = tab.terminal.take_bell();
            let profile_changes = tab.terminal.take_profile_changes();
            let tab_id = tab.id;
            let pty_id = tab.pty;
            if !responses.is_empty() {
                if let Some(pid) = pty_id {
                    let _ = self.pty.write_bytes(pid, &responses);
                }
            }
            if let Some(cwd) = tab.terminal.cwd.take() {
                if !cwd.is_empty() && cwd != tab.cwd {
                    tab.cwd = cwd;
                    tab.title = directory_title(&tab.cwd);
                }
            }
            let marks_len = tab.terminal.shell_marks().len();
            let finish_notice = if tab.monitor_finish {
                new_finish_mark(tab.terminal.shell_marks(), tab.seen_shell_marks)
                    .map(|code| (tab_display_title(tab), code))
            } else {
                None
            };
            tab.seen_shell_marks = marks_len;
            (
                responses,
                clipboard_requests,
                mime_requests,
                notifications,
                window_ops,
                bell,
                profile_changes,
                tab_id,
                pty_id,
                finish_notice,
            )
        };
        let _ = responses;
        self.handle_clipboard_requests(tab_id, pty_id, clipboard_requests);
        self.handle_mime_clipboard_requests(tab_id, pty_id, mime_requests);
        self.handle_notification_events(tab_id, notifications);
        for op in window_ops {
            self.apply_window_op(op);
        }
        for change in profile_changes {
            self.apply_profile_change(tab_id, &change);
        }
        if bell {
            self.on_tab_bell(index);
        }
        if let Some((title, code)) = finish_notice {
            let (title, body) = finish_notice_messages(&title, code);
            self.show_toast(body.clone(), false);
            self.post_tab_alert(&title, &body);
            self.request_redraw();
        }
    }

    fn post_tab_alert(&self, title: &str, body: &str) {
        #[cfg(target_os = "android")]
        crate::android::post_notification(title, body);
        #[cfg(not(target_os = "android"))]
        {
            let _ = (title, body);
        }
    }

    fn on_tab_bell(&mut self, index: usize) {
        let now = Instant::now();
        let (active, mode, title) = {
            let Some(tab) = self.tabs.get_mut(index) else {
                return;
            };
            let active = index == self.active;
            let (badge, flash) = bell_visual_state(active, tab.bell_mode);
            tab.has_bell_badge = badge;
            if flash {
                tab.bell_flash_until = Some(now + Duration::from_millis(120));
            }
            (active, tab.bell_mode, tab_display_title(tab))
        };
        if matches!(mode, BellMode::Haptic | BellMode::Audible) {
            #[cfg(target_os = "android")]
            crate::android::trigger_bell(mode);
            #[cfg(not(target_os = "android"))]
            let _ = mode;
        }
        if bell_notifies(self.focused) {
            let (title, body) = bell_notification_messages(&title);
            self.post_tab_alert(&title, &body);
        } else if active {
            self.request_redraw();
        }
    }

    fn apply_profile_change(&mut self, tab_id: usize, change: &str) {
        if let Some(theme) = change.strip_prefix("colors=") {
            let Some((base, mode)) = resolve_profile_theme(theme, &self.presets) else {
                return;
            };
            self.config.theme = base;
            if let Some(mode) = mode {
                self.config.mode = mode.to_string();
            }
            self.apply_config();
            self.schedule_save();
            self.request_redraw();
        } else if let Some(name) = change.strip_prefix("profile=") {
            self.reload_profiles();
            let profile = self
                .profiles
                .iter()
                .find(|p| p.name == name)
                .cloned();
            let Some(profile) = profile else {
                return;
            };
            self.apply_profile_config(&profile);
            if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == tab_id) {
                tab.profile_name = profile.name.clone();
                tab.bell_mode = profile.bell_mode;
                tab.terminal.set_scrollback_limit(profile.scrollback_limit);
                tab.tab_color = profile
                    .tab_color
                    .as_deref()
                    .and_then(parse_hex_color)
                    .or(tab.tab_color);
            }
            self.request_redraw();
        }
    }

    fn handle_notification_events(&mut self, tab_id: usize, events: Vec<NotificationEvent>) {
        for event in events {
            if !notification_allowed(event.occasion, self.focused) {
                continue;
            }
            if let Some(id) = &event.id {
                self.notification_tabs.insert(id.clone(), tab_id);
            }
            #[cfg(target_os = "android")]
            {
                let title = if event.title.is_empty() {
                    "Darky"
                } else {
                    event.title.as_str()
                };
                crate::android::post_notification_rich(
                    title,
                    &event.body,
                    event.id.as_deref(),
                    event.urgency,
                );
            }
            #[cfg(not(target_os = "android"))]
            {
                let _ = (&event.title, &event.body, event.urgency);
            }
        }
    }

    /// Handle a clicked Android notification (also used by unit tests).
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    fn notification_clicked(&mut self, id: &str) {
        let Some(tab_id) = self.notification_tabs.remove(id) else {
            return;
        };
        let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
            return;
        };
        self.select_tab(index);
        let pty_id = self.tabs.get(index).and_then(|tab| tab.pty);
        if let Some(pid) = pty_id {
            let reply = format!("\x1b]99;i={id};\x1b\\");
            let _ = self.pty.write_bytes(pid, reply.as_bytes());
        }
        self.request_redraw();
    }

    fn handle_clipboard_requests(
        &mut self,
        tab_id: usize,
        pty_id: Option<u32>,
        requests: Vec<ClipboardRequest>,
    ) {
        for request in requests {
            match request {
                ClipboardRequest::Write { targets, data } => {
                    if self.config.allow_osc52 {
                        self.apply_clipboard_write(&targets, &data);
                    }
                }
                ClipboardRequest::Read { targets } => match self.config.osc52_read_policy.as_str() {
                    "on" => {
                        let text = self.read_clipboard_target(&targets);
                        self.send_osc52_read_reply(pty_id, &targets, &text);
                    }
                    "ask" => {
                        if self.pending_clipboard_read.is_none() {
                            self.pending_clipboard_read = Some(PendingClipboardRead {
                                tab_id,
                                kind: ClipboardReadKind::Osc52 { targets },
                            });
                            self.request_redraw();
                        }
                    }
                    _ => {}
                },
            }
        }
    }

    fn apply_clipboard_write(&mut self, targets: &str, data: &[u8]) {
        let Ok(text) = String::from_utf8(data.to_vec()) else {
            return;
        };
        let (system, primary, cuts) = clipboard_write_destinations(targets);
        if system {
            let _ = self.clipboard_store(text.clone());
        }
        if primary {
            self.virtual_primary = text.clone();
        }
        for index in cuts {
            self.cut_buffers[index] = text.clone();
        }
    }

    fn read_clipboard_target(&mut self, targets: &str) -> String {
        match clipboard_read_source(targets) {
            ClipboardReadSource::System => self.clipboard_fetch().unwrap_or_default(),
            ClipboardReadSource::Primary => self.virtual_primary.clone(),
            ClipboardReadSource::Cut(index) => self.cut_buffers[index].clone(),
        }
    }

    fn send_osc52_read_reply(&mut self, pty_id: Option<u32>, targets: &str, text: &str) {
        if let Some(pid) = pty_id {
            let reply = encode_osc52_reply(targets, text);
            let _ = self.pty.write_bytes(pid, &reply);
        }
    }

    fn handle_mime_clipboard_requests(
        &mut self,
        tab_id: usize,
        pty_id: Option<u32>,
        requests: Vec<MimeClipboardRequest>,
    ) {
        for request in requests {
            match request {
                MimeClipboardRequest::Write { mime, data } => {
                    if self.config.allow_osc52 {
                        self.apply_mime_clipboard_write(&mime, &data);
                    }
                }
                MimeClipboardRequest::Read { mime, id } => {
                    match self.config.osc52_read_policy.as_str() {
                        "on" => self.send_mime_read_reply(pty_id, &mime, id.as_deref()),
                        "ask" => {
                            if self.pending_clipboard_read.is_none() {
                                self.pending_clipboard_read = Some(PendingClipboardRead {
                                    tab_id,
                                    kind: ClipboardReadKind::Mime { mime, id },
                                });
                                self.request_redraw();
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn apply_mime_clipboard_write(&mut self, mime: &str, data: &[u8]) {
        self.mime_clipboard.insert(mime.to_string(), data.to_vec());
        if mime == "text/plain" || mime.starts_with("text/") {
            if let Ok(text) = String::from_utf8(data.to_vec()) {
                let _ = self.clipboard_store(text);
            }
        } else if mime == "image/png" {
            #[cfg(target_os = "android")]
            {
                let _ = crate::android::clipboard_store_image(data);
            }
        }
    }

    fn mime_clipboard_bytes(&mut self, mime: &str) -> Vec<u8> {
        if mime == "text/plain" || mime.starts_with("text/") {
            if let Some(text) = self.clipboard_fetch() {
                return text.into_bytes();
            }
        }
        self.mime_clipboard.get(mime).cloned().unwrap_or_default()
    }

    fn send_mime_read_reply(&mut self, pty_id: Option<u32>, mime: &str, id: Option<&str>) {
        let data = self.mime_clipboard_bytes(mime);
        if let Some(pid) = pty_id {
            let reply = encode_mime_rdata_reply(mime, id, &data);
            let _ = self.pty.write_bytes(pid, &reply);
        }
    }

    fn confirm_clipboard_read(&mut self) {
        let Some(pending) = self.pending_clipboard_read.take() else {
            return;
        };
        let pty_id = self
            .tabs
            .iter()
            .find(|tab| tab.id == pending.tab_id)
            .and_then(|tab| tab.pty);
        match pending.kind {
            ClipboardReadKind::Osc52 { targets } => {
                let text = self.read_clipboard_target(&targets);
                self.send_osc52_read_reply(pty_id, &targets, &text);
            }
            ClipboardReadKind::Mime { mime, id } => {
                self.send_mime_read_reply(pty_id, &mime, id.as_deref());
            }
        }
        self.request_redraw();
    }

    fn cancel_clipboard_read(&mut self) {
        self.pending_clipboard_read = None;
        self.request_redraw();
    }

    fn apply_window_op(&mut self, op: WindowOp) {
        #[cfg(target_os = "android")]
        {
            let next = match op {
                WindowOp::Fullscreen(state) => state,
                WindowOp::Toggle => !self.immersive,
            };
            self.immersive = next;
            crate::android::set_immersive(next);
        }
        #[cfg(not(target_os = "android"))]
        {
            use winit::monitor::Fullscreen;
            let Some(window) = self.window.as_ref() else {
                return;
            };
            let want = match op {
                WindowOp::Fullscreen(state) => state,
                WindowOp::Toggle => window.fullscreen().is_none(),
            };
            if want {
                let _ = window.set_fullscreen(Some(Fullscreen::Borderless(None)));
            } else {
                let _ = window.set_fullscreen(None);
            }
        }
    }

    fn finish_zmodem_bridge(&mut self) {
        if let Some(bridge) = self.zmodem.take() {
            let detail = bridge.detail.clone();
            let kind = bridge.kind;
            bridge.finish();
            let label = match kind {
                zmodem::ZmodemKind::Download => "download",
                zmodem::ZmodemKind::Upload => "upload",
            };
            self.show_toast(format!("ZModem {label} finished: {detail}"), false);
        }
    }

    fn finish_zmodem_if_done(&mut self) {
        if self.zmodem.as_ref().is_some_and(|bridge| bridge.is_done()) {
            self.finish_zmodem_bridge();
        }
    }

    fn poll_zmodem_pick(&mut self) {
        enum PickPoll {
            Empty,
            Result(Option<String>),
            Disconnected,
        }
        let poll = match self.zmodem_pick.as_ref() {
            None => return,
            Some(pending) => match pending.rx.try_recv() {
                Ok(result) => PickPoll::Result(result),
                Err(std::sync::mpsc::TryRecvError::Empty) => PickPoll::Empty,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => PickPoll::Disconnected,
            },
        };
        match poll {
            PickPoll::Empty => {}
            PickPoll::Disconnected => {
                self.zmodem_pick = None;
                self.show_toast("ZModem: file picker failed", true);
            }
            PickPoll::Result(result) => {
                let Some(pending) = self.zmodem_pick.take() else {
                    return;
                };
                let Some(guest_path) = result else {
                    self.show_toast("ZModem: no file picked", true);
                    return;
                };
                let host_path = darky_core::pty::guest_to_host(&guest_path);
                let pty = Arc::clone(&self.pty);
                match zmodem::ZmodemBridge::spawn_upload(
                    pending.tab_id,
                    pending.pty_id,
                    pty,
                    &host_path,
                    Some(&guest_path),
                ) {
                    Ok(mut bridge) => {
                        if bridge.send(&pending.protocol) {
                            self.zmodem = Some(bridge);
                            self.show_toast("ZModem upload started", false);
                        } else {
                            bridge.finish();
                            self.show_toast("ZModem upload failed to start", true);
                        }
                    }
                    Err(err) => self.show_toast(format!("ZModem: {err}"), true),
                }
            }
        }
    }

    fn filter_zmodem_data(&mut self, index: usize, data: Vec<u8>) -> Vec<u8> {
        let Some(tab) = self.tabs.get(index) else {
            return data;
        };
        let tab_id = tab.id;
        if self.zmodem.as_ref().is_some_and(|bridge| bridge.tab_id == tab_id) {
            if self.zmodem.as_ref().is_some_and(|bridge| bridge.is_done()) {
                self.finish_zmodem_bridge();
            } else {
                if let Some(bridge) = self.zmodem.as_mut() {
                    bridge.send(&data);
                }
                return Vec::new();
            }
        }
        if self.zmodem.is_some() || self.zmodem_pick.is_some() {
            return data;
        }
        let mut combined = std::mem::take(&mut self.tabs[index].zmodem_tail);
        combined.extend_from_slice(&data);
        if let Some(found) = zmodem::detect(&combined) {
            let prefix = combined[..found.start].to_vec();
            let protocol = combined[found.start..].to_vec();
            let pty_id = self.tabs[index].pty;
            match found.kind {
                zmodem::ZmodemKind::Download => {
                    if let Some(pty_id) = pty_id {
                        let pty = Arc::clone(&self.pty);
                        let (host_dir, guest_cwd) =
                            if cfg!(target_os = "android") && darky_core::pty::android_guest_active()
                            {
                                let guest_dir = "/sdcard/Download";
                                let host = darky_core::pty::guest_to_host(guest_dir);
                                let _ = std::fs::create_dir_all(&host);
                                (host, Some(guest_dir))
                            } else {
                                let dir = std::env::var_os("HOME")
                                    .map(std::path::PathBuf::from)
                                    .map(|home| home.join("Downloads"))
                                    .filter(|path| path.is_dir())
                                    .unwrap_or_else(std::env::temp_dir);
                                (dir, None)
                            };
                        match zmodem::ZmodemBridge::spawn_download(
                            tab_id,
                            pty_id,
                            pty,
                            &host_dir,
                            guest_cwd,
                        ) {
                            Ok(mut bridge) => {
                                if bridge.send(&protocol) {
                                    let detail = bridge.detail.clone();
                                    self.zmodem = Some(bridge);
                                    self.show_toast(
                                        format!("ZModem download started: {detail}"),
                                        false,
                                    );
                                    return prefix;
                                }
                                bridge.finish();
                                self.show_toast("ZModem download failed to start", true);
                            }
                            Err(err) => {
                                self.show_toast(format!("ZModem: {err}"), true);
                            }
                        }
                    }
                }
                zmodem::ZmodemKind::Upload => {
                    if let Some(pty_id) = pty_id {
                        #[cfg(target_os = "android")]
                        if darky_core::pty::android_guest_active() {
                            let (tx, rx) = std::sync::mpsc::channel();
                            let proxy = self.proxy.clone();
                            let spawned = std::thread::Builder::new()
                                .name("darky-zmodem-pick".into())
                                .spawn(move || {
                                    let picked = crate::android::pick_file();
                                    let _ = tx.send(picked);
                                    proxy.wake_up();
                                });
                            if spawned.is_ok() {
                                self.zmodem_pick = Some(ZmodemPick {
                                    tab_id,
                                    pty_id,
                                    protocol,
                                    rx,
                                });
                                self.show_toast("ZModem: choose a file to send", false);
                                return prefix;
                            }
                            self.show_toast("ZModem: could not open file picker", true);
                        }
                        #[cfg(not(target_os = "android"))]
                        {
                            let _ = pty_id;
                            self.show_toast("ZModem upload needs a selected file", true);
                        }
                    }
                }
            }
            let mut out = prefix;
            out.extend_from_slice(&protocol);
            return out;
        }
        let hold = zmodem::marker_hold_back(&combined);
        let split = combined.len().saturating_sub(hold);
        self.tabs[index].zmodem_tail = combined[split..].to_vec();
        combined.truncate(split);
        combined
    }

    fn drain_pty_events(&mut self) {
        let events: Vec<(usize, PtyEvent)> = match self.pty_events.lock() {
            Ok(mut queue) => queue.drain(..).collect(),
            Err(_) => return,
        };
        if events.is_empty() {
            return;
        }
        let now = Instant::now();
        let lang = self.lang;
        for (tab_id, event) in events {
            let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
                continue;
            };
            match event {
                PtyEvent::Data { data } => {
                    let data = self.filter_zmodem_data(index, data);
                    {
                        let tab = &mut self.tabs[index];
                        tab.last_output_at = now;
                        tab.silence_notified = false;
                    }
                    let term = &mut self.tabs[index].terminal;
                    let (offset_before, pushed_before) = (term.scroll_offset, term.scrolled_lines);
                    term.feed(&data);
                    restore_scroll_after_feed(term, offset_before, pushed_before);
                    self.process_tab_effects(index);
                    let activity = {
                        let tab = &mut self.tabs[index];
                        if activity_alert_due(
                            index,
                            self.active,
                            tab.monitor_activity,
                            tab.has_unread_activity,
                        ) {
                            tab.has_unread_activity = true;
                            Some(tab_display_title(tab))
                        } else {
                            None
                        }
                    };
                    if let Some(title) = activity {
                        let (title, body) = activity_notification_messages(&title);
                        self.post_tab_alert(&title, &body);
                    }
                }
                PtyEvent::Exit { code } => {
                    let code =
                        code.or_else(|| self.tabs[index].pty.and_then(|id| self.pty.exit_code(id)));
                    let suffix = match code {
                        Some(code) => format!(" ({})", fmt_num(lang, &code.to_string())),
                        None => String::new(),
                    };
                    let message = format!(
                        "\r\n\x1b[2m[{}{}]\x1b[0m\r\n",
                        messages(lang).process_exited,
                        suffix
                    );
                    let pty_id = {
                        let tab = &mut self.tabs[index];
                        tab.exited = true;
                        tab.terminal.feed(message.as_bytes());
                        tab.pty.take()
                    };
                    if let Some(id) = pty_id {
                        let _ = self.pty.close(id);
                    }
                    self.process_tab_effects(index);
                }
                PtyEvent::Error { message } => {
                    let text = format!("\r\n\x1b[31m{}\x1b[0m\r\n", message);
                    self.tabs[index].terminal.feed(text.as_bytes());
                    self.process_tab_effects(index);
                }
            }
        }
        if self.config.close_on_exit {
            let mut closed = false;
            for index in (0..self.tabs.len()).rev() {
                if self.tabs[index].exited {
                    self.close_tab(index);
                    closed = true;
                }
            }
            if closed {
                self.request_redraw();
                return;
            }
        }
        self.last_input = now;
        let holding = self
            .tabs
            .get(self.active)
            .is_some_and(|t| t.terminal.synchronized_output);
        if holding {
            let started = *self.sync_started.get_or_insert(now);
            if now.saturating_duration_since(started) > SYNC_OUTPUT_TIMEOUT {
                self.request_redraw();
            }
        } else {
            self.sync_started = None;
            self.request_redraw();
        }
    }

    fn poll_cwds(&mut self) -> bool {
        let mut changed = false;
        // proot virtualizes guest `cd` without updating the traced shell's
        // kernel cwd, so /proc polling is useless under the Android guest.
        // The injected shell integration reports OSC 7 instead.
        let use_proc_cwd = !darky_core::pty::android_guest_active();
        for tab in &mut self.tabs {
            if use_proc_cwd {
                if let Some(pty_id) = tab.pty {
                    if let Ok(cwd) = self.pty.cwd(pty_id) {
                        if !cwd.is_empty() && cwd != tab.cwd {
                            tab.cwd = cwd;
                            tab.title = directory_title(&tab.cwd);
                            changed = true;
                        }
                    }
                }
            }
            if let Some(cwd) = tab.terminal.cwd.take() {
                if !cwd.is_empty() && cwd != tab.cwd {
                    tab.cwd = cwd;
                    tab.title = directory_title(&tab.cwd);
                    changed = true;
                }
            }
        }
        changed
    }

    fn compute_pane_rects(&mut self, term_area: Rect, scale: f32) -> Vec<(usize, Rect)> {
        let gap = 2.0 * scale;
        if let Some(active_tab) = self.tabs.get(self.active) {
            let zoomed = self.zoomed_groups.contains(&active_tab.group);
            if let Some(tree) = self.split_trees.get(&active_tab.group) {
                if tree.contains(active_tab.id) {
                    let (rects, handles) =
                        collect_pane_rects(tree, active_tab.id, term_area, gap, zoomed);
                    self.last_handles = handles;
                    return rects;
                }
            }
        }
        self.last_handles.clear();
        self.tabs
            .get(self.active)
            .map(|tab| vec![(tab.id, term_area)])
            .unwrap_or_default()
    }

    fn toggle_pane_zoom(&mut self) {
        if let Some(group) = self.active_group() {
            if !self.zoomed_groups.remove(&group) {
                self.zoomed_groups.insert(group);
            }
        }
        self.request_redraw();
    }

    fn equalize_splits(&mut self) {
        if let Some(group) = self.active_group() {
            if let Some(tree) = self.split_trees.get_mut(&group) {
                tree.equalize();
                self.save_session();
                self.request_redraw();
            }
        }
    }

    fn rotate_split(&mut self) {
        let Some(group) = self.active_group() else {
            return;
        };
        let Some(tab_id) = self.tabs.get(self.active).map(|tab| tab.id) else {
            return;
        };
        if let Some(tree) = self.split_trees.get_mut(&group) {
            tree.rotate_axis(tab_id);
            self.save_session();
            self.request_redraw();
        }
    }

    fn swap_pane_next(&mut self) {
        let Some(group) = self.active_group() else {
            return;
        };
        let Some(active_id) = self.tabs.get(self.active).map(|tab| tab.id) else {
            return;
        };
        let Some(tree) = self.split_trees.get_mut(&group) else {
            return;
        };
        let mut leaves = Vec::new();
        tree.leaf_tabs(&mut leaves);
        if leaves.len() < 2 {
            return;
        }
        let Some(pos) = leaves.iter().position(|&id| id == active_id) else {
            return;
        };
        let other = leaves[(pos + 1) % leaves.len()];
        tree.swap_tabs(active_id, other);
        self.group_focus.insert(group, active_id);
        self.save_session();
        self.request_redraw();
    }

    fn resize_panes(
        &mut self,
        panes: &[(usize, Rect)],
        layout: &Layout,
    ) -> Option<(Rect, usize, usize)> {
        let cell_w = layout.cell_w.max(1.0);
        let cell_h = layout.cell_h.max(1.0);
        let pad = layout.pad;
        let cell_px = (
            layout.cell_w.round().max(1.0) as u32,
            layout.cell_h.round().max(1.0) as u32,
        );
        let mut active_geom = None;
        for &(tab_id, rect) in panes {
            let cols = (((rect.w - 2.0 * pad).max(cell_w)) / cell_w)
                .floor()
                .max(1.0) as usize;
            let rows = (((rect.h - 2.0 * pad).max(cell_h)) / cell_h)
                .floor()
                .max(1.0) as usize;
            let screen_px = (
                (cols as f32 * cell_w).round() as u32,
                (rows as f32 * cell_h).round() as u32,
            );
            let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
                continue;
            };
            let tab = &mut self.tabs[index];
            let dims_changed = tab.terminal.cols != cols || tab.terminal.rows != rows;
            tab.terminal.cell_px = cell_px;
            tab.terminal.screen_px = screen_px;
            if dims_changed {
                tab.terminal.resize(cols, rows);
            }
            let desired = (
                cols as u16,
                rows as u16,
                screen_px.0.min(u16::MAX as u32) as u16,
                screen_px.1.min(u16::MAX as u32) as u16,
            );
            if let Some(pty_id) = tab.pty {
                if tab.pty_size != desired {
                    #[cfg(target_os = "android")]
                    {
                        let _ = pty_id;
                        let pending_dims =
                            tab.pending_resize.map(|(_, c, r, pw, ph)| (c, r, pw, ph));
                        if pending_dims != Some(desired) {
                            tab.pending_resize = Some((
                                Instant::now() + RESIZE_DEBOUNCE,
                                desired.0,
                                desired.1,
                                desired.2,
                                desired.3,
                            ));
                        }
                    }
                    #[cfg(not(target_os = "android"))]
                    {
                        let _ = self.pty.resize(
                            pty_id, desired.0, desired.1, desired.2, desired.3,
                        );
                        tab.pty_size = desired;
                    }
                }
            }
            if index == self.active {
                active_geom = Some((rect, cols, rows));
            }
        }
        active_geom
    }

    fn flush_pending_resizes(&mut self, now: Instant) {
        let pty = &self.pty;
        for tab in &mut self.tabs {
            let Some((deadline, cols, rows, pw, ph)) = tab.pending_resize else {
                continue;
            };
            if now < deadline {
                continue;
            }
            tab.pending_resize = None;
            let Some(pty_id) = tab.pty else {
                continue;
            };
            let desired = (cols, rows, pw, ph);
            if tab.pty_size != desired {
                let _ = pty.resize(pty_id, cols, rows, pw, ph);
                tab.pty_size = desired;
            }
        }
    }

    fn selection_text(&self, tab: &Tab) -> Option<String> {
        selection_text_for(&tab.terminal, tab.selection)
    }

    fn copy_selection(&mut self) {
        let msg = messages(self.lang);
        let text = self
            .tabs
            .get(self.active)
            .and_then(|tab| self.selection_text(tab));
        if let Some(text) = text {
            if self.clipboard_store(text) {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.selection = None;
                }
                self.show_toast(msg.copied, false);
                self.request_redraw();
            } else {
                self.show_toast(msg.copy_failed, true);
            }
        } else {
            self.show_toast(msg.nothing_to_copy, true);
        }
    }

    fn select_all(&mut self) {
        let range = self
            .tabs
            .get(self.active)
            .and_then(|tab| select_all_range(&tab.terminal));
        if let Some(selection) = range {
            if let Some(tab) = self.tabs.get_mut(self.active) {
                tab.selection = Some(selection);
            }
            self.request_redraw();
        }
    }

    fn paste_into_terminal(&mut self) {
        let msg = messages(self.lang);
        let Some(text) = self.clipboard_fetch() else {
            self.show_toast(msg.clipboard_empty, true);
            return;
        };
        if text.is_empty() {
            self.show_toast(msg.clipboard_empty, true);
            return;
        }
        let bracketed = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.terminal.bracketed_paste);
        if self.config.confirm_paste && is_unsafe_paste(&text, bracketed) {
            self.pending_paste = Some(text);
            self.request_redraw();
            return;
        }
        self.paste_text(&text);
    }

    fn paste_text(&mut self, text: &str) {
        let normalized = normalize_paste(text);
        let bracketed = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.terminal.bracketed_paste);
        let mut bytes = Vec::new();
        if bracketed {
            bytes.extend_from_slice(b"\x1b[200~");
        }
        bytes.extend_from_slice(normalized.as_bytes());
        if bracketed {
            bytes.extend_from_slice(b"\x1b[201~");
        }
        self.send_active(&bytes);
        self.last_input = Instant::now();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = None;
        }
        self.request_redraw();
    }

    fn confirm_paste(&mut self) {
        if let Some(text) = self.pending_paste.take() {
            self.paste_text(&text);
        }
        self.request_redraw();
    }

    fn cancel_paste(&mut self) {
        self.pending_paste = None;
        self.request_redraw();
    }

    fn action_pressed(&self, action: &str, binding: &str) -> bool {
        if binding.is_empty() {
            return false;
        }
        let Some(value) = self.config.keybindings.get(action) else {
            return false;
        };
        let configured = normalize_shortcut(value);
        if configured == binding {
            return true;
        }
        // Ctrl++ is typed as Ctrl+Shift+= on most layouts; treat it as the
        // same zoom shortcut as Ctrl+=.
        action == "zoom_in" && canonical_plus(&configured) == canonical_plus(binding)
    }

    fn set_font_size(&mut self, size: f32) {
        let next = size.round().clamp(10.0, 22.0);
        if (self.config.font_size - next).abs() > f32::EPSILON {
            self.config.font_size = next;
            self.apply_config();
            self.schedule_save();
        }
    }

    fn zoom_font(&mut self, delta: f32) {
        self.set_font_size(self.config.font_size + delta);
    }

    fn drop_paths(&mut self, paths: Vec<String>) {
        let paths: Vec<String> = paths
            .into_iter()
            .filter(|path| !path.is_empty() && !path.contains('\0'))
            .collect();
        if paths.is_empty() {
            return;
        }
        let mut text = String::new();
        for path in paths {
            text.push_str(&shell_quote_path(std::path::Path::new(&path)));
            text.push(' ');
        }
        self.paste_text(&text);
    }

    fn clear_scrollback(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.terminal.feed(b"\x1b[3J");
            tab.terminal.scroll_offset = 0;
            tab.selection = None;
        }
        if self.search_open {
            self.recompute_search();
        }
        self.request_redraw();
    }

    fn recompute_search(&mut self) {
        self.search_matches.clear();
        if self.search_query.is_empty() {
            self.search_current = 0;
            return;
        }
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        self.search_matches = search_terminal_with(
            &tab.terminal,
            &self.search_query,
            self.search_case,
            self.search_regex,
            self.search_whole_word,
        );
        // Start at the most recent match (closest to the prompt).
        self.search_current = self.search_matches.len().saturating_sub(1);
        if !self.search_matches.is_empty() {
            self.jump_to_search_match();
        }
    }

    fn jump_to_search_match(&mut self) {
        let Some(m) = self
            .search_matches
            .get(self.search_current)
            .copied()
            .or_else(|| self.search_matches.first().copied())
        else {
            return;
        };
        if let Some(tab) = self.tabs.get_mut(self.active) {
            let term = &mut tab.terminal;
            if term.alt_active() {
                term.scroll_offset = 0;
            } else {
                let rows = term.rows.max(1) as u64;
                let want_top = m.abs_row.saturating_sub(rows / 2);
                let offset = term.scrolled_lines.saturating_sub(want_top);
                let offset = (offset as usize).min(term.max_scroll_offset());
                term.scroll_offset = offset;
            }
        }
        self.request_redraw();
    }

    fn step_search(&mut self, forward: bool) {
        if self.search_matches.is_empty() {
            return;
        }
        let n = self.search_matches.len();
        self.search_current = if forward {
            (self.search_current + 1) % n
        } else {
            (self.search_current + n - 1) % n
        };
        self.jump_to_search_match();
    }

    fn toggle_search(&mut self) {
        self.search_open = !self.search_open;
        self.palette_open = false;
        self.pending_paste = None;
        if !self.search_open {
            self.search_query.clear();
            self.search_matches.clear();
            self.search_current = 0;
        }
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(self.search_open);
        self.request_redraw();
    }

    fn handle_search_key(&mut self, event: &KeyEvent) {
        let pk = match event.physical_key {
            PhysicalKey::Code(code) => Some(code),
            PhysicalKey::Unidentified(_) => None,
        };
        let mods = self.modifiers;
        let binding = shortcut_name(event, mods);
        if self.action_pressed("search", &binding) {
            self.toggle_search();
            return;
        }
        if self.action_pressed("palette", &binding) {
            self.search_open = false;
            self.open_palette();
            return;
        }
        if mods.control_key() && pk == Some(KeyCode::KeyV) {
            if let Some(text) = self.clipboard_fetch() {
                let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
                if !filtered.is_empty() {
                    self.search_query.push_str(&filtered);
                    self.recompute_search();
                    self.request_redraw();
                }
            }
            return;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                self.toggle_search();
                return;
            }
            Key::Named(NamedKey::Enter) => {
                self.step_search(!mods.shift_key());
                return;
            }
            Key::Named(NamedKey::Backspace) => {
                if self.search_query.pop().is_some() {
                    self.recompute_search();
                }
                self.request_redraw();
                return;
            }
            _ => {}
        }
        if mods.control_key() && pk == Some(KeyCode::KeyF) {
            self.search_case = !self.search_case;
            self.recompute_search();
            self.request_redraw();
            return;
        }
        if mods.alt_key() && pk == Some(KeyCode::KeyR) {
            self.search_regex = !self.search_regex;
            self.recompute_search();
            self.request_redraw();
            return;
        }
        if mods.alt_key() && pk == Some(KeyCode::KeyW) {
            self.search_whole_word = !self.search_whole_word;
            self.recompute_search();
            self.request_redraw();
            return;
        }
        let Some(text) = &event.text else {
            return;
        };
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if !filtered.is_empty() {
            self.search_query.push_str(&filtered);
            self.recompute_search();
            self.request_redraw();
        }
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

    fn refresh_palette(&mut self) {
        if self.palette_rename {
            self.palette_filtered.clear();
            self.palette_selected = 0;
            return;
        }
        let needle = self.palette_query.to_lowercase();
        let lang = self.lang;
        self.palette_filtered = Self::PALETTE_COMMANDS
            .iter()
            .copied()
            .filter(|cmd| !(cfg!(target_os = "android") && cmd.id == "font_next"))
            .map(|mut cmd| {
                if let Some(label) = i18n::palette_label(lang, cmd.id) {
                    cmd.label = label;
                }
                cmd
            })
            .filter(|cmd| {
                needle.is_empty()
                    || cmd.label.to_lowercase().contains(&needle)
                    || cmd.id.contains(&needle)
            })
            .collect();
        if self.palette_filtered.is_empty() {
            self.palette_selected = 0;
        } else {
            self.palette_selected = self.palette_selected.min(self.palette_filtered.len() - 1);
        }
    }

    fn open_palette(&mut self) {
        self.palette_open = true;
        self.palette_rename = false;
        self.search_open = false;
        self.pending_paste = None;
        self.hints_open = false;
        self.hint_matches.clear();
        self.hint_filter.clear();
        self.hint_picked = None;
        self.list_mode = None;
        self.list_query.clear();
        self.list_entries.clear();
        self.list_selected = 0;
        self.palette_query.clear();
        self.palette_selected = 0;
        self.refresh_palette();
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(true);
        self.request_redraw();
    }

    fn close_palette(&mut self) {
        self.palette_open = false;
        self.palette_rename = false;
        self.palette_query.clear();
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(false);
        self.request_redraw();
    }

    fn handle_palette_key(&mut self, event: &KeyEvent) {
        let pk = match event.physical_key {
            PhysicalKey::Code(code) => Some(code),
            PhysicalKey::Unidentified(_) => None,
        };
        let binding = shortcut_name(event, self.modifiers);
        if self.action_pressed("palette", &binding) {
            self.close_palette();
            return;
        }
        if self.action_pressed("search", &binding) {
            self.close_palette();
            self.toggle_search();
            return;
        }
        if self.modifiers.control_key() && pk == Some(KeyCode::KeyV) {
            if let Some(text) = self.clipboard_fetch() {
                let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
                if !filtered.is_empty() {
                    self.palette_query.push_str(&filtered);
                    self.palette_selected = 0;
                    self.refresh_palette();
                    self.request_redraw();
                }
            }
            return;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                self.close_palette();
                return;
            }
            Key::Named(NamedKey::Enter) => {
                if self.palette_rename {
                    let name = std::mem::take(&mut self.palette_query);
                    self.close_palette();
                    self.rename_active_tab(Some(&name));
                    return;
                }
                if let Some(cmd) = self.palette_filtered.get(self.palette_selected).copied() {
                    self.close_palette();
                    self.execute_palette(cmd.id);
                }
                return;
            }
            Key::Named(NamedKey::Backspace) => {
                if self.palette_query.pop().is_some() {
                    self.palette_selected = 0;
                    self.refresh_palette();
                }
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::ArrowUp) => {
                let n = self.palette_filtered.len();
                if n > 0 {
                    self.palette_selected = (self.palette_selected + n - 1) % n;
                }
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::ArrowDown) => {
                let n = self.palette_filtered.len();
                if n > 0 {
                    self.palette_selected = (self.palette_selected + 1) % n;
                }
                self.request_redraw();
                return;
            }
            _ => {}
        }
        if pk == Some(KeyCode::KeyN) && self.modifiers.control_key() {
            let n = self.palette_filtered.len();
            if n > 0 {
                self.palette_selected = (self.palette_selected + 1) % n;
                self.request_redraw();
            }
            return;
        }
        if pk == Some(KeyCode::KeyP) && self.modifiers.control_key() {
            let n = self.palette_filtered.len();
            if n > 0 {
                self.palette_selected = (self.palette_selected + n - 1) % n;
                self.request_redraw();
            }
            return;
        }
        let Some(text) = &event.text else {
            return;
        };
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if !filtered.is_empty() {
            self.palette_query.push_str(&filtered);
            self.palette_selected = 0;
            if !self.palette_rename {
                self.refresh_palette();
            }
            self.request_redraw();
        }
    }

    fn rename_active_tab(&mut self, name: Option<&str>) {
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.custom_title = name.map(str::to_string);
        }
        self.save_session();
        self.request_redraw();
    }

    fn cycle_tab_color(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.tab_color = next_tab_color(tab.tab_color);
        }
        self.request_redraw();
    }

    fn toggle_block_selection(&mut self) {
        self.selection_block = !self.selection_block;
        let mode = if self.selection_block {
            SelectionMode::Block
        } else {
            SelectionMode::Linear
        };
        if let Some(tab) = self.tabs.get_mut(self.active) {
            if let Some(selection) = &mut tab.selection {
                selection.mode = mode;
            }
        }
        self.request_redraw();
    }

    fn open_hints(&mut self) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let matches = hints::scan_viewport(&tab.terminal);
        self.palette_open = false;
        self.palette_rename = false;
        self.palette_query.clear();
        self.search_open = false;
        self.list_mode = None;
        self.list_entries.clear();
        self.hint_filter.clear();
        self.hint_picked = None;
        self.hint_matches = matches;
        self.hints_open = !self.hint_matches.is_empty();
        if self.hints_open {
            #[cfg(target_os = "android")]
            self.set_soft_keyboard(false);
        } else {
            self.show_toast("No hints on screen", true);
        }
        self.request_redraw();
    }

    fn close_hints(&mut self) {
        if !self.hints_open && self.hint_matches.is_empty() && self.hint_filter.is_empty() {
            return;
        }
        self.hints_open = false;
        self.hint_matches.clear();
        self.hint_filter.clear();
        self.hint_picked = None;
        self.request_redraw();
    }

    fn refresh_hint_pick(&mut self) {
        self.hint_picked = hint_pick_for(&self.hint_matches, &self.hint_filter, self.hint_picked);
    }

    fn hint_target_index(&self) -> Option<usize> {
        hint_target_for(&self.hint_matches, &self.hint_filter, self.hint_picked)
    }

    fn select_hint_range(&mut self, index: usize) {
        let Some(hint) = self.hint_matches.get(index).cloned() else {
            return;
        };
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = Some(hint.selection());
        }
    }

    fn open_hint(&mut self, index: usize) {
        let Some(hint) = self.hint_matches.get(index).cloned() else {
            return;
        };
        self.select_hint_range(index);
        match hint.kind {
            hints::HintKind::Url | hints::HintKind::Hyperlink => open_url(&hint.value),
            hints::HintKind::Path
            | hints::HintKind::Hash
            | hints::HintKind::Ipv4
            | hints::HintKind::Ipv6
            | hints::HintKind::Line => self.paste_text(&hint.value),
        }
        self.close_hints();
    }

    fn copy_hint(&mut self, index: usize) {
        let Some(hint) = self.hint_matches.get(index).cloned() else {
            return;
        };
        let msg = messages(self.lang);
        self.select_hint_range(index);
        if self.clipboard_store(hint.value.clone()) {
            self.show_toast(msg.copied, false);
        } else {
            self.show_toast(msg.copy_failed, true);
        }
        self.close_hints();
    }

    fn paste_hint(&mut self, index: usize) {
        let Some(hint) = self.hint_matches.get(index).cloned() else {
            return;
        };
        self.select_hint_range(index);
        self.paste_text(&hint.value);
        self.close_hints();
    }

    fn handle_hints_key(&mut self, event: &KeyEvent) {
        let pk = match event.physical_key {
            PhysicalKey::Code(code) => Some(code),
            PhysicalKey::Unidentified(_) => None,
        };
        let binding = shortcut_name(event, self.modifiers);
        if self.action_pressed("hints", &binding) {
            self.close_hints();
            return;
        }
        if self.modifiers.control_key() && pk == Some(KeyCode::KeyV) {
            if let Some(text) = self.clipboard_fetch() {
                let filtered: String = text
                    .chars()
                    .filter(|c| !c.is_control())
                    .flat_map(char::to_lowercase)
                    .collect();
                if !filtered.is_empty() {
                    self.hint_filter.push_str(&filtered);
                    self.refresh_hint_pick();
                    self.request_redraw();
                }
            }
            return;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                self.close_hints();
                return;
            }
            Key::Named(NamedKey::Enter) => {
                if let Some(index) = self.hint_target_index() {
                    if self.modifiers.shift_key() {
                        self.copy_hint(index);
                    } else {
                        self.open_hint(index);
                    }
                }
                return;
            }
            Key::Named(NamedKey::Backspace) => {
                if self.hint_filter.pop().is_some() {
                    self.refresh_hint_pick();
                }
                self.request_redraw();
                return;
            }
            _ => {}
        }
        let Some(text) = &event.text else {
            return;
        };
        let filtered: String = text
            .chars()
            .filter(|c| !c.is_control())
            .flat_map(char::to_lowercase)
            .collect();
        if !filtered.is_empty() {
            self.hint_filter.push_str(&filtered);
            self.refresh_hint_pick();
            self.request_redraw();
        }
    }

    fn open_list(&mut self, mode: ListMode) {
        self.palette_open = false;
        self.palette_rename = false;
        self.palette_query.clear();
        self.search_open = false;
        self.hints_open = false;
        self.hint_matches.clear();
        self.hint_filter.clear();
        self.hint_picked = None;
        self.list_mode = Some(mode);
        self.list_query.clear();
        self.list_selected = 0;
        self.refresh_list_entries();
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(true);
        self.request_redraw();
    }

    fn close_list(&mut self) {
        if self.list_mode.is_none() {
            return;
        }
        self.list_mode = None;
        self.list_query.clear();
        self.list_entries.clear();
        self.list_selected = 0;
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(false);
        self.request_redraw();
    }

    fn refresh_list_entries(&mut self) {
        let Some(mode) = self.list_mode else {
            self.list_entries.clear();
            return;
        };
        let (data, ssh_config_hosts) = match mode {
            ListMode::Snippets => (snippets::load_snippets(), Vec::new()),
            ListMode::SshHosts => (snippets::load_snippets(), snippets::load_ssh_hosts()),
            ListMode::Unicode => (snippets::SnippetsFile::default(), Vec::new()),
        };
        self.list_entries = list_entries_for(mode, &self.list_query, &data, &ssh_config_hosts);
        if self.list_entries.is_empty() {
            self.list_selected = 0;
        } else {
            self.list_selected = self.list_selected.min(self.list_entries.len() - 1);
        }
    }

    fn handle_list_key(&mut self, event: &KeyEvent) {
        let pk = match event.physical_key {
            PhysicalKey::Code(code) => Some(code),
            PhysicalKey::Unidentified(_) => None,
        };
        if self.modifiers.control_key() && pk == Some(KeyCode::KeyV) {
            if let Some(text) = self.clipboard_fetch() {
                let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
                if !filtered.is_empty() {
                    self.list_query.push_str(&filtered);
                    self.list_selected = 0;
                    self.refresh_list_entries();
                    self.request_redraw();
                }
            }
            return;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                self.close_list();
                return;
            }
            Key::Named(NamedKey::Enter) => {
                let index = self.list_selected;
                let copy = self.modifiers.shift_key()
                    && self.list_mode == Some(ListMode::Unicode);
                self.activate_list_item_with(index, copy);
                return;
            }
            Key::Named(NamedKey::Backspace) => {
                if self.list_query.pop().is_some() {
                    self.list_selected = 0;
                    self.refresh_list_entries();
                }
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::ArrowUp) => {
                let n = self.list_entries.len();
                self.list_selected = list_selection_step(self.list_selected, n, -1);
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::ArrowDown) => {
                let n = self.list_entries.len();
                self.list_selected = list_selection_step(self.list_selected, n, 1);
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::PageUp) => {
                let n = self.list_entries.len();
                if n > 0 {
                    self.list_selected = self.list_selected.saturating_sub(8);
                }
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::PageDown) => {
                let n = self.list_entries.len();
                if n > 0 {
                    self.list_selected = (self.list_selected + 8).min(n - 1);
                }
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::Home) => {
                self.list_selected = 0;
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::End) => {
                self.list_selected = self.list_entries.len().saturating_sub(1);
                self.request_redraw();
                return;
            }
            _ => {}
        }
        if pk == Some(KeyCode::KeyU) && self.modifiers.control_key() {
            self.list_query.clear();
            self.list_selected = 0;
            self.refresh_list_entries();
            self.request_redraw();
            return;
        }
        let Some(text) = &event.text else {
            return;
        };
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if !filtered.is_empty() {
            self.list_query.push_str(&filtered);
            self.list_selected = 0;
            self.refresh_list_entries();
            self.request_redraw();
        }
    }

    fn send_command_input(&mut self, text: &str, enter: bool) {
        if text.is_empty() {
            return;
        }
        let mut bytes = text.as_bytes().to_vec();
        if enter {
            bytes.push(b'\r');
        }
        self.last_input = Instant::now();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = None;
        }
        self.send_active(&bytes);
        self.request_redraw();
    }

    fn open_ssh_host(&mut self, label: &str, argv: Vec<String>) {
        let (cols, rows) = new_tab_size(
            self.tabs
                .get(self.active)
                .map(|tab| (tab.terminal.cols, tab.terminal.rows)),
            self.last_cols,
            self.last_rows,
        );
        let group = self.next_group_id;
        self.next_group_id += 1;
        let mut profile = Profile::new(label);
        profile.command = Some(argv);
        let Some(index) =
            self.add_tab_at_profile(None, cols, rows, group, true, Some(&profile))
        else {
            return;
        };
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.custom_title = Some(label.to_string());
        }
        self.save_session();
        self.request_redraw();
    }

    fn activate_list_item(&mut self, index: usize) {
        self.activate_list_item_with(index, false);
    }

    fn activate_list_item_with(&mut self, index: usize, copy: bool) {
        let Some(mode) = self.list_mode else {
            return;
        };
        let entry = self
            .list_entries
            .get(index)
            .cloned()
            .or_else(|| {
                if mode == ListMode::Unicode && self.list_entries.is_empty() {
                    unicode_picker::resolve_glyph(&self.list_query).map(|glyph| ListEntry {
                        label: glyph.clone(),
                        sub: String::new(),
                        value: glyph,
                        auto_enter: false,
                        argv: None,
                    })
                } else {
                    None
                }
            });
        let Some(entry) = entry else {
            return;
        };
        self.close_list();
        match list_action(mode, &entry, copy) {
            ListAction::Send { text, enter } => self.send_command_input(&text, enter),
            ListAction::Ssh { label, argv } => self.open_ssh_host(&label, argv),
            ListAction::InsertGlyph(glyph) => self.send_glyph_input(&glyph),
            ListAction::CopyGlyph(glyph) => self.copy_glyph_input(&glyph),
        }
    }

    fn send_glyph_input(&mut self, glyph: &str) {
        let bytes = unicode_picker::glyph_bytes(glyph);
        if bytes.is_empty() {
            return;
        }
        self.last_input = Instant::now();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = None;
        }
        self.send_active(&bytes);
        self.request_redraw();
    }

    fn copy_glyph_input(&mut self, glyph: &str) {
        if glyph.is_empty() {
            return;
        }
        let msg = messages(self.lang);
        if self.clipboard_store(glyph.to_string()) {
            self.show_toast(msg.copied, false);
        } else {
            self.show_toast(msg.copy_failed, true);
        }
    }

    fn export_active_scrollback(&mut self, format: ExportFormat) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let text = export_scrollback(&tab.terminal, format);
        let ext = match format {
            ExportFormat::Txt => "txt",
            ExportFormat::Html => "html",
        };
        let stamp = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0);
        let name = format!("darky-export-{stamp}.{ext}");
        let path = if cfg!(target_os = "android") {
            darky_core::pty::guest_to_host(&format!("/sdcard/Download/{name}"))
        } else {
            let dir = std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|home| home.join("Downloads"))
                .filter(|path| path.is_dir())
                .unwrap_or_else(std::env::temp_dir);
            dir.join(name)
        };
        if let Some(parent) = path.parent() {
            if let Err(err) = std::fs::create_dir_all(parent) {
                self.show_toast(format!("Export failed: {err}"), true);
                return;
            }
        }
        match std::fs::write(&path, text.as_bytes()) {
            Ok(()) => self.show_toast(format!("Exported to {}", path.display()), false),
            Err(err) => self.show_toast(format!("Export failed: {err}"), true),
        }
    }

    fn selection_extras_for(&self) -> Vec<(String, HitAction)> {
        let mut extras = Vec::new();
        let Some(tab) = self.tabs.get(self.active) else {
            return extras;
        };
        let Some(selection) = tab.selection else {
            return extras;
        };
        let ((start_row, start_col), (end_row, _)) = selection.normalized();
        let selected_text = selection_text_for(&tab.terminal, Some(selection));
        let url = selected_text
            .as_deref()
            .map(str::trim)
            .filter(|text| looks_like_url(text))
            .map(str::to_string)
            .or_else(|| {
                let view_row = tab.terminal.viewport_row(start_row)?;
                url_at_view_cell(&tab.terminal, view_row, start_col)
            })
            .or_else(|| {
                let line = tab.terminal.absolute_line(start_row)?;
                let id = line.cells.get(start_col)?.hyperlink?;
                tab.terminal.hyperlinks.get(&id).cloned()
            });
        if let Some(url) = url {
            extras.push(("Open URL".to_string(), HitAction::SelectionOpenUrl(url)));
        }
        let marks = tab.terminal.shell_marks();
        if command_output_range(marks, start_row as i64).is_some()
            || command_output_range(marks, end_row as i64).is_some()
        {
            extras.push((
                "Select Output".to_string(),
                HitAction::SelectionOutputBlock,
            ));
        }
        #[cfg(target_os = "android")]
        if selected_text.as_deref().is_some_and(|text| !text.is_empty()) {
            extras.push(("Share".to_string(), HitAction::SelectionShare));
        }
        extras
    }

    fn select_output_block_for_selection(&mut self) {
        let range = {
            let Some(tab) = self.tabs.get(self.active) else {
                return;
            };
            let Some(selection) = tab.selection else {
                return;
            };
            let ((start_row, _), (end_row, _)) = selection.normalized();
            let marks = tab.terminal.shell_marks();
            command_output_range(marks, start_row as i64)
                .or_else(|| command_output_range(marks, end_row as i64))
                .or_else(|| last_command_output_range(marks))
        };
        let Some((start, end)) = range else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let max_col = tab.terminal.cols.saturating_sub(1);
        tab.selection = Some(Selection {
            anchor: (start as usize, 0),
            head: (end.saturating_sub(1) as usize, max_col),
            mode: SelectionMode::Linear,
        });
        self.request_redraw();
    }

    fn share_selection(&mut self) {
        let msg = messages(self.lang);
        let Some(text) = self
            .tabs
            .get(self.active)
            .and_then(|tab| self.selection_text(tab))
        else {
            self.show_toast(msg.nothing_to_copy, true);
            return;
        };
        #[cfg(target_os = "android")]
        if crate::android::share_text(&text) {
            self.show_toast("Shared selection", false);
            return;
        }
        if self.clipboard_store(text) {
            self.show_toast(msg.copied, false);
            self.request_redraw();
        } else {
            self.show_toast(msg.copy_failed, true);
        }
    }

    fn toggle_read_only(&mut self) {
        let mut enabled = false;
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.read_only = !tab.read_only;
            enabled = tab.read_only;
        }
        let msg = messages(self.lang);
        if enabled {
            self.show_toast(msg.read_only_toast, false);
        }
        self.request_redraw();
    }

    fn close_other_tabs(&mut self) {
        let active_id = self.tabs.get(self.active).map(|tab| tab.id);
        let Some(active_id) = active_id else {
            return;
        };
        for index in (0..self.tabs.len()).rev() {
            if self.tabs[index].id != active_id {
                self.close_tab(index);
            }
        }
        if let Some(index) = self.tabs.iter().position(|tab| tab.id == active_id) {
            self.active = index;
        }
        self.save_session();
        self.request_redraw();
    }

    fn detach_pane_to_tab(&mut self) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let group = tab.group;
        let tab_id = tab.id;
        let siblings = self.tabs.iter().filter(|t| t.group == group).count();
        if siblings < 2 {
            return;
        }
        if let Some(tree) = self.split_trees.remove(&group) {
            if let Some(node) = tree.remove_tab(tab_id) {
                if matches!(node, SplitNode::Split { .. }) {
                    self.split_trees.insert(group, node);
                }
            }
        }
        let new_group = self.next_group_id;
        self.next_group_id += 1;
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.group = new_group;
        }
        self.group_focus.insert(new_group, tab_id);
        self.request_redraw();
    }

    fn execute_palette(&mut self, id: &str) {
        match id {
            "new_tab" => self.add_tab(),
            "close_pane" => {
                if self.tabs.len() > 1
                    || self
                        .active_group()
                        .is_some_and(|g| self.split_trees.contains_key(&g))
                {
                    self.close_tab(self.active);
                }
            }
            "split_right" => self.split_pane(SplitAxis::Columns),
            "split_down" => self.split_pane(SplitAxis::Rows),
            "search" => self.toggle_search(),
            "palette" => self.open_palette(),
            "settings" => self.toggle_settings(),
            "clear" => self.clear_scrollback(),
            "theme_next" => self.cycle_theme(1),
            "theme_prev" => self.cycle_theme(-1),
            "zoom_in" => self.zoom_font(1.0),
            "zoom_out" => self.zoom_font(-1.0),
            "zoom_reset" => self.set_font_size(self.presets.defaults.font_size),
            "font_next" => {
                if !cfg!(target_os = "android") {
                    const FONTS: [&str; 3] =
                        ["JetBrainsMono Nerd Font", "JetBrains Mono", "monospace"];
                    let current = self.config.font_family.as_str();
                    let next = match FONTS.iter().position(|f| *f == current) {
                        Some(i) => FONTS[(i + 1) % FONTS.len()],
                        None => "JetBrainsMono Nerd Font",
                    };
                    self.config.font_family = next.to_string();
                    self.apply_config();
                    self.schedule_save();
                }
            }
            "paste" => self.paste_into_terminal(),
            "copy" => self.copy_selection(),
            "select_all" => self.select_all(),
            "focus_left" => self.focus_pane_dir(-1, 0),
            "focus_right" => self.focus_pane_dir(1, 0),
            "focus_up" => self.focus_pane_dir(0, -1),
            "focus_down" => self.focus_pane_dir(0, 1),
            "prompt_prev" => self.jump_prompt(-1),
            "prompt_next" => self.jump_prompt(1),
            "copy_last_output" => self.copy_last_output(),
            "jump_prev_error" => self.jump_error(-1),
            "jump_next_error" => self.jump_error(1),
            "open_last_output_pager" => self.open_last_output_pager(),
            "new_tab_profile" => {
                self.reload_profiles();
                if let Some(profile) = self.next_profile() {
                    self.add_tab_with_profile(&profile);
                } else {
                    self.show_toast("No profiles configured", true);
                }
            }
            "switch_profile" => {
                self.reload_profiles();
                if let Some(profile) = self.next_profile() {
                    if let Some(id) = self.tabs.get(self.active).map(|tab| tab.id) {
                        self.apply_profile_config(&profile);
                        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                            tab.profile_name = profile.name.clone();
                            tab.bell_mode = profile.bell_mode;
                            tab.terminal.set_scrollback_limit(profile.scrollback_limit);
                            tab.tab_color = profile
                                .tab_color
                                .as_deref()
                                .and_then(parse_hex_color)
                                .or(tab.tab_color);
                        }
                        self.show_toast(format!("Profile: {}", profile.name), false);
                    }
                } else {
                    self.show_toast("No profiles configured", true);
                }
            }
            "toggle_read_only" => self.toggle_read_only(),
            "rename_tab" => {
                self.palette_open = true;
                self.palette_rename = true;
                self.palette_query.clear();
                self.palette_filtered.clear();
                self.palette_selected = 0;
                #[cfg(target_os = "android")]
                self.set_soft_keyboard(true);
            }
            "set_tab_color" => self.cycle_tab_color(),
            "close_other_tabs" => self.close_other_tabs(),
            "detach_pane_to_tab" => self.detach_pane_to_tab(),
            "monitor_activity" => {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.monitor_activity = !tab.monitor_activity;
                    if !tab.monitor_activity {
                        tab.has_unread_activity = false;
                    }
                }
            }
            "monitor_finish" => {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.monitor_finish = !tab.monitor_finish;
                }
            }
            "monitor_silence" => {
                let next = self.tabs.get(self.active).and_then(|tab| {
                    next_silence_monitor(tab.monitor_silence_secs)
                });
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.monitor_silence_secs = next;
                    tab.silence_notified = false;
                    if next.is_some() {
                        tab.last_output_at = Instant::now();
                    }
                }
                let message = match next {
                    Some(secs) => format!(
                        "Silence monitor: {}s",
                        fmt_num(self.lang, &secs.to_string())
                    ),
                    None => "Silence monitor off".to_string(),
                };
                self.show_toast(&message, false);
            }
            "toggle_broadcast" => {
                self.broadcast = match self.broadcast {
                    BroadcastMode::Off => BroadcastMode::AllTabs,
                    _ => BroadcastMode::Off,
                };
            }
            "toggle_pane_zoom" => self.toggle_pane_zoom(),
            "equalize_splits" => self.equalize_splits(),
            "rotate_split" => self.rotate_split(),
            "swap_pane_next" => self.swap_pane_next(),
            "toggle_block_selection" => self.toggle_block_selection(),
            "hints" => self.open_hints(),
            "export_txt" => self.export_active_scrollback(ExportFormat::Txt),
            "export_html" => self.export_active_scrollback(ExportFormat::Html),
            "snippets" => self.open_list(ListMode::Snippets),
            "ssh_manager" => self.open_list(ListMode::SshHosts),
            "unicode_picker" => self.open_list(ListMode::Unicode),
            _ => {}
        }
        self.request_redraw();
    }

    fn cycle_theme(&mut self, dir: i32) {
        if COLOR_THEMES.is_empty() {
            return;
        }
        let current = COLOR_THEMES
            .iter()
            .position(|t| *t == self.config.theme)
            .unwrap_or(0) as i32;
        let next = (current + dir).rem_euclid(COLOR_THEMES.len() as i32) as usize;
        self.config.theme = COLOR_THEMES[next].to_string();
        self.apply_config();
        self.schedule_save();
    }

    fn split_pane(&mut self, axis: SplitAxis) {
        let Some(active_tab) = self.tabs.get(self.active) else {
            return;
        };
        let active_id = active_tab.id;
        let group = active_tab.group;
        let cwd = active_tab.cwd.clone();
        let (cols, rows) =
            split_pane_size(active_tab.terminal.cols, active_tab.terminal.rows, axis);
        let cwd_opt = if darky_core::pty::cwd_exists(&cwd) {
            Some(cwd)
        } else {
            None
        };
        // Create a new pane in the same tab group with the same directory.
        let Some(new_index) =
            self.add_tab_at(cwd_opt.as_deref(), cols.max(2), rows.max(2), group, false)
        else {
            return;
        };
        let new_id = self.tabs[new_index].id;
        let replacement = SplitNode::Split {
            axis,
            ratio: 0.5,
            first: Box::new(SplitNode::Leaf { tab: active_id }),
            second: Box::new(SplitNode::Leaf { tab: new_id }),
        };
        match self.split_trees.get_mut(&group) {
            Some(tree) if tree.contains(active_id) => {
                tree.replace_leaf(active_id, replacement);
            }
            _ => {
                self.split_trees.insert(group, replacement);
            }
        }
        self.active = new_index;
        self.group_focus.insert(group, new_id);
        self.save_session();
        self.request_redraw();
    }

    fn focus_pane_dir(&mut self, dx: i32, dy: i32) {
        if self.last_panes.len() < 2 {
            return;
        }
        let Some(&(active_id, active_rect)) = self
            .tabs
            .get(self.active)
            .and_then(|tab| self.last_panes.iter().find(|(id, _)| *id == tab.id))
        else {
            return;
        };
        let (acx, acy) = (active_rect.center_x(), active_rect.center_y());
        let mut best: Option<(usize, f32)> = None;
        for &(tab_id, rect) in &self.last_panes {
            if tab_id == active_id {
                continue;
            }
            let (cx, cy) = (rect.center_x(), rect.center_y());
            let ok = match (dx, dy) {
                (1, 0) => cx > acx + 4.0 && (cy - acy).abs() < rect.h * 0.75,
                (-1, 0) => cx < acx - 4.0 && (cy - acy).abs() < rect.h * 0.75,
                (0, 1) => cy > acy + 4.0 && (cx - acx).abs() < rect.w * 0.75,
                (0, -1) => cy < acy - 4.0 && (cx - acx).abs() < rect.w * 0.75,
                _ => false,
            };
            if ok {
                let dist = (cx - acx).abs() + (cy - acy).abs();
                if best.is_none_or(|(_, d)| dist < d) {
                    best = Some((tab_id, dist));
                }
            }
        }
        if let Some((tab_id, _)) = best {
            if let Some(index) = self.tabs.iter().position(|t| t.id == tab_id) {
                self.select_tab(index);
            }
        }
    }

    fn jump_prompt(&mut self, dir: i32) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let term = &mut tab.terminal;
        if term.alt_active() {
            return;
        }
        let top_abs = term
            .scrolled_lines
            .saturating_sub(term.scroll_offset as u64);
        let markers = &term.prompt_markers;
        let target = if dir < 0 {
            markers.iter().copied().filter(|&m| m < top_abs).max()
        } else {
            markers.iter().copied().filter(|&m| m > top_abs).min()
        };
        let Some(target) = target else {
            return;
        };
        let offset = term.scrolled_lines.saturating_sub(target) as usize;
        term.scroll_offset = offset.min(term.max_scroll_offset());
        self.request_redraw();
    }

    fn jump_error(&mut self, dir: i32) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let term = &mut tab.terminal;
        if term.alt_active() {
            return;
        }
        let top_abs = term.scrolled_lines.saturating_sub(term.scroll_offset as u64);
        let Some(target) = error_jump_target(term.shell_marks(), top_abs, dir) else {
            self.show_toast(messages(self.lang).no_error_mark, true);
            return;
        };
        let offset = term.scrolled_lines.saturating_sub(target) as usize;
        term.scroll_offset = offset.min(term.max_scroll_offset());
        self.request_redraw();
    }

    fn copy_last_output(&mut self) {
        let msg = messages(self.lang);
        let text = self
            .tabs
            .get(self.active)
            .and_then(|tab| last_output_text(&tab.terminal));
        let Some(text) = text else {
            self.show_toast(msg.no_last_output, true);
            return;
        };
        if self.clipboard_store(text) {
            self.show_toast(msg.last_output_copied, false);
        } else {
            self.show_toast(msg.copy_failed, true);
        }
    }

    fn open_last_output_pager(&mut self) {
        let msg = messages(self.lang);
        let Some(text) = self
            .tabs
            .get(self.active)
            .and_then(|tab| last_output_text(&tab.terminal))
        else {
            self.show_toast(msg.no_last_output, true);
            return;
        };
        let host_path = darky_core::pty::guest_to_host("/tmp/darky-output.txt");
        if let Some(parent) = host_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(err) = std::fs::write(&host_path, text.as_bytes()) {
            eprintln!("darky: could not write pager output: {err}");
            self.show_toast(msg.pager_failed, true);
            return;
        }
        let before = self.tabs.len();
        self.split_pane(SplitAxis::Columns);
        if self.tabs.len() == before {
            return;
        }
        let command = "less -R /tmp/darky-output.txt\r";
        if let Some(tab) = self.tabs.get(self.active) {
            if let Some(pid) = tab.pty {
                if let Err(err) = self.pty.write_bytes(pid, command.as_bytes()) {
                    eprintln!("darky: could not start pager: {err}");
                    self.show_toast(msg.pager_failed, true);
                }
            }
        }
        self.request_redraw();
    }

    fn select_command_output_at(&mut self, x: f32, y: f32) -> bool {
        let Some((view_row, col)) = self.grid_cell(x, y) else {
            return false;
        };
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return false;
        };
        let clicked = tab.terminal.absolute_row(view_row) as i64;
        let Some((start, end)) = command_output_range(tab.terminal.shell_marks(), clicked) else {
            return false;
        };
        let max_col = tab.terminal.cols.saturating_sub(1);
        tab.selection = Some(Selection {
            anchor: (start as usize, 0),
            head: (end.saturating_sub(1) as usize, max_col),
                mode: SelectionMode::Linear,
            });
        let _ = col;
        self.request_redraw();
        true
    }

    fn save_session(&self) {
        if !self.config.restore_session || self.tabs.is_empty() {
            if let Err(err) = app_config::remove_session() {
                eprintln!("darky: could not clear session: {err}");
            }
            return;
        }
        let groups = self.group_ids();
        let active_group = self
            .active_group()
            .and_then(|g| groups.iter().position(|x| *x == g))
            .unwrap_or(0);
        let mut out_groups = Vec::new();
        for &group in &groups {
            let pane_indices: Vec<usize> = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, tab)| tab.group == group)
                .map(|(index, _)| index)
                .collect();
            if pane_indices.is_empty() {
                continue;
            }
            let tab_ids: Vec<usize> = pane_indices.iter().map(|&i| self.tabs[i].id).collect();
            let panes: Vec<serde_json::Value> = pane_indices
                .iter()
                .map(|&i| serde_json::json!({ "cwd": self.tabs[i].cwd, "title": self.tabs[i].title }))
                .collect();
            let active_id = self.group_focus.get(&group).copied().unwrap_or(tab_ids[0]);
            let active_pane = tab_ids.iter().position(|id| *id == active_id).unwrap_or(0);
            let split = self
                .split_trees
                .get(&group)
                .map(|tree| tree.to_json(&tab_ids));
            out_groups.push(serde_json::json!({
                "active": active_pane,
                "panes": panes,
                "split": split,
            }));
        }
        let data = serde_json::json!({
            "version": 2,
            "activeGroup": active_group,
            "groups": out_groups,
        });
        if let Err(err) = app_config::save_session(&data.to_string()) {
            eprintln!("darky: could not save session: {err}");
        }
    }

    /// Restore saved tab groups and their split panes before the first tab
    /// is created.
    fn restore_session(&mut self) -> bool {
        if !self.config.restore_session {
            return false;
        }
        let Some(raw) = app_config::load_session() else {
            return false;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return false;
        };
        let Some(saved_groups) = value.get("groups").and_then(|v| v.as_array()) else {
            return false;
        };
        // Validate everything up front so a corrupt snapshot never leaves a
        // half-restored session behind.
        let mut specs: Vec<PendingGroup<'_>> = Vec::new();
        let mut total_panes = 0usize;
        for saved in saved_groups {
            let Some(panes) = saved.get("panes").and_then(|v| v.as_array()) else {
                continue;
            };
            if panes.is_empty() {
                continue;
            }
            let cwds: Vec<Option<String>> = panes
                .iter()
                .map(|pane| {
                    pane.get("cwd")
                        .and_then(|v| v.as_str())
                        .filter(|p| darky_core::pty::cwd_exists(p))
                        .map(str::to_string)
                })
                .collect();
            total_panes += cwds.len();
            if total_panes > 32 {
                return false;
            }
            let active = saved.get("active").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let split = saved.get("split").filter(|v| !v.is_null());
            specs.push(PendingGroup {
                cwds,
                active,
                split,
            });
        }
        if total_panes == 0 {
            return false;
        }
        let wanted_active_group = value
            .get("activeGroup")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let mut selected: Option<usize> = None;
        for (group_pos, group_spec) in specs.into_iter().enumerate() {
            let PendingGroup {
                cwds,
                active: saved_active,
                split,
            } = group_spec;
            let group = self.next_group_id;
            self.next_group_id += 1;
            let mut tab_ids = Vec::new();
            for cwd in &cwds {
                self.add_tab_at(
                    cwd.as_deref(),
                    self.last_cols.max(2),
                    self.last_rows.max(2),
                    group,
                    false,
                );
                if let Some(tab) = self.tabs.last() {
                    tab_ids.push(tab.id);
                }
            }
            if tab_ids.is_empty() {
                continue;
            }
            if tab_ids.len() > 1 {
                let parsed = split
                    .and_then(|value| SplitNode::from_json(value, &tab_ids))
                    .filter(|tree| {
                        let mut leaves = Vec::new();
                        tree.leaf_tabs(&mut leaves);
                        leaves.sort_unstable();
                        let mut expected = tab_ids.clone();
                        expected.sort_unstable();
                        leaves == expected && matches!(tree, SplitNode::Split { .. })
                    });
                let tree = parsed.unwrap_or_else(|| {
                    let mut tree = SplitNode::Leaf { tab: tab_ids[0] };
                    for &id in &tab_ids[1..] {
                        tree = SplitNode::Split {
                            axis: SplitAxis::Columns,
                            ratio: 0.5,
                            first: Box::new(tree),
                            second: Box::new(SplitNode::Leaf { tab: id }),
                        };
                    }
                    tree
                });
                self.split_trees.insert(group, tree);
            }
            let local_active = saved_active.min(tab_ids.len() - 1);
            self.group_focus.insert(group, tab_ids[local_active]);
            if group_pos == wanted_active_group {
                if let Some(index) = self
                    .tabs
                    .iter()
                    .position(|tab| tab.id == tab_ids[local_active])
                {
                    selected = Some(index);
                }
            }
        }
        if self.tabs.is_empty() {
            return false;
        }
        self.active = selected.unwrap_or(0).min(self.tabs.len().saturating_sub(1));
        if let Some(tab) = self.tabs.get(self.active) {
            self.group_focus.insert(tab.group, tab.id);
        }
        true
    }

    fn toggle_settings(&mut self) {
        self.ui.settings_open = !self.ui.settings_open;
        self.ui.theme_menu_open = false;
        self.ui.starship_menu_open = false;
        self.ui.shell_pending = None;
        self.ui.android_help = false;
        self.ui.settings_scroll = 0.0;
        self.ui.settings_notice = None;
        self.ui.drag_slider = None;
        self.request_redraw();
    }

    fn close_settings(&mut self) {
        self.ui.settings_open = false;
        self.ui.theme_menu_open = false;
        self.ui.starship_menu_open = false;
        self.ui.shell_pending = None;
        self.ui.android_help = false;
        self.ui.settings_scroll = 0.0;
        self.ui.settings_notice = None;
        self.ui.drag_slider = None;
        self.request_redraw();
    }

    fn select_shell(&mut self, id: &str) {
        let msg = messages(self.lang);
        if id == "system" {
            self.config.shell.clear();
            darky_core::pty::set_android_guest_shell(None);
            self.ui.shell_pending = None;
            self.ui.settings_notice = Some((fmt_arg(msg.shell_selected, msg.shell_system), false));
            self.schedule_save();
            self.request_redraw();
            return;
        }
        match integrations::find_shell(id) {
            Some(path) => {
                self.config.shell = path.to_string_lossy().into_owned();
                darky_core::pty::set_android_guest_shell(Some(&self.config.shell));
                self.ui.shell_pending = None;
                self.ui.settings_notice = Some((
                    fmt_arg(msg.shell_selected, integrations::shell_display_name(id)),
                    false,
                ));
                if integrations::find_starship().is_some() {
                    let _ = integrations::enable_starship_prompt(&self.config.shell);
                }
                self.schedule_save();
            }
            None => {
                // Never install without explicit permission: show the prompt.
                self.ui.shell_pending = Some(id.to_string());
            }
        }
        self.request_redraw();
    }

    fn confirm_shell_install(&mut self) {
        let Some(shell) = self.ui.shell_pending.take() else {
            return;
        };
        self.ui.shell_installing = Some(shell.clone());
        self.ui.settings_notice = None;
        let slot = Arc::clone(&self.shell_install_slot);
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let outcome = integrations::install_shell(&shell);
            if let Ok(mut guard) = slot.lock() {
                *guard = Some((shell, outcome));
            }
            proxy.wake_up();
        });
        self.request_redraw();
    }

    fn poll_shell_install(&mut self) {
        let result = self
            .shell_install_slot
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        let Some((shell, outcome)) = result else {
            return;
        };
        self.ui.shell_installing = None;
        let msg = messages(self.lang);
        let display = integrations::shell_display_name(&shell);
        match outcome {
            Ok(path) => {
                self.config.shell = path.to_string_lossy().into_owned();
                darky_core::pty::set_android_guest_shell(Some(&self.config.shell));
                self.ui.settings_notice = Some((fmt_arg(msg.shell_installed, display), false));
                if integrations::find_starship().is_some() {
                    let _ = integrations::enable_starship_prompt(&self.config.shell);
                }
                self.schedule_save();
            }
            Err(err) => {
                let prefix = fmt_arg(msg.shell_install_failed, display);
                self.ui.settings_notice = Some((format!("{prefix}{err}"), true));
            }
        }
        self.request_redraw();
    }

    fn pick_starship_theme(&mut self, palette: &str) {
        let msg = messages(self.lang);
        let path = integrations::starship_config_path();
        match integrations::apply_starship_palette(&path, palette) {
            Ok(()) => {
                self.config.starship_theme = palette.to_string();
                let short = integrations::palette_short(palette);
                let label = self
                    .presets
                    .themes
                    .get(short)
                    .map(|theme| i18n::theme_label(self.lang, short, &theme.name))
                    .unwrap_or_else(|| palette.to_string());
                if integrations::find_starship().is_some() {
                    match integrations::enable_starship_prompt(&self.config.shell) {
                        Ok(_) => {
                            self.ui.settings_notice =
                                Some((fmt_arg(msg.starship_saved, &label), false));
                        }
                        Err(err) => {
                            self.ui.settings_notice =
                                Some((format!("{}{err}", msg.starship_init_failed), true));
                        }
                    }
                } else {
                    self.start_starship_install();
                }
                self.schedule_save();
            }
            Err(err) => {
                self.ui.settings_notice = Some((format!("{}{err}", msg.starship_failed), true));
            }
        }
        self.request_redraw();
    }

    fn start_starship_install(&mut self) {
        if self.starship_installing {
            return;
        }
        self.starship_installing = true;
        self.ui.settings_notice =
            Some((messages(self.lang).starship_installing.to_string(), false));
        let slot = Arc::clone(&self.starship_install_slot);
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let outcome = integrations::install_starship_local();
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(outcome);
            }
            proxy.wake_up();
        });
        self.request_redraw();
    }

    fn poll_starship_install(&mut self) {
        let result = self
            .starship_install_slot
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        let Some(outcome) = result else {
            return;
        };
        self.starship_installing = false;
        let msg = messages(self.lang);
        match outcome {
            Ok(_) => match integrations::enable_starship_prompt(&self.config.shell) {
                Ok(_) => {
                    self.ui.settings_notice = Some((msg.starship_installed.to_string(), false));
                }
                Err(err) => {
                    self.ui.settings_notice =
                        Some((format!("{}{err}", msg.starship_init_failed), true));
                }
            },
            Err(err) => {
                self.ui.settings_notice =
                    Some((format!("{}{err}", msg.starship_install_failed), true));
            }
        }
        self.request_redraw();
    }

    fn update_slider(&mut self, kind: SliderKind, rect: Rect, x: f32) {
        let t = if rect.w > 0.0 {
            ((x - rect.x) / rect.w).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (min, max) = kind.range();
        let raw = min + (max - min) * t;
        match kind {
            SliderKind::Opacity => {
                let value = ((raw * 100.0).round() / 100.0).clamp(0.6, 1.0);
                self.config.opacity = value;
                self.config.preset = self
                    .presets
                    .looks
                    .iter()
                    .find(|(_, look)| (look.opacity - value).abs() < 0.005)
                    .map(|(id, _)| id.clone())
                    .unwrap_or_else(|| "custom".to_string());
            }
            SliderKind::BackgroundBlur => {
                self.config.background_blur = ((raw * 100.0).round() / 100.0).clamp(0.0, 1.0);
            }
            SliderKind::FontSize => {
                self.config.font_size = raw.round().clamp(10.0, 22.0);
            }
            SliderKind::LineHeight => {
                self.config.line_height = ((raw * 100.0).round() / 100.0).clamp(1.0, 1.6);
            }
            SliderKind::Padding => {
                self.config.padding = raw.round().clamp(0.0, 28.0);
            }
        }
        self.apply_config();
        self.schedule_save();
    }

    fn handle_hit(&mut self, hit: HitBox, _x: f32, _y: f32, event_loop: &dyn ActiveEventLoop) {
        let keep_menu = matches!(
            hit.action,
            HitAction::ThemeMenuToggle
                | HitAction::Theme(_)
                | HitAction::StarshipMenuToggle
                | HitAction::StarshipPick(_)
        );
        if !keep_menu {
            self.ui.theme_menu_open = false;
            self.ui.starship_menu_open = false;
        }
        match hit.action {
            HitAction::PaletteItem(index) => {
                if self.palette_open {
                    if let Some(cmd) = self.palette_filtered.get(index).copied() {
                        self.close_palette();
                        self.execute_palette(cmd.id);
                    }
                }
            }
            HitAction::PasteConfirm => self.confirm_paste(),
            HitAction::PasteCancel => self.cancel_paste(),
            HitAction::ClipboardReadConfirm => self.confirm_clipboard_read(),
            HitAction::ClipboardReadCancel => self.cancel_clipboard_read(),
            HitAction::Osc52ReadPolicyToggle => {
                self.config.osc52_read_policy =
                    next_osc52_read_policy(&self.config.osc52_read_policy).to_string();
                self.apply_config();
                self.schedule_save();
            }
            HitAction::SearchBar => {}
            HitAction::SearchCase => {
                self.search_case = !self.search_case;
                self.recompute_search();
                self.request_redraw();
            }
            HitAction::SearchRegex => {
                self.search_regex = !self.search_regex;
                self.recompute_search();
                self.request_redraw();
            }
            HitAction::SearchWholeWord => {
                self.search_whole_word = !self.search_whole_word;
                self.recompute_search();
                self.request_redraw();
            }
            HitAction::SearchPrev => self.step_search(false),
            HitAction::SearchNext => self.step_search(true),
            HitAction::SearchClose => {
                if self.search_open {
                    self.toggle_search();
                }
            }
            HitAction::CursorStyle(style) => {
                self.config.cursor_style = style;
                self.apply_config();
                self.schedule_save();
            }
            HitAction::CursorBlinkToggle => {
                self.config.cursor_blink = !self.config.cursor_blink;
                self.apply_config();
                self.schedule_save();
            }
            HitAction::CloseOnExitToggle => {
                self.config.close_on_exit = !self.config.close_on_exit;
                self.apply_config();
                self.schedule_save();
            }
            HitAction::ConfirmPasteToggle => {
                self.config.confirm_paste = !self.config.confirm_paste;
                self.apply_config();
                self.schedule_save();
            }
            HitAction::AllowOsc52Toggle => {
                self.config.allow_osc52 = !self.config.allow_osc52;
                self.apply_config();
                self.schedule_save();
            }
            HitAction::AndroidGuide => {
                self.ui.android_help = true;
                self.request_redraw();
            }
            HitAction::AndroidGuideClose => {
                self.ui.android_help = false;
                self.request_redraw();
            }
            HitAction::AndroidOpenAppSettings => {
                #[cfg(target_os = "android")]
                crate::android::open_app_settings();
            }
            HitAction::AndroidOpenDeveloperSettings => {
                #[cfg(target_os = "android")]
                crate::android::open_developer_settings();
            }
            HitAction::AndroidAllowNotifications => {
                #[cfg(target_os = "android")]
                crate::android::request_notification_permission();
            }
            HitAction::NewTab => {
                self.add_tab();
                self.request_redraw();
            }
            HitAction::CloseTab(index) => {
                self.close_group_at(index);
                if self.tabs.is_empty() {
                    event_loop.exit();
                }
            }
            HitAction::SelectTab(index) => self.select_group(index),
            HitAction::SettingsToggle => self.toggle_settings(),
            HitAction::SettingsClose => self.close_settings(),
            HitAction::WinMin => {
                if let Some(window) = &self.window {
                    window.set_minimized(true);
                }
            }
            HitAction::WinMax => {
                if let Some(window) = &self.window {
                    window.set_maximized(!window.is_maximized());
                }
            }
            HitAction::WinClose => {
                self.flush_save();
                self.save_session();
                event_loop.exit();
            }
            HitAction::ThemeMenuToggle => {
                self.ui.theme_menu_open = !self.ui.theme_menu_open;
                self.ui.starship_menu_open = false;
                self.request_redraw();
            }
            HitAction::StarshipMenuToggle => {
                self.ui.starship_menu_open = !self.ui.starship_menu_open;
                self.ui.theme_menu_open = false;
                self.request_redraw();
            }
            HitAction::Theme(id) => {
                if COLOR_THEMES.contains(&id.as_str()) {
                    self.config.theme = id;
                    self.ui.theme_menu_open = false;
                    self.apply_config();
                    self.schedule_save();
                }
            }
            HitAction::Mode(id) => {
                if is_valid_mode(&id) {
                    self.config.mode = id;
                    self.ui.theme_menu_open = false;
                    self.ui.starship_menu_open = false;
                    self.apply_config();
                    self.schedule_save();
                }
            }
            HitAction::OpenLink(url) => open_url(&url),
            HitAction::StarshipPick(palette) => {
                self.ui.starship_menu_open = false;
                self.pick_starship_theme(&palette);
            }
            HitAction::Look(id) => {
                if let Some(look) = self.presets.looks.get(&id) {
                    self.config.preset = id;
                    self.config.opacity = look.opacity;
                    self.apply_config();
                    self.schedule_save();
                }
            }
            HitAction::Slider(kind) => {
                self.ui.drag_slider = Some(kind);
                self.update_slider(kind, hit.rect, _x);
            }
            HitAction::FontFamily => {
                if !cfg!(target_os = "android") {
                    const FONTS: [&str; 3] =
                        ["JetBrainsMono Nerd Font", "JetBrains Mono", "monospace"];
                    let current = self.config.font_family.as_str();
                    let next = match FONTS.iter().position(|f| *f == current) {
                        Some(i) => FONTS[(i + 1) % FONTS.len()],
                        None => "JetBrainsMono Nerd Font",
                    };
                    self.config.font_family = next.to_string();
                    self.apply_config();
                    self.schedule_save();
                }
            }
            HitAction::ShellSelect(id) => self.select_shell(&id),
            HitAction::ShellInstallConfirm => self.confirm_shell_install(),
            HitAction::ShellInstallCancel => {
                self.ui.shell_pending = None;
                self.request_redraw();
            }
            HitAction::Noop => {}
            HitAction::RestoreSessionToggle => {
                self.config.restore_session = !self.config.restore_session;
                if !self.config.restore_session {
                    if let Err(err) = app_config::remove_session() {
                        eprintln!("darky: could not clear session: {err}");
                    }
                } else {
                    self.save_session();
                }
                self.schedule_save();
                self.request_redraw();
            }
            HitAction::Reset => {
                let defaults = Config::defaults(&self.presets);
                self.config = defaults;
                if let Err(err) = app_config::remove_session() {
                    eprintln!("darky: could not clear session: {err}");
                }
                // Reset also restores the active Starship palette on disk.
                let _ = integrations::apply_starship_palette(
                    &integrations::starship_config_path(),
                    &self.config.starship_theme,
                );
                self.ui.theme_menu_open = false;
                self.ui.starship_menu_open = false;
                self.ui.settings_notice = None;
                self.ui.settings_scroll = 0.0;
                self.apply_config();
                self.schedule_save();
            }
            HitAction::CopySelection => self.copy_selection(),
            HitAction::SelectAll => self.select_all(),
            HitAction::SearchToggle => self.toggle_search(),
            HitAction::PaletteToggle => {
                if self.palette_open {
                    self.close_palette();
                } else {
                    self.open_palette();
                }
            }
            HitAction::SelectionHandle(_) => {}
            HitAction::SelectionBlockToggle => self.toggle_block_selection(),
            HitAction::MobileKey(key) => self.handle_mobile_key(key, event_loop),
            HitAction::BroadcastToggle => {
                self.broadcast = BroadcastMode::Off;
                self.save_session();
                self.request_redraw();
            }
            HitAction::ZoomToggle => self.toggle_pane_zoom(),
            HitAction::FlowResume => {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.flow_paused = false;
                    let pty_id = tab.pty;
                    if let Some(id) = pty_id {
                        let _ = self.pty.write_bytes(id, b"\x11");
                    }
                }
                self.request_redraw();
            }
            HitAction::PaletteCommand(id) => self.execute_palette(&id),
            HitAction::HintPick(index) => {
                if self.hints_open && index < self.hint_matches.len() {
                    self.hint_picked = Some(index);
                    self.request_redraw();
                }
            }
            HitAction::HintOpen(index) => self.open_hint(index),
            HitAction::HintCopy(index) => self.copy_hint(index),
            HitAction::HintPaste(index) => self.paste_hint(index),
            HitAction::HintClose => self.close_hints(),
            HitAction::OverlayItem(index) => self.activate_list_item(index),
            HitAction::OverlayClose => {
                if self.list_mode.is_some() {
                    self.close_list();
                }
            }
            HitAction::KeybarPage(page) => {
                self.ui.mobile_keybar_page = page % 3;
                self.request_redraw();
            }
            HitAction::SelectionOpenUrl(url) => open_url(&url),
            HitAction::SelectionOutputBlock => self.select_output_block_for_selection(),
            HitAction::SelectionShare => self.share_selection(),
        }
    }

    fn set_soft_keyboard(&mut self, show: bool) {
        #[cfg(target_os = "android")]
        {
            if let Some(window) = &self.window {
                let result = if show {
                    let caps = winit::window::ImeCapabilities::new()
                        .with_hint_and_purpose()
                        .with_cursor_area();
                    let data = winit::window::ImeRequestData::default()
                        .with_hint_and_purpose(
                            winit::window::ImeHint::NONE,
                            winit::window::ImePurpose::Normal,
                        )
                        .with_cursor_area(
                            winit::dpi::LogicalPosition::new(0.0, 0.0).into(),
                            winit::dpi::LogicalSize::new(0.0, 0.0).into(),
                        );
                    let request = winit::window::ImeRequest::Enable(
                        winit::window::ImeEnableRequest::new(caps, data).unwrap(),
                    );
                    let result = window.request_ime_update(request);
                    if result.is_err() {
                        // Android hid the keyboard on its own (system Back);
                        // winit still thinks IME is enabled, so ask directly.
                        crate::android::show_soft_keyboard();
                    }
                    result
                } else {
                    let result = window.request_ime_update(winit::window::ImeRequest::Disable);
                    crate::android::hide_soft_keyboard();
                    result
                };
                log::info!(
                    "soft keyboard show={show} result={result:?} document={:?}",
                    crate::android::content_rect()
                );
            }
            self.ui.mobile_keyboard = show;
            self.request_redraw();
        }
        #[cfg(not(target_os = "android"))]
        let _ = show;
    }

    fn mobile_key_mods(&self) -> u8 {
        let mut mods = 0u8;
        if self.ui.mobile_ctrl {
            mods |= KITTY_MOD_CTRL;
        }
        if self.ui.mobile_alt {
            mods |= KITTY_MOD_ALT;
        }
        if self.ui.mobile_super {
            mods |= KITTY_MOD_SUPER;
        }
        mods
    }

    fn clear_mobile_key_mods(&mut self) {
        if !self.ui.mobile_ctrl_sticky {
            self.ui.mobile_ctrl = false;
        }
        if !self.ui.mobile_alt_sticky {
            self.ui.mobile_alt = false;
        }
        self.ui.mobile_super = false;
    }

    fn emit_mobile_key(&mut self, code: u32, text: Option<String>) {
        let mods = self.mobile_key_mods();
        let bytes = {
            let Some(tab) = self.tabs.get(self.active) else {
                return;
            };
            encode_mobile_key_bytes(&tab.terminal, code, text, mods)
        };
        self.clear_mobile_key_mods();
        if !bytes.is_empty() {
            self.last_input = Instant::now();
            if let Some(tab) = self.tabs.get_mut(self.active) {
                tab.selection = None;
            }
            self.send_active(&bytes);
        }
        self.request_redraw();
    }

    fn toggle_mobile_modifier(&mut self, ctrl: bool, now: Instant) {
        let double_tap = Duration::from_millis(400);
        if ctrl {
            if self.ui.mobile_ctrl_sticky {
                self.ui.mobile_ctrl_sticky = false;
                self.ui.mobile_ctrl = false;
                self.last_ctrl_tap = None;
            } else if self.ui.mobile_ctrl
                && self
                    .last_ctrl_tap
                    .is_some_and(|at| now.saturating_duration_since(at) < double_tap)
            {
                self.ui.mobile_ctrl_sticky = true;
                self.ui.mobile_ctrl = true;
                self.last_ctrl_tap = None;
            } else {
                self.ui.mobile_ctrl = !self.ui.mobile_ctrl;
                self.ui.mobile_ctrl_sticky = false;
                self.last_ctrl_tap = self.ui.mobile_ctrl.then_some(now);
            }
        } else if self.ui.mobile_alt_sticky {
            self.ui.mobile_alt_sticky = false;
            self.ui.mobile_alt = false;
            self.last_alt_tap = None;
        } else if self.ui.mobile_alt
            && self
                .last_alt_tap
                .is_some_and(|at| now.saturating_duration_since(at) < double_tap)
        {
            self.ui.mobile_alt_sticky = true;
            self.ui.mobile_alt = true;
            self.last_alt_tap = None;
        } else {
            self.ui.mobile_alt = !self.ui.mobile_alt;
            self.ui.mobile_alt_sticky = false;
            self.last_alt_tap = self.ui.mobile_alt.then_some(now);
        }
        self.request_redraw();
    }

    fn handle_mobile_key(&mut self, key: MobileKey, event_loop: &dyn ActiveEventLoop) {
        match key {
            MobileKey::Ctrl => self.toggle_mobile_modifier(true, Instant::now()),
            MobileKey::Alt => self.toggle_mobile_modifier(false, Instant::now()),
            MobileKey::Super => {
                self.ui.mobile_super = !self.ui.mobile_super;
                self.request_redraw();
            }
            MobileKey::Copy => {
                self.clear_mobile_key_mods();
                self.copy_selection();
            }
            MobileKey::Paste => {
                self.clear_mobile_key_mods();
                self.paste_into_terminal();
            }
            MobileKey::Keyboard => {
                self.clear_mobile_key_mods();
                let show = !self.ui.mobile_keyboard;
                self.set_soft_keyboard(show);
            }
            MobileKey::Pipe => self.emit_mobile_key('|' as u32, Some("|".to_string())),
            MobileKey::Slash => self.emit_mobile_key('/' as u32, Some("/".to_string())),
            MobileKey::Tilde => self.emit_mobile_key('~' as u32, Some("~".to_string())),
            MobileKey::Minus => self.emit_mobile_key('-' as u32, Some("-".to_string())),
            MobileKey::More => {
                self.clear_mobile_key_mods();
                if self.palette_open {
                    self.close_palette();
                } else {
                    self.open_palette();
                }
            }
            MobileKey::Hints => {
                self.clear_mobile_key_mods();
                self.open_hints();
            }
            MobileKey::Zoom => {
                self.clear_mobile_key_mods();
                self.toggle_pane_zoom();
            }
            MobileKey::Broadcast => {
                self.clear_mobile_key_mods();
                self.broadcast = match self.broadcast {
                    BroadcastMode::Off => BroadcastMode::AllTabs,
                    _ => BroadcastMode::Off,
                };
                self.request_redraw();
            }
            MobileKey::ReadOnly => {
                self.clear_mobile_key_mods();
                self.toggle_read_only();
            }
            MobileKey::Esc
            | MobileKey::Tab
            | MobileKey::Left
            | MobileKey::Up
            | MobileKey::Down
            | MobileKey::Right
            | MobileKey::Home
            | MobileKey::End
            | MobileKey::PgUp
            | MobileKey::PgDn
            | MobileKey::Delete
            | MobileKey::Insert
            | MobileKey::F1
            | MobileKey::F2
            | MobileKey::F3
            | MobileKey::F4
            | MobileKey::F5
            | MobileKey::F6 => {
                let code = match key {
                    MobileKey::Esc => KITTY_KEY_ESCAPE,
                    MobileKey::Tab => KITTY_KEY_TAB,
                    MobileKey::Left => KITTY_KEY_LEFT,
                    MobileKey::Up => KITTY_KEY_UP,
                    MobileKey::Down => KITTY_KEY_DOWN,
                    MobileKey::Right => KITTY_KEY_RIGHT,
                    MobileKey::Home => KITTY_KEY_HOME,
                    MobileKey::End => KITTY_KEY_END,
                    MobileKey::PgUp => KITTY_KEY_PAGE_UP,
                    MobileKey::PgDn => KITTY_KEY_PAGE_DOWN,
                    MobileKey::Delete => KITTY_KEY_DELETE,
                    MobileKey::Insert => KITTY_KEY_INSERT,
                    MobileKey::F1 => KITTY_KEY_F1,
                    MobileKey::F2 => KITTY_KEY_F1 + 1,
                    MobileKey::F3 => KITTY_KEY_F1 + 2,
                    MobileKey::F4 => KITTY_KEY_F1 + 3,
                    MobileKey::F5 => KITTY_KEY_F1 + 4,
                    MobileKey::F6 => KITTY_KEY_F1 + 5,
                    _ => unreachable!(),
                };
                let text = match key {
                    MobileKey::Esc => Some("\x1b".to_string()),
                    MobileKey::Tab => Some("\t".to_string()),
                    _ => None,
                };
                let _ = event_loop;
                self.emit_mobile_key(code, text);
            }
        }
    }

    fn handle_shortcut(&mut self, event: &KeyEvent, event_loop: &dyn ActiveEventLoop) -> bool {
        let mods = self.modifiers;
        let ctrl = mods.control_key();
        let shift = mods.shift_key();
        let alt = mods.alt_key();
        let pk = match event.physical_key {
            PhysicalKey::Code(code) => Some(code),
            PhysicalKey::Unidentified(_) => None,
        };

        if ctrl && !alt && !mods.meta_key() && pk == Some(KeyCode::Tab) && !self.tabs.is_empty() {
            let groups = self.group_ids();
            let n = groups.len();
            let current = self
                .active_group()
                .and_then(|g| groups.iter().position(|x| *x == g))
                .unwrap_or(0);
            let next = if shift {
                (current + n - 1) % n
            } else {
                (current + 1) % n
            };
            self.select_group(next);
            return true;
        }

        if shift && !ctrl && !alt && !mods.meta_key() {
            let dir: isize = match pk {
                Some(KeyCode::PageUp) => 1,
                Some(KeyCode::PageDown) => -1,
                _ => 0,
            };
            if dir != 0 {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    if !tab.terminal.alt_active() {
                        let page = tab.terminal.rows.saturating_sub(1).max(1) as isize;
                        let max = tab.terminal.max_scroll_offset() as isize;
                        let next = (tab.terminal.scroll_offset as isize + dir * page).clamp(0, max);
                        tab.terminal.scroll_offset = next as usize;
                    }
                }
                self.request_redraw();
                return true;
            }
        }

        let binding = shortcut_name(event, mods);
        if binding.is_empty() {
            return false;
        }

        if self.action_pressed("new_tab", &binding) {
            self.add_tab();
            return true;
        }
        if self.action_pressed("close_tab", &binding) {
            self.close_tab(self.active);
            if self.tabs.is_empty() {
                event_loop.exit();
            }
            return true;
        }
        if self.action_pressed("copy", &binding) {
            self.copy_selection();
            return true;
        }
        if self.action_pressed("paste", &binding) {
            self.paste_into_terminal();
            return true;
        }
        if self.action_pressed("search", &binding) {
            self.toggle_search();
            return true;
        }
        if self.action_pressed("palette", &binding) {
            self.open_palette();
            return true;
        }
        if self.action_pressed("split_right", &binding) {
            self.split_pane(SplitAxis::Columns);
            return true;
        }
        if self.action_pressed("split_down", &binding) {
            self.split_pane(SplitAxis::Rows);
            return true;
        }
        if self.action_pressed("settings", &binding) {
            self.toggle_settings();
            return true;
        }
        if self.action_pressed("clear_scrollback", &binding) {
            self.clear_scrollback();
            return true;
        }
        if self.action_pressed("zoom_in", &binding) {
            self.zoom_font(1.0);
            return true;
        }
        if self.action_pressed("zoom_out", &binding) {
            self.zoom_font(-1.0);
            return true;
        }
        if self.action_pressed("zoom_reset", &binding) {
            self.set_font_size(self.presets.defaults.font_size);
            return true;
        }
        if self.action_pressed("focus_left", &binding) {
            self.focus_pane_dir(-1, 0);
            return true;
        }
        if self.action_pressed("focus_right", &binding) {
            self.focus_pane_dir(1, 0);
            return true;
        }
        if self.action_pressed("focus_up", &binding) {
            self.focus_pane_dir(0, -1);
            return true;
        }
        if self.action_pressed("focus_down", &binding) {
            self.focus_pane_dir(0, 1);
            return true;
        }
        if self.action_pressed("prompt_prev", &binding) {
            self.jump_prompt(-1);
            return true;
        }
        if self.action_pressed("prompt_next", &binding) {
            self.jump_prompt(1);
            return true;
        }
        if self.action_pressed("copy_last_output", &binding) {
            self.copy_last_output();
            return true;
        }
        if self.action_pressed("jump_prev_error", &binding) {
            self.jump_error(-1);
            return true;
        }
        if self.action_pressed("jump_next_error", &binding) {
            self.jump_error(1);
            return true;
        }
        if self.action_pressed("open_last_output_pager", &binding) {
            self.open_last_output_pager();
            return true;
        }
        if self.action_pressed("toggle_pane_zoom", &binding) {
            self.toggle_pane_zoom();
            return true;
        }
        if self.action_pressed("equalize_splits", &binding) {
            self.equalize_splits();
            return true;
        }
        if self.action_pressed("rotate_split", &binding) {
            self.rotate_split();
            return true;
        }
        if self.action_pressed("swap_pane_next", &binding) {
            self.swap_pane_next();
            return true;
        }
        if self.action_pressed("hints", &binding) {
            self.open_hints();
            return true;
        }
        false
    }

    fn handle_key(&mut self, event: KeyEvent, event_loop: &dyn ActiveEventLoop) {
        let kitty_flags = match self.tabs.get(self.active) {
            Some(tab) => tab.terminal.kitty_keyboard_flags(),
            None => 0,
        };
        let modifier_only = is_modifier_key(&event.logical_key);
        // Modifier keys never produce legacy terminal input on their own, but
        // under Kitty's "report all keys" mode apps such as Neovim/Kakoune
        // expect their press/release events.
        if modifier_only && (kitty_flags & KITTY_KB_ALL_KEYS) == 0 {
            return;
        }
        #[cfg(target_os = "android")]
        if event.state == ElementState::Pressed
            && matches!(event.logical_key, Key::Named(NamedKey::BrowserBack))
        {
            if self.pending_paste.is_some() {
                self.cancel_paste();
                self.set_soft_keyboard(false);
            } else if self.pending_clipboard_read.is_some() {
                self.cancel_clipboard_read();
            } else if self.ui.android_help {
                self.ui.android_help = false;
                self.request_redraw();
            } else if self.list_mode.is_some() {
                self.close_list();
            } else if self.hints_open {
                self.close_hints();
            } else if self.palette_open {
                self.close_palette();
            } else if self.search_open {
                self.toggle_search();
            } else if self.ui.theme_menu_open || self.ui.starship_menu_open {
                self.ui.theme_menu_open = false;
                self.ui.starship_menu_open = false;
                self.request_redraw();
            } else if self.ui.settings_open {
                self.close_settings();
            } else if self.ui.mobile_keyboard {
                self.set_soft_keyboard(false);
            } else {
                self.flush_save();
                self.save_session();
                crate::android::move_task_to_back();
            }
            return;
        }
        if self.ui.android_help {
            if event.state == ElementState::Pressed
                && matches!(event.logical_key, Key::Named(NamedKey::Escape))
            {
                self.ui.android_help = false;
                self.request_redraw();
            }
            return;
        }
        if self.ui.shell_pending.is_some() {
            if event.state == ElementState::Pressed
                && matches!(event.logical_key, Key::Named(NamedKey::Escape))
            {
                self.ui.shell_pending = None;
                self.request_redraw();
            }
            return;
        }
        if self.ui.shell_installing.is_some() {
            return;
        }
        if self.ui.theme_menu_open || self.ui.starship_menu_open {
            if event.state == ElementState::Pressed
                && matches!(event.logical_key, Key::Named(NamedKey::Escape))
            {
                self.ui.theme_menu_open = false;
                self.ui.starship_menu_open = false;
                self.request_redraw();
            }
            return;
        }
        if self.pending_paste.is_some() {
            if event.state == ElementState::Pressed {
                match &event.logical_key {
                    Key::Named(NamedKey::Enter) => self.confirm_paste(),
                    Key::Named(NamedKey::Escape) => self.cancel_paste(),
                    _ => {}
                }
            }
            return;
        }
        if self.pending_clipboard_read.is_some() {
            if event.state == ElementState::Pressed {
                match &event.logical_key {
                    Key::Named(NamedKey::Enter) => self.confirm_clipboard_read(),
                    Key::Named(NamedKey::Escape) => self.cancel_clipboard_read(),
                    _ => {}
                }
            }
            return;
        }
        if self.hints_open {
            if event.state == ElementState::Pressed {
                self.handle_hints_key(&event);
            }
            return;
        }
        if self.list_mode.is_some() {
            if event.state == ElementState::Pressed {
                self.handle_list_key(&event);
            }
            return;
        }
        if self.palette_open {
            if event.state == ElementState::Pressed {
                self.handle_palette_key(&event);
            }
            return;
        }
        if self.search_open {
            if event.state == ElementState::Pressed {
                self.handle_search_key(&event);
            }
            return;
        }
        if event.state == ElementState::Pressed && self.handle_shortcut(&event, event_loop) {
            return;
        }
        let kitty_active = kitty_flags != 0;
        if event.state == ElementState::Released && (kitty_flags & KITTY_KB_REPORT_EVENTS) == 0 {
            return;
        }
        let mut effective_mods = self.modifiers;
        if self.ui.mobile_ctrl {
            effective_mods |= ModifiersState::CONTROL;
        }
        if self.ui.mobile_alt {
            effective_mods |= ModifiersState::ALT;
        }
        let input = build_key_input(&event, effective_mods, kitty_active);
        let bytes = {
            let Some(tab) = self.tabs.get(self.active) else {
                return;
            };
            if !kitty_active
                && input.code == KITTY_KEY_TAB
                && effective_mods.shift_key()
                && !effective_mods.control_key()
                && !effective_mods.alt_key()
            {
                vec![0x1b, b'[', b'Z']
            } else {
                tab.terminal.encode_key(&input)
            }
        };
        if bytes.is_empty() {
            return;
        }
        if event.state.is_pressed() {
            self.last_input = Instant::now();
            if !modifier_only {
                if self.ui.mobile_ctrl || self.ui.mobile_alt {
                    self.ui.mobile_ctrl = false;
                    self.ui.mobile_alt = false;
                }
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.selection = None;
                }
            }
        }
        self.send_active(&bytes);
        self.request_redraw();
    }

    fn handle_ime_commit(&mut self, text: &str) {
        self.ui.preedit.clear();
        if self.ui.shell_pending.is_some()
            || self.ui.shell_installing.is_some()
            || self.ui.theme_menu_open
            || self.ui.starship_menu_open
            || self.pending_paste.is_some()
            || self.pending_clipboard_read.is_some()
        {
            return;
        }
        if self.hints_open {
            let filtered: String = text
                .chars()
                .filter(|c| !c.is_control())
                .flat_map(char::to_lowercase)
                .collect();
            if !filtered.is_empty() {
                self.hint_filter.push_str(&filtered);
                self.refresh_hint_pick();
                self.request_redraw();
            }
            return;
        }
        if self.list_mode.is_some() {
            let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
            if !filtered.is_empty() {
                self.list_query.push_str(&filtered);
                self.list_selected = 0;
                self.refresh_list_entries();
                self.request_redraw();
            }
            return;
        }
        if self.palette_open {
            let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
            if !filtered.is_empty() {
                self.palette_query.push_str(&filtered);
                self.palette_selected = 0;
                if !self.palette_rename {
                    self.refresh_palette();
                }
                self.request_redraw();
            }
            return;
        }
        if self.search_open {
            let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
            if !filtered.is_empty() {
                self.search_query.push_str(&filtered);
                self.recompute_search();
                self.request_redraw();
            }
            return;
        }
        if text.is_empty() {
            return;
        }
        self.last_input = Instant::now();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = None;
        }
        // Soft keyboards usually deliver characters as key events, but some
        // (gesture typing, clipboard suggestions) send an IME commit instead.
        // Honor the mobile Ctrl/Alt latches either way.
        if self.ui.mobile_ctrl || self.ui.mobile_alt {
            let mut mods = self.modifiers;
            if self.ui.mobile_ctrl {
                mods |= ModifiersState::CONTROL;
            }
            if self.ui.mobile_alt {
                mods |= ModifiersState::ALT;
            }
            self.ui.mobile_ctrl = false;
            self.ui.mobile_alt = false;
            let mut chars = text.chars();
            let mut bytes = Vec::new();
            if let Some(first) = chars.next() {
                let mut kitty_mods = 0u8;
                if mods.shift_key() {
                    kitty_mods |= KITTY_MOD_SHIFT;
                }
                if mods.alt_key() {
                    kitty_mods |= KITTY_MOD_ALT;
                }
                if mods.control_key() {
                    kitty_mods |= KITTY_MOD_CTRL;
                }
                if mods.meta_key() {
                    kitty_mods |= KITTY_MOD_SUPER;
                }
                let lower = first.to_lowercase().next().unwrap_or(first);
                let input = KeyInput {
                    code: lower as u32,
                    shifted: None,
                    base_layout: None,
                    text: Some(first.to_string()),
                    mods: kitty_mods,
                    event_type: KeyEventType::Press,
                    keypad: false,
                };
                let encoded = self
                    .tabs
                    .get(self.active)
                    .map(|tab| tab.terminal.encode_key(&input))
                    .unwrap_or_default();
                if !encoded.is_empty() {
                    bytes.extend_from_slice(&encoded);
                } else if mods.alt_key() {
                    bytes.push(0x1b);
                }
            }
            for ch in chars {
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
            }
            self.send_active(&bytes);
        } else {
            self.send_active(text.as_bytes());
        }
        self.request_redraw();
    }

    fn grid_cell(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let grid = self.ui.grid?;
        if !grid.clip.contains(x, y) {
            return None;
        }
        let col = ((x - grid.origin_x) / grid.cell_w)
            .floor()
            .clamp(0.0, grid.cols.saturating_sub(1) as f32) as usize;
        let row = ((y - grid.origin_y) / grid.cell_h)
            .floor()
            .clamp(0.0, grid.rows.saturating_sub(1) as f32) as usize;
        Some((row, col))
    }

    /// Like `grid_cell`, but clamps to the nearest visible cell when the
    /// finger or mouse leaves the grid while extending a selection.
    fn grid_cell_clamped(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let grid = self.ui.grid?;
        if grid.cols == 0 || grid.rows == 0 {
            return None;
        }
        let col = ((x - grid.origin_x) / grid.cell_w)
            .floor()
            .clamp(0.0, grid.cols.saturating_sub(1) as f32) as usize;
        let row = ((y - grid.origin_y) / grid.cell_h)
            .floor()
            .clamp(0.0, grid.rows.saturating_sub(1) as f32) as usize;
        Some((row, col))
    }

    fn selection_handle_at(&self, x: f32, y: f32) -> Option<SelectionHandle> {
        let mut best: Option<(SelectionHandle, f32)> = None;
        for hit in &self.ui.hits {
            if let HitAction::SelectionHandle(kind) = &hit.action {
                if hit.rect.contains(x, y) {
                    let dx = x - hit.rect.center_x();
                    let dy = y - hit.rect.center_y();
                    let dist = dx * dx + dy * dy;
                    if best.is_none_or(|(_, best_dist)| dist < best_dist) {
                        best = Some((*kind, dist));
                    }
                }
            }
        }
        best.map(|(kind, _)| kind)
    }

    fn drag_selection_handle(&mut self, kind: SelectionHandle, x: f32, y: f32) {
        let Some((row, col)) = self.grid_cell_clamped(x, y) else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let abs = tab.terminal.absolute_row(row);
        let Some(selection) = tab.selection else {
            return;
        };
        let (mut start, mut end) = selection.normalized();
        match kind {
            SelectionHandle::Start => {
                start = (abs, col).min(end);
            }
            SelectionHandle::End => {
                end = (abs, col).max(start);
            }
        }
        let next = Selection {
            anchor: start,
            head: end,
            mode: selection.mode,
        };
        if tab.selection != Some(next) {
            tab.selection = Some(next);
            self.request_redraw();
        }
    }

    fn mouse_report_point(&self, x: f32, y: f32, clamped: bool) -> Option<(usize, usize)> {
        let grid = self.ui.grid?;
        if grid.cols == 0 || grid.rows == 0 {
            return None;
        }
        if !clamped && !grid.clip.contains(x, y) {
            return None;
        }
        let pixel = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.terminal.mouse_encoding == MouseEncoding::SgrPixel);
        if pixel {
            let max_x = ((grid.cols as f32 * grid.cell_w).ceil() as usize).saturating_sub(1);
            let max_y = ((grid.rows as f32 * grid.cell_h).ceil() as usize).saturating_sub(1);
            let px = ((x - grid.origin_x).max(0.0).floor() as usize).min(max_x);
            let py = ((y - grid.origin_y).max(0.0).floor() as usize).min(max_y);
            Some((px, py))
        } else {
            let col = ((x - grid.origin_x) / grid.cell_w)
                .floor()
                .clamp(0.0, grid.cols.saturating_sub(1) as f32) as usize;
            let row = ((y - grid.origin_y) / grid.cell_h)
                .floor()
                .clamp(0.0, grid.rows.saturating_sub(1) as f32) as usize;
            Some((col, row))
        }
    }

    fn send_mouse_report(&mut self, button: u8, kind: MouseReport, col: usize, row: usize) {
        let bytes = {
            let Some(tab) = self.tabs.get(self.active) else {
                return;
            };
            encode_mouse(&tab.terminal, button, kind, col, row, self.modifiers)
        };
        if let Some(bytes) = bytes {
            self.send_active(&bytes);
            self.last_input = Instant::now();
        }
    }

    fn pointer_in_terminal(&self, x: f32, y: f32) -> bool {
        self.ui.term_rect.is_some_and(|rect| rect.contains(x, y))
            && self.ui.grid.is_some_and(|grid| grid.clip.contains(x, y))
    }

    fn resize_direction(&self, x: f32, y: f32) -> Option<ResizeDirection> {
        if cfg!(target_os = "android") {
            return None;
        }
        let window = self.window.as_ref()?;
        if window.is_maximized() {
            return None;
        }
        let size = window.surface_size();
        let (w, h) = (size.width as f32, size.height as f32);
        let e = 6.0 * window.scale_factor() as f32;
        let (l, r, t, b) = (x < e, x > w - e, y < e, y > h - e);
        Some(match (l, r, t, b) {
            (true, _, true, _) => ResizeDirection::NorthWest,
            (_, true, true, _) => ResizeDirection::NorthEast,
            (true, _, _, true) => ResizeDirection::SouthWest,
            (_, true, _, true) => ResizeDirection::SouthEast,
            (true, ..) => ResizeDirection::West,
            (_, true, ..) => ResizeDirection::East,
            (_, _, true, _) => ResizeDirection::North,
            (_, _, _, true) => ResizeDirection::South,
            _ => return None,
        })
    }

    fn handle_pointer_button(
        &mut self,
        state: ElementState,
        position: PhysicalPosition<f64>,
        source: ButtonSource,
        event_loop: &dyn ActiveEventLoop,
    ) {
        let x = position.x as f32;
        let y = position.y as f32;
        let now = Instant::now();
        let touch_finger = match source {
            ButtonSource::Touch { finger_id, .. } => Some(finger_id),
            // Synthetic touches from adb / instrumentation arrive with an
            // unknown tool type; Android never forwards real mice through
            // this event source, so treat it as a primary finger.
            #[cfg(target_os = "android")]
            ButtonSource::Unknown(_) => Some(FingerId::from_raw(0)),
            _ => None,
        };
        let button = source.mouse_button().or({
            #[cfg(target_os = "android")]
            if touch_finger.is_some() {
                Some(MouseButton::Left)
            } else {
                None
            }
            #[cfg(not(target_os = "android"))]
            None
        });

        if let Some(finger_id) = touch_finger {
            if self.handle_touch_button(state, finger_id, x, y, event_loop) {
                return;
            }
        }

        match state {
            ElementState::Pressed => {
                if self.pending_clipboard_read.is_some() {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        match hit.action {
                            HitAction::ClipboardReadConfirm => self.confirm_clipboard_read(),
                            HitAction::ClipboardReadCancel => self.cancel_clipboard_read(),
                            _ => {}
                        }
                    }
                    return;
                }
                if self.pending_paste.is_some() {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        match hit.action {
                            HitAction::PasteConfirm => self.confirm_paste(),
                            HitAction::PasteCancel => self.cancel_paste(),
                            _ => {}
                        }
                    }
                    return;
                }
                if self.palette_open {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        if matches!(hit.action, HitAction::PaletteItem(_)) {
                            self.handle_hit(hit, x, y, event_loop);
                        } else {
                            self.close_palette();
                        }
                    } else {
                        self.close_palette();
                    }
                    return;
                }
                if self.hints_open {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        match hit.action {
                            HitAction::HintPick(_)
                            | HitAction::HintOpen(_)
                            | HitAction::HintCopy(_)
                            | HitAction::HintPaste(_)
                            | HitAction::HintClose
                            | HitAction::MobileKey(_)
                            | HitAction::KeybarPage(_) => {
                                self.handle_hit(hit, x, y, event_loop);
                            }
                            _ => self.close_hints(),
                        }
                    } else {
                        self.close_hints();
                    }
                    return;
                }
                if self.list_mode.is_some() {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        match hit.action {
                            HitAction::OverlayItem(_) | HitAction::OverlayClose => {
                                self.handle_hit(hit, x, y, event_loop);
                            }
                            HitAction::MobileKey(key) => {
                                self.handle_mobile_key(key, event_loop);
                            }
                            HitAction::KeybarPage(page) => {
                                self.ui.mobile_keybar_page = page % 3;
                                self.request_redraw();
                            }
                            _ => self.close_list(),
                        }
                    } else {
                        self.close_list();
                    }
                    return;
                }
                if button == Some(MouseButton::Left) {
                    if let Some(kind) = self.ui.hit_at(x, y).and_then(|hit| match &hit.action {
                        HitAction::SelectionHandle(_) => self.selection_handle_at(x, y),
                        _ => None,
                    }) {
                        self.selection_handle_drag = Some(kind);
                        return;
                    }
                }
                if button == Some(MouseButton::Left) {
                    if let Some(dir) = self.resize_direction(x, y) {
                        if let Some(window) = &self.window {
                            let _ = window.drag_resize_window(dir);
                        }
                        return;
                    }
                }
                if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                    match (button, &hit.action) {
                        (Some(MouseButton::Left), _) => self.handle_hit(hit, x, y, event_loop),
                        (Some(MouseButton::Middle), HitAction::SelectTab(i)) => {
                            let i = *i;
                            self.close_group_at(i);
                            if self.tabs.is_empty() {
                                event_loop.exit();
                            }
                        }
                        _ => {}
                    }
                    return;
                }
                self.ui.theme_menu_open = false;
                self.ui.starship_menu_open = false;
                if button == Some(MouseButton::Left)
                    && self.ui.topbar_rect.is_some_and(|rect| rect.contains(x, y))
                {
                    let double = self.last_topbar_click.is_some_and(|t| {
                        now.saturating_duration_since(t) < Duration::from_millis(400)
                    });
                    if double {
                        if let Some(window) = &self.window {
                            window.set_maximized(!window.is_maximized());
                        }
                        self.last_topbar_click = None;
                    } else {
                        self.last_topbar_click = Some(now);
                        if let Some(window) = &self.window {
                            let _ = window.drag_window();
                        }
                    }
                    return;
                }
                if button == Some(MouseButton::Left) {
                    if let Some(handle) = self.split_handle_at(x, y) {
                        self.split_drag = Some(SplitDrag {
                            path: handle.path,
                            axis: if handle.columns {
                                SplitAxis::Columns
                            } else {
                                SplitAxis::Rows
                            },
                            area: handle.area,
                        });
                        self.apply_split_drag(x, y);
                        return;
                    }
                }
                if self.focus_pane_at(x, y) {
                    return;
                }
                if self.pointer_in_terminal(x, y) {
                    self.last_input = now;
                    if button == Some(MouseButton::Left)
                        && self.modifiers.control_key()
                        && !self.modifiers.alt_key()
                    {
                        if self.modifiers.shift_key() {
                            if self.select_command_output_at(x, y) {
                                return;
                            }
                        } else if let Some(url) = self.link_at(x, y) {
                            open_url(&url);
                            return;
                        }
                    }
                    let mouse_mode = self
                        .tabs
                        .get(self.active)
                        .map(|tab| tab.terminal.mouse_mode);
                    let bypass = self.modifiers.shift_key();
                    if let (Some(mode), Some((col, row))) =
                        (mouse_mode, self.mouse_report_point(x, y, false))
                    {
                        if mode != MouseMode::Off && !bypass {
                            if let Some(button_code) = mouse_button_code(button) {
                                self.mouse_button_down = Some(button_code);
                                self.send_mouse_report(button_code, MouseReport::Press, col, row);
                            }
                            let _ = &mode;
                            return;
                        }
                    }
                    if gesture_starts_selection(button) {
                        if let Some((row, col)) = self.grid_cell(x, y) {
                            let count = match self.last_click {
                                Some((at, cell, n))
                                    if now.saturating_duration_since(at)
                                        < Duration::from_millis(400)
                                        && cell == (row, col) =>
                                {
                                    n.saturating_add(1).min(3)
                                }
                                _ => 1,
                            };
                            self.last_click = Some((now, (row, col), count));
                            if let Some(tab) = self.tabs.get_mut(self.active) {
                                let abs = tab.terminal.absolute_row(row);
                                let (anchor, head) = if self.modifiers.shift_key() {
                                    (
                                        tab.selection.map(|sel| sel.anchor).unwrap_or((abs, col)),
                                        (abs, col),
                                    )
                                } else if count >= 2 {
                                    let line = tab
                                        .terminal
                                        .view_line(row, tab.terminal.scroll_offset)
                                        .cloned();
                                    let Some(line) = line else {
                                        return;
                                    };
                                    let selection = if count >= 3 {
                                        Selection {
                                            anchor: (abs, 0),
                                            head: (abs, line.cells.len().saturating_sub(1)),
                                            mode: SelectionMode::Linear,
                                        }
                                    } else {
                                        word_selection_in_line(&line, abs, col, &self.config.word_chars)
                                    };
                                    (selection.anchor, selection.head)
                                } else {
                                    ((abs, col), (abs, col))
                                };
                                let mode = if self.selection_block
                                    || (self.modifiers.control_key() && self.modifiers.alt_key())
                                {
                                    SelectionMode::Block
                                } else {
                                    SelectionMode::Linear
                                };
                                tab.selection = Some(Selection {
                                    anchor,
                                    head,
                                    mode,
                                });
                            }
                            self.selection_drag = true;
                            self.selection_drag_keep = count >= 2;
                            self.request_redraw();
                        }
                    }
                }
            }
            ElementState::Released => {
                if self.split_drag.take().is_some() {
                    self.save_session();
                    self.request_redraw();
                    return;
                }
                if self.selection_handle_drag.take().is_some() {
                    self.request_redraw();
                }
                if self.ui.drag_slider.take().is_some() {
                    self.request_redraw();
                }
                if self.selection_drag && button == Some(MouseButton::Left) {
                    self.selection_drag = false;
                    let keep = std::mem::take(&mut self.selection_drag_keep);
                    let empty = !keep
                        && self.tabs.get(self.active).is_some_and(|tab| {
                            tab.selection.is_some_and(|sel| sel.anchor == sel.head)
                        });
                    if empty {
                        if let Some(tab) = self.tabs.get_mut(self.active) {
                            tab.selection = None;
                        }
                    }
                    self.request_redraw();
                }
                if let Some(button_code) = self.mouse_button_down.take() {
                    if button == mouse_button_from_code(button_code) {
                        if let Some((col, row)) = self.mouse_report_point(x, y, true) {
                            self.send_mouse_report(button_code, MouseReport::Release, col, row);
                        }
                    }
                }
            }
        }
    }

    fn link_at(&self, x: f32, y: f32) -> Option<String> {
        let (row, col) = self.grid_cell(x, y)?;
        let tab = self.tabs.get(self.active)?;
        if let Some(url) = url_at_view_cell(&tab.terminal, row, col) {
            return Some(url);
        }
        let cell = tab
            .terminal
            .view_line(row, tab.terminal.scroll_offset)?
            .cells
            .get(col)?;
        let id = cell.hyperlink?;
        tab.terminal.hyperlinks.get(&id).cloned()
    }

    fn split_handle_at(&self, x: f32, y: f32) -> Option<SplitHandleUi> {
        let tol = 4.0 * self.ui_scale();
        self.last_handles.iter().find_map(|handle| {
            let r = handle.rect;
            let inside = if handle.columns {
                x >= r.x - tol && x <= r.right() + tol && y >= r.y && y <= r.bottom()
            } else {
                y >= r.y - tol && y <= r.bottom() + tol && x >= r.x && x <= r.right()
            };
            inside.then(|| handle.clone())
        })
    }

    fn apply_split_drag(&mut self, x: f32, y: f32) {
        let Some(drag) = self.split_drag.clone() else {
            return;
        };
        let gap = 2.0 * self.ui_scale();
        let ratio = match drag.axis {
            SplitAxis::Columns => (x - drag.area.x - gap * 0.5) / (drag.area.w - gap).max(1.0),
            SplitAxis::Rows => (y - drag.area.y - gap * 0.5) / (drag.area.h - gap).max(1.0),
        };
        if let Some(group) = self.active_group() {
            if let Some(tree) = self.split_trees.get_mut(&group) {
                tree.set_ratio(&drag.path, ratio);
                self.request_redraw();
            }
        }
    }

    fn focus_pane_at(&mut self, x: f32, y: f32) -> bool {
        if self.last_panes.len() < 2 {
            return false;
        }
        let Some((tab_id, _)) = self
            .last_panes
            .iter()
            .find(|(_, rect)| rect.contains(x, y))
            .copied()
        else {
            return false;
        };
        let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
            return false;
        };
        if index == self.active {
            return false;
        }
        self.select_tab(index);
        true
    }

    /// Handle a finger touching the terminal viewport. Returns `true` when the
    /// touch was consumed as a terminal gesture; widget hits fall through to
    /// the regular click handler.
    fn handle_touch_button(
        &mut self,
        state: ElementState,
        finger_id: FingerId,
        x: f32,
        y: f32,
        event_loop: &dyn ActiveEventLoop,
    ) -> bool {
        if self.pending_paste.is_some()
            || self.pending_clipboard_read.is_some()
            || self.palette_open
            || self.hints_open
            || self.list_mode.is_some()
        {
            return false;
        }
        match state {
            ElementState::Pressed => {
                // Touch controls defer activation to release so a drag
                // anywhere on the settings panel scrolls it. Sliders are the
                // exception: they need immediate press-and-drag adjustment.
                if self.ui.settings_open && self.ui.panel_rect.is_some_and(|r| r.contains(x, y)) {
                    let slider_hit = self
                        .ui
                        .hit_at(x, y)
                        .is_some_and(|hit| matches!(hit.action, HitAction::Slider(_)));
                    if !slider_hit {
                        self.touch = Some(TouchGesture {
                            finger: finger_id,
                            start: (x, y),
                            last: (x, y),
                            started: Instant::now(),
                            moved: false,
                            long_press: false,
                            mode: TouchMode::Tap,
                            cell: None,
                            anchor: None,
                            initial_selection: None,
                            mouse_passthrough: false,
                            mouse_sent: false,
                            panel: true,
                            keybar: false,
                            keybar_swiped: false,
                        });
                        return true;
                    }
                }
                if self.ui.keybar_rect.is_some_and(|rect| rect.contains(x, y)) {
                    let keybar_hit = self.ui.hit_at(x, y).is_some_and(|hit| {
                        matches!(
                            hit.action,
                            HitAction::MobileKey(_) | HitAction::KeybarPage(_)
                        )
                    });
                    if keybar_hit || self.ui.hit_at(x, y).is_none() {
                        self.touch = Some(TouchGesture {
                            finger: finger_id,
                            start: (x, y),
                            last: (x, y),
                            started: Instant::now(),
                            moved: false,
                            long_press: false,
                            mode: TouchMode::Tap,
                            cell: None,
                            anchor: None,
                            initial_selection: None,
                            mouse_passthrough: false,
                            mouse_sent: false,
                            panel: false,
                            keybar: true,
                            keybar_swiped: false,
                        });
                        return true;
                    }
                }
                if self.ui.hit_at(x, y).is_some()
                    || self.ui.topbar_rect.is_some_and(|r| r.contains(x, y))
                    || self.ui.panel_rect.is_some_and(|r| r.contains(x, y))
                {
                    return false;
                }
                if !self.pointer_in_terminal(x, y) {
                    return false;
                }
                self.ui.theme_menu_open = false;
                self.ui.starship_menu_open = false;
                if self.focus_pane_at(x, y) {
                    // The pane grid updates on the next frame; consume this tap
                    // as the focus tap so it cannot select in the old pane.
                    return true;
                }
                let mouse_mode = self
                    .tabs
                    .get(self.active)
                    .map(|tab| tab.terminal.mouse_mode);
                let mouse_passthrough = mouse_mode.is_some_and(|mode| mode != MouseMode::Off)
                    && !self.modifiers.shift_key();
                let cell = self.grid_cell(x, y);
                let anchor = cell.and_then(|(row, col)| {
                    self.tabs
                        .get(self.active)
                        .map(|tab| (tab.terminal.absolute_row(row), col))
                });
                self.touch = Some(TouchGesture {
                    finger: finger_id,
                    start: (x, y),
                    last: (x, y),
                    started: Instant::now(),
                    moved: false,
                    long_press: false,
                    mode: TouchMode::Tap,
                    cell,
                    anchor,
                    initial_selection: None,
                    mouse_passthrough,
                    mouse_sent: false,
                    panel: false,
                    keybar: false,
                    keybar_swiped: false,
                });
                true
            }
            ElementState::Released => {
                let Some(touch) = self.touch.take() else {
                    return false;
                };
                if touch.finger != finger_id {
                    self.touch = Some(touch);
                    return false;
                }
                let now = Instant::now();
                if touch.keybar {
                    if !touch.moved && !touch.long_press {
                        if let Some(hit) = self.ui.hit_at(touch.start.0, touch.start.1).cloned() {
                            match hit.action {
                                HitAction::MobileKey(key) => {
                                    self.handle_mobile_key(key, event_loop);
                                }
                                HitAction::KeybarPage(page) => {
                                    self.ui.mobile_keybar_page = page % 3;
                                    self.request_redraw();
                                }
                                _ => {}
                            }
                        }
                    }
                    self.request_redraw();
                    return true;
                }
                if touch.panel {
                    if !touch.moved {
                        if let Some(hit) = self.ui.hit_at(touch.start.0, touch.start.1).cloned() {
                            self.handle_hit(hit, touch.start.0, touch.start.1, event_loop);
                        }
                    }
                } else if touch.long_press {
                    // Long-press selection is already live; keep it visible so
                    // the handles and Copy toolbar can be used.
                } else if touch.mouse_sent {
                    if let Some((col, row)) = self.mouse_report_point(x, y, true) {
                        self.send_mouse_report(0, MouseReport::Release, col, row);
                        self.last_mouse_cell = Some((col, row));
                    }
                    self.mouse_button_down = None;
                } else if touch.mouse_passthrough && !touch.moved {
                    if let Some((col, row)) = self.mouse_report_point(x, y, true) {
                        self.send_mouse_report(0, MouseReport::Press, col, row);
                        self.send_mouse_report(0, MouseReport::Release, col, row);
                        self.last_input = now;
                        self.last_mouse_cell = Some((col, row));
                    }
                } else if !touch.moved {
                    self.handle_touch_tap(touch.cell, now);
                } else if touch.mode == TouchMode::Select {
                    let empty = self
                        .tabs
                        .get(self.active)
                        .is_some_and(|tab| tab.selection.is_some_and(|sel| sel.anchor == sel.head));
                    if empty {
                        if let Some(tab) = self.tabs.get_mut(self.active) {
                            tab.selection = None;
                        }
                    }
                }
                self.request_redraw();
                true
            }
        }
    }

    fn handle_touch_tap(&mut self, cell: Option<(usize, usize)>, now: Instant) {
        if !self.ui.mobile_keyboard {
            self.set_soft_keyboard(true);
        }
        let Some((row, col)) = cell else {
            return;
        };
        let count = match self.last_click {
            Some((at, clicked, n))
                if now.saturating_duration_since(at) < Duration::from_millis(400)
                    && clicked == (row, col) =>
            {
                n.saturating_add(1).min(3)
            }
            _ => 1,
        };
        self.last_click = Some((now, (row, col), count));
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if count < 2 {
            tab.selection = None;
        } else if count >= 3 {
            tab.selection = line_selection_at(&tab.terminal, row);
        } else {
            let word_chars = self.config.word_chars.clone();
            tab.selection = word_selection_at_with(&tab.terminal, row, col, &word_chars);
        }
        self.request_redraw();
    }

    /// Turn a stationary press on the terminal into word selection. Runs from
    /// `about_to_wait` once the finger has been held for `TOUCH_LONG_PRESS`.
    fn trigger_touch_long_press(&mut self) {
        if self.touch.as_ref().is_some_and(|touch| {
            touch.keybar && !touch.moved && !touch.long_press
        }) {
            let Some((sx, sy)) = self.touch.as_ref().map(|touch| touch.start) else {
                return;
            };
            let Some(hit) = self.ui.hit_at(sx, sy).cloned() else {
                return;
            };
            if let HitAction::MobileKey(key) = hit.action {
                match key {
                    MobileKey::Ctrl => {
                        self.ui.mobile_ctrl = true;
                        self.ui.mobile_ctrl_sticky = true;
                        self.last_ctrl_tap = None;
                    }
                    MobileKey::Alt => {
                        self.ui.mobile_alt = true;
                        self.ui.mobile_alt_sticky = true;
                        self.last_alt_tap = None;
                    }
                    _ => return,
                }
                if let Some(touch) = self.touch.as_mut() {
                    touch.long_press = true;
                }
                self.request_redraw();
            }
            return;
        }
        let Some((row, col)) = self
            .touch
            .as_ref()
            .filter(|touch| !touch.panel && !touch.keybar && !touch.moved && !touch.long_press)
            .and_then(|touch| touch.cell)
        else {
            return;
        };
        let Some(mut selection) = self
            .tabs
            .get(self.active)
            .and_then(|tab| {
                let word_chars = self.config.word_chars.as_str();
                word_selection_at_with(&tab.terminal, row, col, word_chars)
            })
        else {
            return;
        };
        if self.selection_block {
            selection.mode = SelectionMode::Block;
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = Some(selection);
        }
        if let Some(touch) = self.touch.as_mut() {
            touch.long_press = true;
            touch.mode = TouchMode::Select;
            touch.anchor = Some(selection.anchor);
            touch.initial_selection = Some(selection);
        }
        self.last_input = Instant::now();
        self.request_redraw();
    }

    fn handle_touch_moved(&mut self, finger_id: FingerId, x: f32, y: f32) {
        let slop = 8.0 * self.ui_scale();
        let Some(mut touch) = self.touch.take() else {
            return;
        };
        if touch.finger != finger_id {
            self.touch = Some(touch);
            return;
        }
        let dx = x - touch.start.0;
        let dy = y - touch.start.1;
        if touch.keybar {
            if !touch.moved {
                if dx.abs() < slop && dy.abs() < slop {
                    self.touch = Some(touch);
                    return;
                }
                touch.moved = true;
            }
            if !touch.keybar_swiped {
                let threshold = slop * 2.0;
                let delta = if dx <= -threshold {
                    1
                } else if dx >= threshold {
                    -1
                } else {
                    0
                };
                if delta != 0 {
                    self.ui.mobile_keybar_page =
                        keybar_swipe_page(self.ui.mobile_keybar_page, delta);
                    touch.keybar_swiped = true;
                    touch.last = (x, y);
                    self.touch = Some(touch);
                    self.request_redraw();
                    return;
                }
            }
            touch.last = (x, y);
            self.touch = Some(touch);
            return;
        }
        if !touch.moved {
            if dx.abs() < slop && dy.abs() < slop {
                self.touch = Some(touch);
                return;
            }
            touch.moved = true;
            touch.mode = if touch.long_press {
                TouchMode::Select
            } else if touch.panel {
                TouchMode::Scroll
            } else if touch.mouse_passthrough {
                TouchMode::Mouse
            } else if dy.abs() >= dx.abs() {
                TouchMode::Scroll
            } else {
                TouchMode::Select
            };
        }
        let delta_y = y - touch.last.1;
        touch.last = (x, y);
        let mode = touch.mode;
        let panel = touch.panel;
        match mode {
            TouchMode::Scroll => {
                if panel {
                    if delta_y != 0.0 {
                        let next = settings_scroll_by_pixels(
                            self.ui.settings_scroll,
                            delta_y,
                            self.ui.max_settings_scroll,
                        );
                        if (next - self.ui.settings_scroll).abs() > 0.001 {
                            self.ui.settings_scroll = next;
                            self.request_redraw();
                        }
                    }
                } else if delta_y != 0.0 {
                    self.handle_wheel(
                        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, delta_y as f64)),
                        x,
                        y,
                    );
                }
            }
            TouchMode::Mouse => {
                if !touch.mouse_sent {
                    if let Some((col, row)) = self.mouse_report_point(x, y, true) {
                        self.send_mouse_report(0, MouseReport::Press, col, row);
                        self.mouse_button_down = Some(0);
                        self.last_mouse_cell = Some((col, row));
                        touch.mouse_sent = true;
                    }
                }
                if touch.mouse_sent {
                    if let Some((col, row)) = self.mouse_report_point(x, y, true) {
                        if self.last_mouse_cell != Some((col, row)) {
                            self.last_mouse_cell = Some((col, row));
                            self.send_mouse_report(0, MouseReport::Motion, col, row);
                        }
                    }
                }
            }
            TouchMode::Select => {
                let head = self.grid_cell_clamped(x, y).and_then(|(row, col)| {
                    self.tabs
                        .get(self.active)
                        .map(|tab| (tab.terminal.absolute_row(row), col))
                });
                if let Some(head) = head {
                    let next = touch_selection_update(touch.initial_selection, touch.anchor, head);
                    if let Some(mut selection) = next {
                        if self.selection_block {
                            selection.mode = SelectionMode::Block;
                        }
                        if let Some(tab) = self.tabs.get_mut(self.active) {
                            if tab.selection != Some(selection) {
                                tab.selection = Some(selection);
                                self.request_redraw();
                            }
                        }
                    }
                }
            }
            TouchMode::Tap => {}
        }
        self.touch = Some(touch);
    }

    fn handle_pointer_moved(&mut self, x: f32, y: f32) {
        if let Some(kind) = self.selection_handle_drag {
            self.drag_selection_handle(kind, x, y);
            return;
        }
        if self.split_drag.is_some() {
            self.apply_split_drag(x, y);
        }
        let pointer_shape = self
            .tabs
            .get(self.active)
            .map(|tab| tab.terminal.pointer_shape())
            .unwrap_or_default();
        let over_link = self.modifiers.control_key() && self.link_at(x, y).is_some();
        let over_handle = self.split_handle_at(x, y).map(|handle| handle.columns);
        let resize = if over_link || over_handle.is_some() {
            None
        } else {
            self.resize_direction(x, y)
        };
        #[cfg(not(target_os = "android"))]
        let hidden = pointer_hidden(pointer_shape, over_link, over_handle, resize.is_some());
        #[cfg(not(target_os = "android"))]
        if let Some(window) = &self.window {
            let icon = if over_link {
                CursorIcon::Pointer
            } else if let Some(columns) = over_handle {
                if columns {
                    CursorIcon::ColResize
                } else {
                    CursorIcon::RowResize
                }
            } else if let Some(direction) = resize {
                CursorIcon::from(direction)
            } else {
                cursor_icon_for_pointer_shape(pointer_shape)
            };
            window.set_cursor(WindowCursor::Icon(icon));
            window.set_cursor_visible(!hidden);
        }
        #[cfg(target_os = "android")]
        {
            let _ = resize;
            let icon = if over_link {
                PointerShape::Pointer.android_icon()
            } else if let Some(columns) = over_handle {
                if columns {
                    PointerShape::ResizeHorizontal.android_icon()
                } else {
                    PointerShape::ResizeVertical.android_icon()
                }
            } else {
                pointer_shape.android_icon()
            };
            if self.last_pointer_icon != Some(icon) {
                self.last_pointer_icon = Some(icon);
                crate::android::set_pointer_icon(icon);
            }
        }
        let old_hover = self.ui.hover;
        self.ui.hover = Some((x, y));
        let mut redraw = old_hover != Some((x, y));

        if self.split_drag.is_some() {
            return;
        }

        if let Some(kind) = self.ui.drag_slider {
            let rect = self.ui.hits.iter().rev().find_map(|hit| match &hit.action {
                HitAction::Slider(k) if *k == kind => Some(hit.rect),
                _ => None,
            });
            if let Some(rect) = rect {
                self.update_slider(kind, rect, x);
            }
            return;
        }

        if self.selection_drag {
            if let Some((row, col)) = self.grid_cell_clamped(x, y) {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    let abs = tab.terminal.absolute_row(row);
                    if let Some(selection) = &mut tab.selection {
                        if selection.head != (abs, col) {
                            selection.head = (abs, col);
                            self.selection_drag_keep = true;
                            redraw = true;
                        }
                    }
                }
            }
        }

        let mouse_mode = self
            .tabs
            .get(self.active)
            .map(|tab| tab.terminal.mouse_mode);
        let bypass = self.modifiers.shift_key();
        if let (Some(mode), Some((col, row))) = (mouse_mode, self.mouse_report_point(x, y, false)) {
            if mode != MouseMode::Off
                && !bypass
                && self.last_mouse_cell != Some((col, row))
                && (self.mouse_button_down.is_some() || mode == MouseMode::Move)
            {
                self.last_mouse_cell = Some((col, row));
                if let Some(button_code) = self.mouse_button_down {
                    if matches!(mode, MouseMode::Drag | MouseMode::Move) {
                        self.send_mouse_report(button_code, MouseReport::Motion, col, row);
                    }
                } else if mode == MouseMode::Move {
                    self.send_mouse_report(3, MouseReport::Motion, col, row);
                }
            }
        }

        if redraw {
            self.request_redraw();
        }
    }

    fn handle_wheel(&mut self, delta: MouseScrollDelta, x: f32, y: f32) {
        if self.pending_paste.is_some()
            || self.pending_clipboard_read.is_some()
            || self.palette_open
            || self.ui.shell_pending.is_some()
            || self.ui.shell_installing.is_some()
        {
            return;
        }
        if self.modifiers.control_key() {
            let lines = wheel_lines(delta);
            if lines > 0.0 {
                self.zoom_font(1.0);
            } else if lines < 0.0 {
                self.zoom_font(-1.0);
            }
            return;
        }
        if self.ui.settings_open {
            if let Some(panel) = self.ui.panel_rect {
                if panel.contains(x, y) {
                    let next = settings_scroll_from_delta(
                        self.ui.settings_scroll,
                        delta,
                        self.ui_scale(),
                        self.ui.max_settings_scroll,
                    );
                    if (next - self.ui.settings_scroll).abs() > 0.01 {
                        self.ui.settings_scroll = next;
                        self.request_redraw();
                    }
                    return;
                }
            }
        }
        let in_any_pane = self.last_panes.iter().any(|(_, rect)| rect.contains(x, y));
        if !in_any_pane && !self.pointer_in_terminal(x, y) {
            return;
        }
        if self.focus_pane_at(x, y) {
            // Focus follows the wheel; the next frame refreshes the active grid.
        }
        let lines = wheel_lines(delta);
        if let MouseScrollDelta::LineDelta(dx, _) = delta {
            if dx != 0.0 {
                let mouse_mode = self
                    .tabs
                    .get(self.active)
                    .map(|tab| tab.terminal.mouse_mode);
                if mouse_mode.is_some_and(|mode| mode != MouseMode::Off)
                    && !self.modifiers.shift_key()
                {
                    if let Some((col, row)) = self.mouse_report_point(x, y, false) {
                        let button = if dx < 0.0 { 66 } else { 67 };
                        self.send_mouse_report(button, MouseReport::Press, col, row);
                    }
                    return;
                }
            }
        }
        let rows = wheel_scroll_rows(delta, self.last_cell_px.1 as f32);
        if lines == 0.0 && rows == 0.0 {
            return;
        }
        let mouse_mode = self
            .tabs
            .get(self.active)
            .map(|tab| tab.terminal.mouse_mode);
        if mouse_mode.is_some_and(|mode| mode != MouseMode::Off) && !self.modifiers.shift_key() {
            if let Some((col, row)) = self.mouse_report_point(x, y, false) {
                let button = if rows > 0.0 { 64 } else { 65 };
                self.send_mouse_report(button, MouseReport::Press, col, row);
            }
            return;
        }
        if let Some((true, app_keys)) = self
            .tabs
            .get(self.active)
            .map(|t| {
                (
                    t.terminal.alt_active() && t.terminal.alternate_scroll,
                    t.terminal.app_cursor_keys,
                )
            })
        {
            // No scrollback on the alternate screen: let the app see arrow keys.
            let key: &[u8] = match (rows > 0.0, app_keys) {
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1b[A",
                (false, true) => b"\x1bOB",
                (false, false) => b"\x1b[B",
            };
            let count = rows.abs().ceil().clamp(1.0, 5.0) as usize;
            let data: Vec<u8> = key
                .iter()
                .copied()
                .cycle()
                .take(key.len() * count)
                .collect();
            self.send_active(&data);
            return;
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            let max_scroll = tab.terminal.max_scroll_offset();
            let (next, remainder) = apply_scroll_rows(
                tab.terminal.scroll_offset,
                max_scroll,
                self.scroll_remainder,
                rows,
            );
            self.scroll_remainder = remainder;
            if next != tab.terminal.scroll_offset {
                tab.terminal.scroll_offset = next;
                self.last_input = Instant::now();
                self.request_redraw();
            }
        }
    }

    fn ui_scale(&self) -> f32 {
        self.window
            .as_ref()
            .map(|window| window.scale_factor() as f32)
            .unwrap_or(1.0)
    }

    /// Reconcile the mobile keyboard flag with the real IME inset so that
    /// system Back (which hides the keyboard without notifying the app) keeps
    /// taps and the Kbd button in sync.
    #[cfg(target_os = "android")]
    fn sync_keyboard_state(&mut self, bottom: f32) {
        let Some(base) = self.ime_base_bottom else {
            self.ime_base_bottom = Some(bottom);
            return;
        };
        let visible = bottom > base + 64.0;
        if self.ui.mobile_keyboard != visible {
            self.ui.mobile_keyboard = visible;
            self.request_redraw();
        }
        if !visible && (bottom - base).abs() > 1.0 {
            // Navigation-bar inset changed while the keyboard was hidden.
            self.ime_base_bottom = Some(bottom);
        }
    }

    fn surface_insets(&self, width: u32, height: u32) -> Insets {
        #[cfg(target_os = "android")]
        {
            if let Some((left, top, right, bottom)) = crate::android::content_insets(width, height)
            {
                return Insets {
                    left,
                    top,
                    right,
                    bottom,
                };
            }
        }
        let _ = (width, height);
        Insets::default()
    }

    fn draw(&mut self) {
        let Some(window) = self.window.clone() else {
            return;
        };
        // Synchronized output holds presentation until the application ends
        // the frame, so intermediate PTY chunks never reach the screen.
        if let Some(tab) = self.tabs.get(self.active) {
            if tab.terminal.synchronized_output
                && self
                    .sync_started
                    .is_some_and(|started| started.elapsed() < SYNC_OUTPUT_TIMEOUT)
            {
                return;
            }
        }
        let size = window.surface_size();
        if size.width == 0 || size.height == 0 || self.gpu.is_none() || self.renderer.is_none() {
            return;
        }
        {
            let gpu = self.gpu.as_mut().unwrap();
            if gpu.config.width != size.width || gpu.config.height != size.height {
                let (cfg, transparent) = configure_surface(
                    &gpu.surface,
                    &gpu.adapter,
                    &gpu.device,
                    size.width,
                    size.height,
                );
                gpu.config = cfg;
                gpu.transparent = transparent;
            }
        }
        let scale = window.scale_factor() as f32;
        let now = Instant::now();
        let rtl = i18n::is_rtl(self.lang);
        let insets = self.surface_insets(size.width, size.height);
        #[cfg(target_os = "android")]
        self.sync_keyboard_state(insets.bottom);
        let mut layout = {
            let renderer = self.renderer.as_mut().unwrap();
            compute_layout(
                renderer,
                size.width as f32,
                size.height as f32,
                scale,
                &self.config,
                self.ui.settings_open,
                rtl,
                insets,
            )
        };
        layout.corner_radius = if window.is_maximized() {
            0.0
        } else {
            12.0 * scale
        };
        let has_background = self.background.is_some();
        layout.bg_alpha = if self.gpu.as_ref().is_some_and(|g| g.transparent) {
            self.config.opacity.clamp(0.6, 1.0)
        } else if has_background {
            // Opaque surfaces cannot composite the desktop, but they can still
            // let the in-app background image show through translucent quads.
            self.config.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let term_area = layout.term;
        let pane_rects = self.compute_pane_rects(term_area, scale);
        self.last_panes = pane_rects.clone();
        self.last_term_area = term_area;
        self.last_pad = layout.pad;
        let active_geom = self.resize_panes(&pane_rects, &layout);
        if let Some((rect, cols, rows)) = active_geom {
            self.last_cols = cols;
            self.last_rows = rows;
            if let Some(tab) = self.tabs.get(self.active) {
                let (cx, cy) = tab.terminal.cursor_position();
                let pad = layout.pad;
                let x = rect.x + pad + cx as f32 * layout.cell_w;
                let y = rect.y + pad + cy as f32 * layout.cell_h;
                #[allow(deprecated)]
                window.set_ime_cursor_area(
                    Position::Physical(PhysicalPosition::new(x.round() as i32, y.round() as i32)),
                    Size::Physical(PhysicalSize::new(
                        layout.cell_w.round().max(1.0) as u32,
                        layout.cell_h.round().max(1.0) as u32,
                    )),
                );
            }
        }
        let corner_radius = layout.corner_radius;
        let new_cell_px = (
            layout.cell_w.round().max(1.0) as u32,
            layout.cell_h.round().max(1.0) as u32,
        );
        self.last_cell_px = new_cell_px;

        let blink_on = self.blink_on(now);
        self.last_drawn_blink_phase = blink_on;

        self.scene.clear();
        let groups = self.group_ids();
        let rep_indices: Vec<usize> = (0..groups.len())
            .filter_map(|group_pos| self.group_rep_index(&groups, group_pos))
            .collect();
        let active_entry = self
            .active_group()
            .and_then(|group| groups.iter().position(|g| *g == group))
            .unwrap_or(0);
        self.ui.maximized = self
            .window
            .as_ref()
            .is_some_and(|window| window.is_maximized());
        let rep_titles: Vec<String> = rep_indices
            .iter()
            .filter_map(|&index| self.tabs.get(index).map(tab_display_title))
            .collect();
        let tabs_info: Vec<TabInfo> = rep_indices
            .iter()
            .zip(rep_titles.iter())
            .filter_map(|(&index, title)| {
                let tab = self.tabs.get(index)?;
                Some(TabInfo {
                    title: title.as_str(),
                    cwd: tab.cwd.as_str(),
                    tab_color: tab.tab_color,
                    read_only: tab.read_only,
                    has_bell_badge: tab.has_bell_badge,
                    has_unread_activity: tab.has_unread_activity,
                    silence_alert: tab.monitor_silence_secs.is_some() && tab.silence_notified,
                })
            })
            .collect();
        let theme_ref = resolve_theme(
            &self.presets,
            &self.config.theme,
            &self.config.mode,
            self.system_light,
        );
        let Some(theme_ref) = theme_ref else {
            return;
        };
        let search_overlay = if self.search_open {
            Some(SearchOverlay {
                query: self.search_query.clone(),
                case_sensitive: self.search_case,
                regex: self.search_regex,
                whole_word: self.search_whole_word,
                count: self.search_matches.len(),
                current: self.search_current,
            })
        } else {
            None
        };
        let palette_overlay = if self.palette_open {
            Some(PaletteOverlay {
                query: self.palette_query.clone(),
                items: self
                    .palette_filtered
                    .iter()
                    .map(|cmd| cmd.label.to_string())
                    .collect(),
                selected: self.palette_selected,
                rename: self.palette_rename,
            })
        } else {
            None
        };
        let active_selection = self
            .tabs
            .get(self.active)
            .and_then(|tab| view_selection(&tab.terminal, tab.selection));
        let broadcast_ids: HashSet<usize> = if matches!(self.broadcast, BroadcastMode::Off) {
            HashSet::new()
        } else {
            let table: Vec<(usize, usize, bool, bool)> = self
                .tabs
                .iter()
                .map(|tab| (tab.id, tab.group, tab.pty.is_some(), tab.read_only))
                .collect();
            broadcast_target_indices(&table, self.active, &self.broadcast)
                .into_iter()
                .filter_map(|index| self.tabs.get(index).map(|tab| tab.id))
                .collect()
        };
        let zoomed = self
            .active_group()
            .is_some_and(|group| self.zoomed_groups.contains(&group));
        let hints_overlay = if self.hints_open {
            Some(HintsOverlay {
                badges: self
                    .hint_matches
                    .iter()
                    .map(|hint| HintBadge {
                        label: hint.label.clone(),
                        row: hint.start_row,
                        col: hint.start_col,
                    })
                    .collect(),
                filter: self.hint_filter.clone(),
                picked: self.hint_picked,
            })
        } else {
            None
        };
        let list_overlay = self.list_mode.map(|mode| {
            let msg = messages(self.lang);
            let (title, placeholder) = match mode {
                ListMode::Snippets => ("Snippets", "Search snippets..."),
                ListMode::SshHosts => ("SSH manager", "Search SSH hosts..."),
                ListMode::Unicode => ("Unicode / Emoji", "Search name or U+2713..."),
            };
            let _ = msg;
            ListOverlay {
                title: title.to_string(),
                query: self.list_query.clone(),
                placeholder: placeholder.to_string(),
                items: self
                    .list_entries
                    .iter()
                    .map(|entry| ListOverlayItem {
                        label: entry.label.clone(),
                        sub: entry.sub.clone(),
                    })
                    .collect(),
                selected: self.list_selected,
            }
        });
        let selection_extras = self.selection_extras_for();
        let overlays = FrameOverlays {
            search: search_overlay,
            palette: palette_overlay,
            paste_confirm: self.pending_paste.is_some(),
            clipboard_read_confirm: self.pending_clipboard_read.is_some(),
            search_matches: &self.search_matches,
            search_current: if self.search_matches.is_empty() {
                None
            } else {
                Some(self.search_current)
            },
            split_handles: &self.last_handles,
            selection: active_selection,
            selection_extras: &selection_extras,
            hints: hints_overlay,
            list: list_overlay,
            broadcast: !matches!(self.broadcast, BroadcastMode::Off),
            zoomed,
        };
        let panes: Vec<PaneView> = self
            .last_panes
            .iter()
            .filter_map(|&(tab_id, rect)| {
                let index = self.tabs.iter().position(|tab| tab.id == tab_id)?;
                let tab = &self.tabs[index];
                Some(PaneView {
                    tab_id,
                    term: &tab.terminal,
                    rect,
                    selection: view_selection(&tab.terminal, tab.selection),
                    focused: index == self.active,
                    broadcast: broadcast_ids.contains(&tab_id),
                    flow_paused: tab.flow_paused,
                    bell_flash: tab.bell_flash_until.is_some_and(|until| until > now),
                })
            })
            .collect();
        {
            let builder = FrameBuilder::new(
                self.renderer.as_mut().unwrap(),
                &mut self.scene,
                &mut self.measure,
                layout,
                self.lang,
                &self.config,
                &self.presets,
                theme_ref,
                &mut self.ui,
                &tabs_info,
                active_entry,
                &panes,
                blink_on,
                overlays,
            );
            builder.build();
        }

        let mut images: Vec<(u64, &Image)> =
            self.logos.iter().map(|img| (img.id as u64, img)).collect();
        for &(tab_id, _) in &self.last_panes {
            if let Some(tab) = self.tabs.iter().find(|tab| tab.id == tab_id) {
                for (id, img) in &tab.terminal.graphics.images {
                    let key = ((tab_id as u64) << 32) | (*id as u64);
                    images.push((key, img));
                }
            }
        }
        let bg = theme_rgb(&theme_ref.background);
        let background = [
            bg[0] as f32 / 255.0,
            bg[1] as f32 / 255.0,
            bg[2] as f32 / 255.0,
        ];
        let opacity = self.config.opacity;
        self.ui.transparent = self.gpu.as_ref().is_some_and(|g| g.transparent);

        let gpu = self.gpu.as_mut().unwrap();
        let renderer = self.renderer.as_mut().unwrap();
        if let Some(bg) = self.background.as_mut() {
            if renderer.background_generation() != Some(bg.generation) {
                if let Some(pixels) = bg.pixels.take() {
                    let uploaded = renderer.upload_background(
                        &gpu.device,
                        &gpu.queue,
                        bg.generation,
                        bg.width,
                        bg.height,
                        &pixels,
                    );
                    if !uploaded {
                        eprintln!(
                            "darky: background image: texture upload failed ({}x{})",
                            bg.width, bg.height
                        );
                        renderer.clear_background();
                        self.background = None;
                    }
                }
            }
        } else if renderer.background_generation().is_some() {
            renderer.clear_background();
        }
        let frame = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                let (cfg, transparent) = configure_surface(
                    &gpu.surface,
                    &gpu.adapter,
                    &gpu.device,
                    gpu.config.width.max(1),
                    gpu.config.height.max(1),
                );
                gpu.config = cfg;
                gpu.transparent = transparent;
                window.request_redraw();
                return;
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return,
            wgpu::CurrentSurfaceTexture::Validation => {
                eprintln!("darky: surface texture validation error");
                return;
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        window.pre_present_notify();
        renderer.draw(
            &gpu.device,
            &gpu.queue,
            &view,
            gpu.config.width,
            gpu.config.height,
            &self.scene,
            &images,
            background,
            opacity,
            corner_radius,
            gpu.transparent,
            self.config.background_blur,
        );
        gpu.queue.present(frame);
    }

    fn drain_rc_requests(&mut self) {
        for envelope in rc::take_requests() {
            let reply = self.handle_rc_command(envelope.cmd);
            let _ = envelope.reply_tx.send(reply);
        }
    }

    fn rc_tab_index(
        &self,
        tab_id: Option<usize>,
        match_spec: Option<&str>,
    ) -> Result<usize, String> {
        if let Some(id) = tab_id {
            return self
                .tabs
                .iter()
                .position(|tab| tab.id == id)
                .ok_or_else(|| format!("no tab with id {id}"));
        }
        if let Some(spec) = match_spec.map(str::trim).filter(|spec| !spec.is_empty()) {
            if spec.eq_ignore_ascii_case("active") {
                return self
                    .tabs
                    .get(self.active)
                    .map(|_| self.active)
                    .ok_or_else(|| "no active tab".to_string());
            }
            if let Some(raw) = spec.strip_prefix("id:") {
                let id: usize = raw
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid tab id in match: {spec}"))?;
                return self
                    .tabs
                    .iter()
                    .position(|tab| tab.id == id)
                    .ok_or_else(|| format!("no tab matching {spec}"));
            }
            let (field, needle) = if let Some(rest) = spec.strip_prefix("title:") {
                ("title", rest)
            } else if let Some(rest) = spec.strip_prefix("cwd:") {
                ("cwd", rest)
            } else {
                ("", spec)
            };
            let needle = needle.trim().to_lowercase();
            let index = self.tabs.iter().position(|tab| {
                if needle.is_empty() {
                    return false;
                }
                match field {
                    "title" => tab_display_title(tab).to_lowercase().contains(&needle),
                    "cwd" => tab.cwd.to_lowercase().contains(&needle),
                    _ => {
                        tab_display_title(tab).to_lowercase().contains(&needle)
                            || tab.cwd.to_lowercase().contains(&needle)
                    }
                }
            });
            return index.ok_or_else(|| format!("no tab matching {spec}"));
        }
        if self.tabs.get(self.active).is_some() {
            Ok(self.active)
        } else {
            Err("no active tab".to_string())
        }
    }

    fn rc_tab_text(&self, index: usize, extent: &str) -> Result<String, String> {
        let Some(tab) = self.tabs.get(index) else {
            return Err("no such tab".to_string());
        };
        let term = &tab.terminal;
        match extent {
            "screen" | "viewport" => Ok(lines_plain_text(term.lines().iter())),
            "all" | "scrollback" | "history" => {
                let lines = term.searchable_lines();
                Ok(lines_plain_text(lines.iter().map(|(_, line)| *line)))
            }
            "last_cmd_output" | "last-cmd-output" | "output" => {
                Ok(last_output_text(term).unwrap_or_default())
            }
            other => Err(format!("unsupported get-text extent: {other}")),
        }
    }

    fn rc_launch_tab(
        &mut self,
        kind: &str,
        cwd: Option<String>,
        title: Option<String>,
        profile: Option<String>,
        argv: Vec<String>,
    ) -> Result<serde_json::Value, String> {
        let kind = kind.trim();
        if !matches!(kind, "tab" | "split-right" | "split-down") {
            return Err(format!("unsupported launch type: {kind}"));
        }
        if argv.iter().any(|arg| arg.contains('\0')) {
            return Err("launch argv contains a NUL byte".to_string());
        }
        let mut selected: Option<Profile> = None;
        if let Some(name) = profile
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            self.reload_profiles();
            let found = self
                .profiles
                .iter()
                .find(|candidate| candidate.name.eq_ignore_ascii_case(name))
                .cloned()
                .ok_or_else(|| format!("unknown profile: {name}"))?;
            selected = Some(found);
        }
        if !argv.is_empty() {
            let profile = selected.get_or_insert_with(|| {
                let mut profile = Profile::new(title.clone().unwrap_or_else(|| "rc".to_string()));
                profile.name.clear();
                profile
            });
            profile.command = Some(argv);
        }
        if let Some(profile) = &selected {
            self.apply_profile_config(profile);
        }
        let target_cwd = cwd.or_else(|| {
            selected
                .as_ref()
                .and_then(|profile| profile.initial_cwd.clone())
        });
        let index = if kind == "tab" {
            let (cols, rows) = new_tab_size(
                self.tabs
                    .get(self.active)
                    .map(|tab| (tab.terminal.cols, tab.terminal.rows)),
                self.last_cols,
                self.last_rows,
            );
            let group = self.next_group_id;
            self.next_group_id += 1;
            self.add_tab_at_profile(
                target_cwd.as_deref(),
                cols,
                rows,
                group,
                true,
                selected.as_ref(),
            )
            .ok_or_else(|| "could not create tab".to_string())?
        } else {
            let Some(active_tab) = self.tabs.get(self.active) else {
                return Err("no active pane".to_string());
            };
            let active_id = active_tab.id;
            let group = active_tab.group;
            let axis = if kind == "split-right" {
                SplitAxis::Columns
            } else {
                SplitAxis::Rows
            };
            let (cols, rows) =
                split_pane_size(active_tab.terminal.cols, active_tab.terminal.rows, axis);
            let split_cwd = target_cwd.or_else(|| {
                let cwd = active_tab.cwd.clone();
                darky_core::pty::cwd_exists(&cwd).then_some(cwd)
            });
            let index = self
                .add_tab_at_profile(
                    split_cwd.as_deref(),
                    cols.max(2),
                    rows.max(2),
                    group,
                    false,
                    selected.as_ref(),
                )
                .ok_or_else(|| "could not create split".to_string())?;
            let new_id = self.tabs[index].id;
            let replacement = SplitNode::Split {
                axis,
                ratio: 0.5,
                first: Box::new(SplitNode::Leaf { tab: active_id }),
                second: Box::new(SplitNode::Leaf { tab: new_id }),
            };
            match self.split_trees.get_mut(&group) {
                Some(tree) if tree.contains(active_id) => {
                    tree.replace_leaf(active_id, replacement);
                }
                _ => {
                    self.split_trees.insert(group, replacement);
                }
            }
            self.active = index;
            self.group_focus.insert(group, new_id);
            index
        };
        if let Some(title) = title.filter(|title| !title.trim().is_empty()) {
            if let Some(tab) = self.tabs.get_mut(index) {
                tab.custom_title = Some(title);
            }
        }
        let tab_id = self.tabs[index].id;
        let tab_cwd = self.tabs[index].cwd.clone();
        self.save_session();
        self.request_redraw();
        Ok(serde_json::json!({
            "id": tab_id,
            "kind": kind,
            "cwd": tab_cwd,
        }))
    }

    fn handle_rc_command(&mut self, cmd: rc::RcCommand) -> rc::RcReply {
        match self.execute_rc_command(cmd) {
            Ok(data) => rc::RcReply::ok(data),
            Err(err) => rc::RcReply::error(err),
        }
    }

    fn execute_rc_command(
        &mut self,
        cmd: rc::RcCommand,
    ) -> Result<serde_json::Value, String> {
        use rc::RcCommand;
        match cmd {
            RcCommand::Ls => {
                let tabs: Vec<serde_json::Value> = self
                    .tabs
                    .iter()
                    .enumerate()
                    .map(|(index, tab)| {
                        serde_json::json!({
                            "id": tab.id,
                            "title": tab_display_title(tab),
                            "cwd": tab.cwd,
                            "active": index == self.active,
                            "group": tab.group,
                            "profile": tab.profile_name,
                            "columns": tab.terminal.cols,
                            "rows": tab.terminal.rows,
                        })
                    })
                    .collect();
                Ok(serde_json::json!({"tabs": tabs}))
            }
            RcCommand::Launch {
                kind,
                cwd,
                title,
                profile,
                argv,
            } => self.rc_launch_tab(&kind, cwd, title, profile, argv),
            RcCommand::SendText {
                tab_id,
                match_spec,
                text,
            } => {
                let index = self.rc_tab_index(tab_id, match_spec.as_deref())?;
                let (id, pty_id, read_only) = {
                    let tab = &self.tabs[index];
                    (tab.id, tab.pty, tab.read_only)
                };
                if read_only {
                    return Err("tab is read-only".to_string());
                }
                let pty_id = pty_id.ok_or_else(|| "tab has no running shell".to_string())?;
                let bytes = text.replace("\r\n", "\r").replace('\n', "\r").into_bytes();
                self.pty.write_bytes(pty_id, &bytes)?;
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.selection = None;
                }
                self.last_input = Instant::now();
                self.request_redraw();
                Ok(serde_json::json!({"tab": id, "bytes": bytes.len()}))
            }
            RcCommand::GetText {
                tab_id,
                match_spec,
                extent,
            } => {
                let index = self.rc_tab_index(tab_id, match_spec.as_deref())?;
                let id = self.tabs[index].id;
                let text = self.rc_tab_text(index, &extent)?;
                Ok(serde_json::json!({
                    "tab": id,
                    "extent": extent,
                    "text": text,
                }))
            }
            RcCommand::FocusWindow {
                tab_id,
                match_spec,
            } => {
                let index = self.rc_tab_index(tab_id, match_spec.as_deref())?;
                self.select_tab(index);
                if let Some(window) = &self.window {
                    window.focus_window();
                }
                Ok(serde_json::json!({"tab": self.tabs[index].id}))
            }
            RcCommand::CloseWindow {
                tab_id,
                match_spec,
            } => {
                let index = self.rc_tab_index(tab_id, match_spec.as_deref())?;
                let id = self.tabs[index].id;
                self.close_tab(index);
                Ok(serde_json::json!({"closed": id}))
            }
            RcCommand::SetTabTitle {
                tab_id,
                match_spec,
                title,
            } => {
                let index = self.rc_tab_index(tab_id, match_spec.as_deref())?;
                let id = self.tabs[index].id;
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.custom_title = if title.trim().is_empty() {
                        None
                    } else {
                        Some(title.clone())
                    };
                }
                self.save_session();
                self.request_redraw();
                Ok(serde_json::json!({"tab": id, "title": title}))
            }
            RcCommand::SetFontSize { size, relative } => {
                let next = match relative {
                    Some(delta) => self.config.font_size + delta,
                    None => size,
                };
                if !next.is_finite() {
                    return Err("invalid font size".to_string());
                }
                self.set_font_size(next);
                Ok(serde_json::json!({"font_size": self.config.font_size}))
            }
            RcCommand::SetColors { pairs } => {
                let mut changed = false;
                for (key, value) in pairs {
                    let key = key.trim().to_ascii_lowercase();
                    let value = value.trim();
                    match key.as_str() {
                        "theme" | "color" => {
                            let (base, mode) = resolve_profile_theme(value, &self.presets)
                                .ok_or_else(|| format!("unknown theme: {value}"))?;
                            self.config.theme = base;
                            if let Some(mode) = mode {
                                self.config.mode = mode.to_string();
                            }
                            changed = true;
                        }
                        "mode" => {
                            if !is_valid_mode(value) {
                                return Err(format!("unknown mode: {value}"));
                            }
                            self.config.mode = value.to_string();
                            changed = true;
                        }
                        _ => return Err(format!("unsupported color key: {key}")),
                    }
                }
                if changed {
                    self.apply_config();
                    self.schedule_save();
                }
                Ok(serde_json::json!({"changed": changed}))
            }
            RcCommand::Notify {
                title,
                body,
                urgency,
            } => {
                let title = title.unwrap_or_else(|| "Darky".to_string());
                let body = body.unwrap_or_default();
                #[cfg(target_os = "android")]
                crate::android::post_notification_rich(&title, &body, None, urgency.unwrap_or(1));
                #[cfg(not(target_os = "android"))]
                {
                    let _ = urgency;
                    self.show_toast(
                        if body.is_empty() {
                            title
                        } else {
                            format!("{title}: {body}")
                        },
                        false,
                    );
                }
                Ok(serde_json::json!({"notified": true}))
            }
            RcCommand::Toast { message } => {
                self.show_toast(message, false);
                Ok(serde_json::json!({"toast": true}))
            }
            RcCommand::Vibrate { ms } => {
                let ms = ms.unwrap_or(25).clamp(1, 5000);
                #[cfg(target_os = "android")]
                crate::android::vibrate(ms);
                Ok(serde_json::json!({"vibrated": ms}))
            }
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.flush_save();
        if !self.tabs.is_empty() {
            self.save_session();
        }
        self.pty.close_all();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, _event_loop: &dyn ActiveEventLoop) {
        #[cfg(target_os = "android")]
        crate::android::start_session_service();
    }

    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        let mut attributes = WindowAttributes::default()
            .with_title("Darky")
            .with_surface_size(LogicalSize::new(980.0, 620.0))
            .with_min_surface_size(LogicalSize::new(640.0, 400.0))
            .with_decorations(false)
            .with_resizable(true)
            .with_transparent(true);
        if cfg!(not(target_os = "android")) {
            if let Some(icon) = window_icon() {
                attributes = attributes.with_window_icon(Some(icon));
            }
        }
        let window = match event_loop.create_window(attributes) {
            Ok(window) => window,
            Err(err) => {
                eprintln!("darky: could not create window: {err}");
                event_loop.exit();
                return;
            }
        };
        let window: Arc<dyn Window> = Arc::from(window);
        let window_id = window.id();
        let display_handle = event_loop.owned_display_handle();
        let mut instance_descriptor =
            wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display_handle));
        // wgpu creates one surface per enabled backend. On Android the Vulkan
        // Android-surface handle connects the native window to the Vulkan API,
        // which then makes EGL fail with "already connected" when presenting
        // through GLES. Present via GLES, which every Android device has.
        #[cfg(target_os = "android")]
        {
            instance_descriptor.backends = wgpu::Backends::GL;
        }
        #[cfg(not(target_os = "android"))]
        let _ = &mut instance_descriptor;
        let instance = wgpu::Instance::new(instance_descriptor);
        let surface = match instance.create_surface(Arc::clone(&window)) {
            Ok(surface) => surface,
            Err(err) => {
                eprintln!("darky: could not create surface: {err}");
                event_loop.exit();
                return;
            }
        };
        let adapter =
            match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })) {
                Ok(adapter) => adapter,
                Err(err) => {
                    eprintln!("darky: no compatible GPU adapter: {err}");
                    event_loop.exit();
                    return;
                }
            };
        // Android phones and GLES drivers commonly expose an adapter whose
        // compute/storage limits are below wgpu's full desktop defaults; the
        // renderer only needs uniform buffers and 2D textures.
        #[cfg(target_os = "android")]
        let required_limits = wgpu::Limits::downlevel_webgl2_defaults()
            .using_resolution(adapter.limits())
            .using_alignment(adapter.limits())
            .or_worse_values_from(&adapter.limits());
        #[cfg(not(target_os = "android"))]
        let required_limits = wgpu::Limits::default();
        let (device, queue) =
            match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("darky device"),
                required_features: wgpu::Features::empty(),
                required_limits,
                ..Default::default()
            })) {
                Ok(pair) => pair,
                Err(err) => {
                    eprintln!("darky: could not create GPU device: {err}");
                    event_loop.exit();
                    return;
                }
            };
        let size = window.surface_size();
        let (config, transparent) = configure_surface(
            &surface,
            &adapter,
            &device,
            size.width.max(1),
            size.height.max(1),
        );
        let mut renderer = Renderer::new(&device, &queue, config.format);
        renderer.mono_family = effective_mono(&self.config);

        self.window_id = Some(window_id);
        self.window = Some(window);
        self.renderer = Some(renderer);
        // The fresh renderer has no GPU textures yet; reload the configured
        // background into it on the apply_config below.
        self.background = None;
        self.background_path.clear();
        self.gpu = Some(Gpu {
            _instance: instance,
            surface,
            adapter,
            device,
            queue,
            config,
            transparent,
        });

        // Ask the platform IME to deliver composed text (Persian, CJK, dead keys).
        // Android starts with the soft keyboard hidden and shows it on tap.
        if cfg!(not(target_os = "android")) {
            #[allow(deprecated)]
            if let Some(window) = &self.window {
                window.set_ime_allowed(true);
            }
        }

        self.apply_config();
        #[cfg(target_os = "android")]
        crate::android::ensure_storage_access();
        // Size the first terminal to the real surface before spawning a shell
        // so the child never sees a startup SIGWINCH/clear-prompt race.
        if let Some(window) = self.window.as_ref() {
            let size = window.surface_size();
            if size.width > 0 && size.height > 0 {
                let scale = window.scale_factor() as f32;
                let rtl = i18n::is_rtl(self.lang);
                let insets = self.surface_insets(size.width, size.height);
                let layout = {
                    let renderer = self.renderer.as_mut().unwrap();
                    compute_layout(
                        renderer,
                        size.width as f32,
                        size.height as f32,
                        scale,
                        &self.config,
                        self.ui.settings_open,
                        rtl,
                        insets,
                    )
                };
                let cell_w = layout.cell_w.max(1.0);
                let cell_h = layout.cell_h.max(1.0);
                let pad = layout.pad;
                let term = layout.term;
                self.last_cols = (((term.w - 2.0 * pad).max(cell_w)) / cell_w)
                    .floor()
                    .max(1.0) as usize;
                self.last_rows = (((term.h - 2.0 * pad).max(cell_h)) / cell_h)
                    .floor()
                    .max(1.0) as usize;
                self.last_cell_px = (
                    layout.cell_w.round().max(1.0) as u32,
                    layout.cell_h.round().max(1.0) as u32,
                );
                self.last_pad = layout.pad;
            }
        }
        if self.tabs.is_empty() && !self.restore_session() {
            self.add_tab();
        }
        self.next_cwd_poll = Instant::now() + Duration::from_millis(450);
        self.request_redraw();
    }

    fn proxy_wake_up(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.drain_rc_requests();
        self.poll_zmodem_pick();
        self.drain_pty_events();
        #[cfg(target_os = "android")]
        for id in crate::android::take_notification_clicks() {
            self.notification_clicked(&id);
        }
        self.poll_shell_install();
        self.poll_starship_install();
        if self.config.close_on_exit && self.tabs.is_empty() {
            event_loop.exit();
        }
    }

    fn window_event(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if self.window_id != Some(window_id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                self.flush_save();
                self.save_session();
                event_loop.exit();
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::SurfaceResized(_) => {
                #[cfg(target_os = "android")]
                self.refresh_system_light_from_system();
                self.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                #[cfg(target_os = "android")]
                self.refresh_system_light_from_system();
                self.request_redraw();
            }
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                if focused {
                    #[cfg(target_os = "android")]
                    self.refresh_system_light_from_system();
                    if self.poll_cwds() {
                        self.request_redraw();
                    }
                    let report = self
                        .tabs
                        .get(self.active)
                        .is_some_and(|tab| tab.terminal.focus_reporting);
                    if report {
                        self.send_active(b"\x1b[I");
                    }
                } else if self
                    .tabs
                    .get(self.active)
                    .is_some_and(|tab| tab.terminal.focus_reporting)
                {
                    self.send_active(b"\x1b[O");
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                if let Some((x, y)) = self.ui.hover {
                    self.handle_pointer_moved(x, y);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => self.handle_key(event, event_loop),
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.ui.preedit.clear();
                self.handle_ime_commit(&text);
                self.request_redraw();
            }
            WindowEvent::Ime(Ime::Preedit(text, _)) => {
                if self.ui.preedit != text {
                    self.ui.preedit = text;
                    self.request_redraw();
                }
            }
            WindowEvent::Ime(Ime::Disabled) => {
                if self.ui.mobile_keyboard {
                    self.ui.mobile_keyboard = false;
                    self.request_redraw();
                }
            }
            WindowEvent::Ime(_) => {}
            WindowEvent::PointerMoved {
                position, source, ..
            } => match source {
                PointerSource::Touch { finger_id, .. } => {
                    if self.touch.is_some() {
                        self.handle_touch_moved(finger_id, position.x as f32, position.y as f32);
                    } else {
                        self.handle_pointer_moved(position.x as f32, position.y as f32);
                    }
                }
                #[cfg(target_os = "android")]
                PointerSource::Unknown => {
                    if self.touch.is_some() {
                        self.handle_touch_moved(
                            FingerId::from_raw(0),
                            position.x as f32,
                            position.y as f32,
                        );
                    } else {
                        self.handle_pointer_moved(position.x as f32, position.y as f32);
                    }
                }
                _ => self.handle_pointer_moved(position.x as f32, position.y as f32),
            },
            WindowEvent::PointerEntered { position, kind, .. } => {
                if !matches!(kind, winit::event::PointerKind::Touch(_)) {
                    self.handle_pointer_moved(position.x as f32, position.y as f32);
                }
            }
            WindowEvent::PointerLeft { kind, .. } => {
                let is_touch = matches!(kind, winit::event::PointerKind::Touch(_))
                    || (cfg!(target_os = "android")
                        && matches!(kind, winit::event::PointerKind::Unknown));
                if is_touch {
                    if let Some(touch) = self.touch.take() {
                        if touch.mouse_sent {
                            if let Some((col, row)) =
                                self.mouse_report_point(touch.last.0, touch.last.1, true)
                            {
                                self.send_mouse_report(0, MouseReport::Release, col, row);
                            }
                            self.mouse_button_down = None;
                        }
                    }
                }
                if self.ui.hover.take().is_some() {
                    self.request_redraw();
                }
                self.selection_drag = false;
                self.selection_drag_keep = false;
                self.selection_handle_drag = None;
            }
            WindowEvent::PointerButton {
                state,
                position,
                button,
                ..
            } => self.handle_pointer_button(state, position, button, event_loop),
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = self.ui.hover.unwrap_or((0.0, 0.0));
                self.handle_wheel(delta, x, y);
            }
            WindowEvent::DragEntered { id, .. } => {
                self.drop_state.enter();
                let Ok(transfer) = event_loop.data_transfer(id) else {
                    return;
                };
                let wanted = if transfer.has_type(&TypeHint::UriList) {
                    Some(TypeHint::UriList)
                } else if transfer.has_type(&TypeHint::Plaintext) {
                    Some(TypeHint::Plaintext)
                } else {
                    None
                };
                if let Some(type_) = wanted {
                    let _ = event_loop.set_valid_dnd_actions(id, &[DndAction::Copy]);
                    self.dnd_fetch = event_loop.fetch_data_transfer(id, &type_).ok();
                } else {
                    let _ = event_loop.set_valid_dnd_actions(id, &[]);
                    self.dnd_fetch = None;
                }
            }
            WindowEvent::DragDropped { .. } => {
                if let Some(paths) = self.drop_state.drop_pending() {
                    self.drop_paths(paths);
                }
            }
            WindowEvent::DragLeft { .. } => {
                self.dnd_fetch = None;
                self.drop_state.leave();
            }
            WindowEvent::DataTransferReceived { serial, value, .. } => {
                if self.dnd_fetch != Some(serial) {
                    return;
                }
                self.dnd_fetch = None;
                let paths = match value.type_().hint() {
                    Some(TypeHint::UriList) => match value.try_as_uris() {
                        Ok(uris) => uris
                            .iter()
                            .filter_map(|uri| file_uri_to_path(uri))
                            .collect(),
                        Err(_) => Vec::new(),
                    },
                    Some(TypeHint::Plaintext) => match value.try_as_string() {
                        Ok(text) => text
                            .lines()
                            .map(str::trim)
                            .filter(|line| looks_like_drop_path(line))
                            .map(str::to_string)
                            .collect(),
                        Err(_) => Vec::new(),
                    },
                    _ => Vec::new(),
                };
                if let Some(paths) = self.drop_state.data(paths) {
                    self.drop_paths(paths);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.drain_rc_requests();
        self.poll_zmodem_pick();
        self.finish_zmodem_if_done();
        self.poll_shell_install();
        self.poll_starship_install();
        if let Some(system_light) = self.appearance.poll() {
            self.update_system_light(system_light);
        }
        let now = Instant::now();
        self.flush_pending_resizes(now);
        let mut wake = now + Duration::from_secs(2);
        let mut animation_changed = false;
        for tab in &mut self.tabs {
            if let Some((deadline, ..)) = tab.pending_resize {
                wake = wake.min(deadline);
            }
            if let Some(until) = tab.bell_flash_until {
                if now >= until {
                    tab.bell_flash_until = None;
                    animation_changed = true;
                } else {
                    wake = wake.min(until);
                }
            }
            if tab.terminal.graphics.advance_animations(now) {
                animation_changed = true;
            }
            if let Some(deadline) = tab.terminal.graphics.next_animation_deadline() {
                wake = wake.min(deadline);
            }
        }
        let mut silent: Vec<(usize, String, u64)> = Vec::new();
        for (index, tab) in self.tabs.iter().enumerate() {
            if let Some(secs) = tab.monitor_silence_secs {
                if silence_due(tab.last_output_at, secs, tab.silence_notified, now) {
                    silent.push((index, tab_display_title(tab), secs));
                } else if !tab.silence_notified {
                    let deadline = tab.last_output_at + Duration::from_secs(secs);
                    if deadline > now {
                        wake = wake.min(deadline);
                    }
                }
            }
        }
        for (index, title, secs) in silent {
            if let Some(tab) = self.tabs.get_mut(index) {
                tab.silence_notified = true;
            }
            let (alert_title, body) = silence_notification_messages(&title, secs);
            self.show_toast(alert_title.clone(), false);
            self.post_tab_alert(&alert_title, &body);
            self.request_redraw();
        }
        if animation_changed {
            self.request_redraw();
        }

        if let Some(touch) = &self.touch {
            if !touch.panel && !touch.moved && !touch.long_press {
                let deadline = touch.started + TOUCH_LONG_PRESS;
                if now >= deadline {
                    self.trigger_touch_long_press();
                } else {
                    wake = wake.min(deadline);
                }
            }
        }

        if let Some(until) = self.toast_until {
            if now >= until {
                self.toast_until = None;
                self.ui.toast = None;
                self.request_redraw();
            } else {
                wake = wake.min(until);
            }
        }

        if !self.tabs.is_empty() && now >= self.next_cwd_poll {
            if self.poll_cwds() {
                self.request_redraw();
            }
            self.next_cwd_poll = now + Duration::from_millis(450);
        }
        if !self.tabs.is_empty() {
            wake = wake.min(self.next_cwd_poll);
        }

        if let Some(deadline) = self.save_deadline {
            if now >= deadline {
                self.flush_save();
            } else {
                wake = wake.min(deadline);
            }
        }

        if self.save_deadline.is_none() && now >= self.next_config_poll && self.poll_config(now) {
            self.request_redraw();
        }
        wake = wake.min(self.next_config_poll);

        if let Some(started) = self.sync_started {
            let deadline = started + SYNC_OUTPUT_TIMEOUT;
            if now >= deadline {
                self.sync_started = None;
                self.request_redraw();
            } else {
                wake = wake.min(deadline);
            }
        }

        if self.config.cursor_blink && !self.tabs.is_empty() {
            let phase = self.blink_on(now);
            if phase != self.last_drawn_blink_phase {
                self.request_redraw();
            }
            let term_blink = self
                .tabs
                .get(self.active)
                .map(|tab| tab.terminal.cursor_blink)
                .unwrap_or(true);
            if term_blink {
                let elapsed = now.saturating_duration_since(self.last_input).as_millis() as u64;
                let next_ms = (elapsed / 530 + 1) * 530;
                wake = wake.min(self.last_input + Duration::from_millis(next_ms));
            }
        }

        event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MouseReport {
    Press,
    Release,
    Motion,
}

fn mouse_button_code(button: Option<MouseButton>) -> Option<u8> {
    match button {
        Some(MouseButton::Left) => Some(0),
        Some(MouseButton::Middle) => Some(1),
        Some(MouseButton::Right) => Some(2),
        _ => None,
    }
}

/// Text selection and top-bar dragging are strictly left-button gestures;
/// right- and middle-clicks must never arm `selection_drag`.
fn gesture_starts_selection(button: Option<MouseButton>) -> bool {
    button == Some(MouseButton::Left)
}

fn mouse_button_from_code(code: u8) -> Option<MouseButton> {
    match code {
        0 => Some(MouseButton::Left),
        1 => Some(MouseButton::Middle),
        2 => Some(MouseButton::Right),
        _ => None,
    }
}

fn encode_mouse(
    term: &Terminal,
    button: u8,
    kind: MouseReport,
    col: usize,
    row: usize,
    mods: ModifiersState,
) -> Option<Vec<u8>> {
    let mut cb = button;
    let mut release_legacy = false;
    match kind {
        MouseReport::Motion => cb += 32,
        MouseReport::Release => {
            if !matches!(
                term.mouse_encoding,
                MouseEncoding::Sgr | MouseEncoding::SgrPixel
            ) {
                release_legacy = true;
            }
        }
        MouseReport::Press => {}
    }
    if release_legacy {
        cb = 3;
    }
    if mods.shift_key() {
        cb += 4;
    }
    if mods.alt_key() {
        cb += 8;
    }
    if mods.control_key() {
        cb += 16;
    }
    let limit = if term.mouse_encoding == MouseEncoding::SgrPixel {
        u16::MAX as usize
    } else {
        2047
    };
    let x = (col as u32 + 1).min(limit as u32) as usize;
    let y = (row as u32 + 1).min(limit as u32) as usize;
    match term.mouse_encoding {
        MouseEncoding::Sgr | MouseEncoding::SgrPixel => {
            let suffix = if kind == MouseReport::Release {
                'm'
            } else {
                'M'
            };
            Some(format!("\x1b[<{cb};{x};{y}{suffix}").into_bytes())
        }
        MouseEncoding::Urxvt => {
            let value = 32 + cb as u32;
            Some(format!("\x1b[{value};{x};{y}M").into_bytes())
        }
        MouseEncoding::X10 => {
            let mut out = vec![0x1b, b'[', b'M'];
            out.push(32u8.saturating_add(cb));
            out.push((32 + x).min(255) as u8);
            out.push((32 + y).min(255) as u8);
            Some(out)
        }
        MouseEncoding::Utf8 => {
            let mut out = vec![0x1b, b'[', b'M'];
            for value in [32 + cb as u32, 32 + x as u32, 32 + y as u32] {
                if let Some(ch) = char::from_u32(value.min(0x10FFFF)) {
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
            }
            Some(out)
        }
    }
}

fn wheel_lines(delta: MouseScrollDelta) -> f32 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => y,
        MouseScrollDelta::PixelDelta(pos) => {
            let y = pos.y as f32;
            if y.abs() < 1.0 {
                0.0
            } else {
                y / 48.0
            }
        }
        _ => 0.0,
    }
}

/// Rows per wheel notch, in the same sign convention as winit: positive
/// values mean the content moves down (revealing older scrollback).
const WHEEL_ROWS_PER_LINE: f32 = 3.0;

/// Convert a wheel/touchpad scroll delta into fractional scrollback rows.
fn wheel_scroll_rows(delta: MouseScrollDelta, cell_h: f32) -> f32 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => y * WHEEL_ROWS_PER_LINE,
        MouseScrollDelta::PixelDelta(pos) => {
            let h = if cell_h.is_finite() && cell_h > 0.0 {
                cell_h
            } else {
                16.0
            };
            pos.y as f32 / h
        }
        _ => 0.0,
    }
}

/// Apply a fractional row delta to the integer scroll offset, carrying the
/// remainder into the next event so touchpad scrolling never gets rounded
/// away to zero.
fn apply_scroll_rows(current: usize, max: usize, remainder: f32, delta_rows: f32) -> (usize, f32) {
    if !delta_rows.is_finite() {
        return (current, 0.0);
    }
    let remainder = if remainder.is_finite() {
        remainder
    } else {
        0.0
    };
    let total = remainder + delta_rows;
    let whole = total.trunc();
    let target = current as f32 + whole;
    if target < 0.0 {
        (0, 0.0)
    } else if target > max as f32 {
        (max, 0.0)
    } else {
        (target as usize, total - whole)
    }
}

fn physical_base_char(code: KeyCode) -> Option<char> {
    use KeyCode::*;
    Some(match code {
        KeyA => 'a',
        KeyB => 'b',
        KeyC => 'c',
        KeyD => 'd',
        KeyE => 'e',
        KeyF => 'f',
        KeyG => 'g',
        KeyH => 'h',
        KeyI => 'i',
        KeyJ => 'j',
        KeyK => 'k',
        KeyL => 'l',
        KeyM => 'm',
        KeyN => 'n',
        KeyO => 'o',
        KeyP => 'p',
        KeyQ => 'q',
        KeyR => 'r',
        KeyS => 's',
        KeyT => 't',
        KeyU => 'u',
        KeyV => 'v',
        KeyW => 'w',
        KeyX => 'x',
        KeyY => 'y',
        KeyZ => 'z',
        Digit0 => '0',
        Digit1 => '1',
        Digit2 => '2',
        Digit3 => '3',
        Digit4 => '4',
        Digit5 => '5',
        Digit6 => '6',
        Digit7 => '7',
        Digit8 => '8',
        Digit9 => '9',
        Backquote => '`',
        Minus => '-',
        Equal => '=',
        BracketLeft => '[',
        BracketRight => ']',
        Backslash => '\\',
        Semicolon => ';',
        Quote => '\'',
        Comma => ',',
        Period => '.',
        Slash => '/',
        IntlBackslash => '\\',
        Space => ' ',
        _ => return None,
    })
}

fn numpad_kitty_code(code: KeyCode) -> Option<u32> {
    use KeyCode::*;
    Some(match code {
        Numpad0 => 57399,
        Numpad1 => 57400,
        Numpad2 => 57401,
        Numpad3 => 57402,
        Numpad4 => 57403,
        Numpad5 => 57404,
        Numpad6 => 57405,
        Numpad7 => 57406,
        Numpad8 => 57407,
        Numpad9 => 57408,
        NumpadDecimal => 57409,
        NumpadDivide => 57410,
        NumpadMultiply => 57411,
        NumpadSubtract => 57412,
        NumpadAdd => 57413,
        NumpadEnter => 57414,
        NumpadEqual => 57415,
        NumpadComma => 57416,
        _ => return None,
    })
}

#[allow(deprecated)]
fn named_to_kitty(key: NamedKey, location: KeyLocation) -> Option<u32> {
    let right = location == KeyLocation::Right;
    Some(match key {
        NamedKey::Shift => {
            if right {
                KITTY_KEY_RIGHT_SHIFT
            } else {
                KITTY_KEY_LEFT_SHIFT
            }
        }
        NamedKey::Control => {
            if right {
                KITTY_KEY_RIGHT_CONTROL
            } else {
                KITTY_KEY_LEFT_CONTROL
            }
        }
        NamedKey::Alt => {
            if right {
                KITTY_KEY_RIGHT_ALT
            } else {
                KITTY_KEY_LEFT_ALT
            }
        }
        NamedKey::Meta => {
            if right {
                KITTY_KEY_RIGHT_META
            } else {
                KITTY_KEY_LEFT_META
            }
        }
        NamedKey::Super => {
            if right {
                KITTY_KEY_RIGHT_SUPER
            } else {
                KITTY_KEY_LEFT_SUPER
            }
        }
        NamedKey::Hyper => {
            if right {
                KITTY_KEY_RIGHT_HYPER
            } else {
                KITTY_KEY_LEFT_HYPER
            }
        }
        NamedKey::AltGraph => KITTY_KEY_ISO_LEVEL5_SHIFT,
        NamedKey::CapsLock => KITTY_KEY_CAPS_LOCK,
        NamedKey::ScrollLock => KITTY_KEY_SCROLL_LOCK,
        NamedKey::NumLock => KITTY_KEY_NUM_LOCK,
        NamedKey::PrintScreen => KITTY_KEY_PRINT_SCREEN,
        NamedKey::Pause => KITTY_KEY_PAUSE,
        NamedKey::ContextMenu => KITTY_KEY_MENU,
        NamedKey::MediaPlay => KITTY_KEY_MEDIA_PLAY,
        NamedKey::MediaPause => KITTY_KEY_MEDIA_PAUSE,
        NamedKey::MediaPlayPause => KITTY_KEY_MEDIA_PLAY_PAUSE,
        NamedKey::MediaRewind => KITTY_KEY_MEDIA_REWIND,
        NamedKey::MediaStop => KITTY_KEY_MEDIA_STOP,
        NamedKey::MediaFastForward => KITTY_KEY_MEDIA_FAST_FORWARD,
        NamedKey::MediaTrackNext => KITTY_KEY_MEDIA_TRACK_NEXT,
        NamedKey::MediaTrackPrevious => KITTY_KEY_MEDIA_TRACK_PREVIOUS,
        NamedKey::MediaRecord => KITTY_KEY_MEDIA_RECORD,
        NamedKey::Escape => KITTY_KEY_ESCAPE,
        NamedKey::Enter => KITTY_KEY_ENTER,
        NamedKey::Tab => KITTY_KEY_TAB,
        NamedKey::Backspace => KITTY_KEY_BACKSPACE,
        NamedKey::Insert => KITTY_KEY_INSERT,
        NamedKey::Delete => KITTY_KEY_DELETE,
        NamedKey::ArrowLeft => KITTY_KEY_LEFT,
        NamedKey::ArrowRight => KITTY_KEY_RIGHT,
        NamedKey::ArrowUp => KITTY_KEY_UP,
        NamedKey::ArrowDown => KITTY_KEY_DOWN,
        NamedKey::PageUp => KITTY_KEY_PAGE_UP,
        NamedKey::PageDown => KITTY_KEY_PAGE_DOWN,
        NamedKey::Home => KITTY_KEY_HOME,
        NamedKey::End => KITTY_KEY_END,
        NamedKey::F1 => KITTY_KEY_F1,
        NamedKey::F2 => KITTY_KEY_F1 + 1,
        NamedKey::F3 => KITTY_KEY_F1 + 2,
        NamedKey::F4 => KITTY_KEY_F1 + 3,
        NamedKey::F5 => KITTY_KEY_F1 + 4,
        NamedKey::F6 => KITTY_KEY_F1 + 5,
        NamedKey::F7 => KITTY_KEY_F1 + 6,
        NamedKey::F8 => KITTY_KEY_F1 + 7,
        NamedKey::F9 => KITTY_KEY_F1 + 8,
        NamedKey::F10 => KITTY_KEY_F1 + 9,
        NamedKey::F11 => KITTY_KEY_F1 + 10,
        NamedKey::F12 => KITTY_KEY_F1 + 11,
        NamedKey::F13 => KITTY_KEY_F1 + 12,
        NamedKey::F14 => KITTY_KEY_F1 + 13,
        NamedKey::F15 => KITTY_KEY_F1 + 14,
        NamedKey::F16 => KITTY_KEY_F1 + 15,
        NamedKey::F17 => KITTY_KEY_F1 + 16,
        NamedKey::F18 => KITTY_KEY_F1 + 17,
        NamedKey::F19 => KITTY_KEY_F1 + 18,
        NamedKey::F20 => KITTY_KEY_F1 + 19,
        NamedKey::F21 => KITTY_KEY_F1 + 20,
        NamedKey::F22 => KITTY_KEY_F1 + 21,
        NamedKey::F23 => KITTY_KEY_F1 + 22,
        NamedKey::F24 => KITTY_KEY_F1 + 23,
        NamedKey::F25 => KITTY_KEY_F1 + 24,
        NamedKey::F26 => KITTY_KEY_F1 + 25,
        NamedKey::F27 => KITTY_KEY_F1 + 26,
        NamedKey::F28 => KITTY_KEY_F1 + 27,
        NamedKey::F29 => KITTY_KEY_F1 + 28,
        NamedKey::F30 => KITTY_KEY_F1 + 29,
        NamedKey::F31 => KITTY_KEY_F1 + 30,
        NamedKey::F32 => KITTY_KEY_F1 + 31,
        NamedKey::F33 => KITTY_KEY_F1 + 32,
        NamedKey::F34 => KITTY_KEY_F1 + 33,
        NamedKey::F35 => KITTY_KEY_F1 + 34,
        _ => return None,
    })
}

fn build_key_input(event: &KeyEvent, mods: ModifiersState, kitty_active: bool) -> KeyInput {
    let shift = mods.shift_key();
    let ctrl = mods.control_key();
    let alt = mods.alt_key();
    let meta = mods.meta_key();
    let mut kitty_mods = 0u8;
    if shift {
        kitty_mods |= KITTY_MOD_SHIFT;
    }
    if alt {
        kitty_mods |= KITTY_MOD_ALT;
    }
    if ctrl {
        kitty_mods |= KITTY_MOD_CTRL;
    }
    if meta {
        kitty_mods |= KITTY_MOD_SUPER;
    }

    let pk = match event.physical_key {
        PhysicalKey::Code(code) => Some(code),
        PhysicalKey::Unidentified(_) => None,
    };
    let keypad = event.location == KeyLocation::Numpad;
    let unmod_char = match &event.key_without_modifiers {
        Key::Character(s) => s.chars().next(),
        _ => None,
    };
    let logical_named = match &event.logical_key {
        Key::Named(named) => Some(*named),
        // Android's KeyCharacterMap reports Enter/Tab/Escape/Backspace as
        // control characters, so winit surfaces them as `Character("\n")`
        // instead of named keys. Recover the named key from the physical code.
        Key::Character(s) if s.chars().all(|c| c.is_control()) => match pk {
            Some(KeyCode::Enter) | Some(KeyCode::NumpadEnter) => Some(NamedKey::Enter),
            Some(KeyCode::Tab) => Some(NamedKey::Tab),
            Some(KeyCode::Backspace) => Some(NamedKey::Backspace),
            Some(KeyCode::Escape) => Some(NamedKey::Escape),
            Some(KeyCode::Delete) => Some(NamedKey::Delete),
            _ => None,
        },
        _ => None,
    };
    let event_text = event.text.as_ref().map(|s| s.to_string());

    let mut code = None;
    let mut shifted = None;
    let mut base_layout = None;

    if kitty_active && keypad {
        if let Some(kp) = pk.and_then(numpad_kitty_code) {
            code = Some(kp);
        }
    }
    if code.is_none() {
        // Android reports Enter/Tab/Escape/Backspace as control characters
        // in key_without_modifiers; let the named-key recovery above win so
        // Kitty encoding uses the real functional key code (e.g. 13 for
        // Enter, not 10).
        if let Some(ch) = unmod_char.filter(|ch| !ch.is_control()) {
            let lower = ch.to_lowercase().next().unwrap_or(ch);
            code = Some(lower as u32);
            if shift {
                if let Some(text_char) = event_text.as_ref().and_then(|t| t.chars().next()) {
                    if text_char as u32 != lower as u32 && !text_char.is_control() {
                        shifted = Some(text_char as u32);
                    }
                }
            }
            if let Some(base_char) = pk.and_then(physical_base_char) {
                if base_char as u32 != lower as u32 {
                    base_layout = Some(base_char as u32);
                }
            }
        } else if let Some(named_code) =
            logical_named.and_then(|named| named_to_kitty(named, event.location))
        {
            code = Some(named_code);
        } else if let Some(ch) = event_text.as_ref().and_then(|t| t.chars().next()) {
            if !ch.is_control() {
                code = Some(ch as u32);
            }
        }
    }
    let code = code.unwrap_or(0);

    let text = if kitty_active {
        if !ctrl
            && !meta
            && !matches!(
                logical_named,
                Some(NamedKey::Enter)
                    | Some(NamedKey::Tab)
                    | Some(NamedKey::Escape)
                    | Some(NamedKey::Backspace)
            )
        {
            let printable = event_text
                .as_ref()
                .map(|t| t.chars().filter(|c| !c.is_control()).collect::<String>())
                .filter(|t| !t.is_empty())
                .or_else(|| {
                    unmod_char
                        .filter(|ch| !ch.is_control())
                        .map(|ch| ch.to_string())
                });
            printable
        } else {
            None
        }
    } else {
        let mut legacy_text: Option<String> = None;
        match logical_named {
            Some(NamedKey::Escape) => legacy_text = Some("\x1b".to_string()),
            Some(NamedKey::Enter) => legacy_text = Some("\r".to_string()),
            Some(NamedKey::Tab) => legacy_text = Some("\t".to_string()),
            Some(NamedKey::Backspace) => legacy_text = Some("\x7f".to_string()),
            _ => {}
        }
        if legacy_text.is_none() {
            legacy_text = event_text
                .as_ref()
                .map(|t| t.chars().filter(|c| !c.is_control()).collect::<String>())
                .filter(|t| !t.is_empty());
        }
        if legacy_text.is_none() {
            if let Some(ch) = unmod_char {
                if !ch.is_control() {
                    legacy_text = Some(ch.to_string());
                }
            }
        }
        if ctrl {
            if let Some(ch) = unmod_char {
                if ch.is_ascii_alphabetic() {
                    legacy_text = Some(ch.to_ascii_lowercase().to_string());
                }
            }
        }
        legacy_text
    };

    let event_type = if event.state == ElementState::Released {
        KeyEventType::Release
    } else if event.repeat {
        KeyEventType::Repeat
    } else {
        KeyEventType::Press
    };

    KeyInput {
        code,
        shifted,
        base_layout,
        text,
        mods: kitty_mods,
        event_type,
        keypad,
    }
}

/// Whether an OSC 99 notification should be shown given window focus.
/// `Invisible` is treated as background/unfocused until the platform exposes
/// a separate visibility signal.
fn notification_allowed(occasion: NotificationOccasion, focused: bool) -> bool {
    match occasion {
        NotificationOccasion::Always => true,
        NotificationOccasion::Unfocused | NotificationOccasion::Invisible => !focused,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClipboardReadSource {
    System,
    Primary,
    Cut(usize),
}

/// Which stores an OSC 52 write targets: system clipboard (`c`), virtual
/// PRIMARY (`p`/`s`) and cut buffers 0..7.
fn clipboard_write_destinations(targets: &str) -> (bool, bool, Vec<usize>) {
    let targets = if targets.is_empty() { "c" } else { targets };
    let mut system = false;
    let mut primary = false;
    let mut cuts = Vec::new();
    for ch in targets.chars() {
        match ch {
            'c' => system = true,
            'p' | 's' => primary = true,
            '0'..='7' => {
                let index = ch as usize - '0' as usize;
                if !cuts.contains(&index) {
                    cuts.push(index);
                }
            }
            _ => {}
        }
    }
    (system, primary, cuts)
}

/// Pick the first requested target for an OSC 52 read.
fn clipboard_read_source(targets: &str) -> ClipboardReadSource {
    let targets = if targets.is_empty() { "c" } else { targets };
    for ch in targets.chars() {
        match ch {
            'c' => return ClipboardReadSource::System,
            'p' | 's' => return ClipboardReadSource::Primary,
            '0'..='7' => return ClipboardReadSource::Cut(ch as usize - '0' as usize),
            _ => {}
        }
    }
    ClipboardReadSource::System
}

fn encode_osc52_reply(targets: &str, text: &str) -> Vec<u8> {
    use base64::Engine as _;
    let encoded = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
    format!("\x1b]52;{targets};{encoded}\x1b\\").into_bytes()
}

fn encode_mime_rdata_reply(mime: &str, id: Option<&str>, data: &[u8]) -> Vec<u8> {
    use base64::Engine as _;
    let encoded = base64::engine::general_purpose::STANDARD.encode(data);
    match id {
        Some(id) => format!("\x1b]5522;type=rdata;mime={mime};id={id};{encoded}\x1b\\").into_bytes(),
        None => format!("\x1b]5522;type=rdata;mime={mime};{encoded}\x1b\\").into_bytes(),
    }
}

fn is_word_char_in(c: char, word_chars: &str) -> bool {
    c.is_alphanumeric() || word_chars.contains(c)
}

fn word_selection_in_line(line: &Line, abs: usize, col: usize, word_chars: &str) -> Selection {
    let mut col = col.min(line.cells.len().saturating_sub(1));
    if col > 0 && line.cells.get(col).is_some_and(|c| c.is_spacer()) {
        col -= 1;
    }
    let clicked = line.cells.get(col).map(|c| c.ch).unwrap_or(' ');
    if !is_word_char_in(clicked, word_chars) {
        return Selection {
            anchor: (abs, col),
            head: (abs, col),
            mode: SelectionMode::Linear,
        };
    }
    let mut start = col;
    while start > 0
        && line
            .cells
            .get(start - 1)
            .is_some_and(|c| !c.is_spacer() && is_word_char_in(c.ch, word_chars))
    {
        start -= 1;
    }
    let mut end = col;
    while line
        .cells
        .get(end + 1)
        .is_some_and(|c| !c.is_spacer() && is_word_char_in(c.ch, word_chars))
    {
        end += 1;
    }
    Selection {
        anchor: (abs, start),
        head: (abs, end),
        mode: SelectionMode::Linear,
    }
}

fn word_selection_at_with(
    term: &Terminal,
    row: usize,
    col: usize,
    word_chars: &str,
) -> Option<Selection> {
    let line = term.view_line(row, term.scroll_offset)?;
    Some(word_selection_in_line(
        line,
        term.absolute_row(row),
        col,
        word_chars,
    ))
}

fn line_selection_at(term: &Terminal, row: usize) -> Option<Selection> {
    let line = term.view_line(row, term.scroll_offset)?;
    let abs = term.absolute_row(row);
    Some(Selection {
        anchor: (abs, 0),
        head: (abs, line.cells.len().saturating_sub(1)),
                mode: SelectionMode::Linear,
            })
}

fn line_has_text(line: &Line) -> bool {
    line.cells
        .iter()
        .any(|c| !c.is_spacer() && !c.ch.is_whitespace())
}

fn select_all_range(term: &Terminal) -> Option<Selection> {
    let lines = term.searchable_lines();
    let first = lines.iter().position(|(_, line)| line_has_text(line))?;
    let last = lines.iter().rposition(|(_, line)| line_has_text(line))?;
    let (first_row, _) = lines[first];
    let (last_row, last_line) = lines[last];
    let end_col = last_line.cells.len().saturating_sub(1);
    Some(Selection {
        anchor: (first_row as usize, 0),
        head: (last_row as usize, end_col),
                mode: SelectionMode::Linear,
            })
}

fn touch_selection_update(
    initial: Option<Selection>,
    anchor: Option<(usize, usize)>,
    head: (usize, usize),
) -> Option<Selection> {
    if let Some(initial) = initial {
        let (start, end) = initial.normalized();
        if head >= start && head <= end {
            Some(Selection {
                anchor: start,
                head: end,
                mode: SelectionMode::Linear,
            })
        } else if head < start {
            Some(Selection { anchor: end, head,
                mode: SelectionMode::Linear,
            })
        } else {
            Some(Selection {
                anchor: start,
                head,
                mode: SelectionMode::Linear,
            })
        }
    } else {
        anchor.map(|anchor| Selection { anchor, head,
                mode: SelectionMode::Linear,
            })
    }
}

fn line_plain_text(line: &Line) -> String {
    let mut out = String::new();
    for cell in &line.cells {
        if cell.is_spacer() {
            continue;
        }
        out.push_str(&cell.text());
    }
    out.trim_end_matches(' ').to_string()
}

fn lines_plain_text<'a>(lines: impl IntoIterator<Item = &'a Line>) -> String {
    let mut out = String::new();
    for (index, line) in lines.into_iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&line_plain_text(line));
    }
    out
}

fn selection_text_for(term: &Terminal, selection: Option<Selection>) -> Option<String> {
    let selection = selection?;
    let mode = selection.mode;
    let ((r0, c0), (r1, c1)) = selection.normalized();
    let mut out = String::new();
    if mode == SelectionMode::Block {
        let c_min = c0.min(c1);
        let c_max = c0.max(c1);
        for abs_row in r0..=r1 {
            let Some(line) = term.absolute_line(abs_row) else {
                continue;
            };
            if abs_row > r0 {
                out.push('\n');
            }
            let end = c_max.min(line.cells.len().saturating_sub(1));
            let mut row_text = String::new();
            for col in c_min..=end {
                if let Some(cell) = line.cells.get(col) {
                    if cell.is_spacer() {
                        continue;
                    }
                    row_text.push_str(&cell.text());
                }
            }
            out.push_str(row_text.trim_end_matches(' '));
        }
        return if out.is_empty() { None } else { Some(out) };
    }
    for abs_row in r0..=r1 {
        let Some(line) = term.absolute_line(abs_row) else {
            continue;
        };
        let mut start_col = if abs_row == r0 { c0 } else { 0 };
        if start_col > 0
            && line
                .cells
                .get(start_col)
                .is_some_and(darky_term::Cell::is_spacer)
        {
            start_col -= 1;
        }
        if line.cells.is_empty() {
            if abs_row < r1 && !line.wrapped {
                out.push('\n');
            }
            continue;
        }
        let end = if abs_row == r1 {
            c1.min(line.cells.len().saturating_sub(1))
        } else {
            line.cells.len().saturating_sub(1)
        };
        let mut row_text = String::new();
        for col in start_col..=end {
            if let Some(cell) = line.cells.get(col) {
                if cell.is_spacer() {
                    continue;
                }
                row_text.push_str(&cell.text());
            }
        }
        let trimmed = row_text.trim_end_matches(' ');
        out.push_str(trimmed);
        if abs_row < r1 && !line.wrapped {
            out.push('\n');
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
struct ExportStyle {
    fg: Option<[u8; 3]>,
    bg: Option<[u8; 3]>,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    blink: bool,
    reverse: bool,
    hidden: bool,
    strike: bool,
    overline: bool,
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

    fn css(self) -> String {
        let mut css = String::new();
        if let Some([r, g, b]) = self.fg {
            css.push_str(&format!("color:#{r:02x}{g:02x}{b:02x};"));
        }
        if let Some([r, g, b]) = self.bg {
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
        if self.reverse {
            css.push_str("filter:invert(100%);");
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

fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// Export scrollback + screen as VT text with SGR attributes or as a
/// self-contained HTML document.
fn export_scrollback(term: &Terminal, format: ExportFormat) -> String {
    let lines = term.searchable_lines();
    let mut html = String::new();
    if format == ExportFormat::Html {
        let bg = term.theme_default_bg();
        let fg = term.theme_default_fg();
        html.push_str("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">\n<title>Darky export</title>\n<style>");
        html.push_str(&format!(
            "body{{background:#{:02x}{:02x}{:02x};color:#{:02x}{:02x}{:02x};margin:24px;}}pre{{font-family:ui-monospace,'JetBrains Mono',monospace;white-space:pre;line-height:1.35;}}",
            bg[0], bg[1], bg[2], fg[0], fg[1], fg[2]
        ));
        html.push_str("</style></head><body><pre>");
    }
    let mut out = String::new();
    let mut any = false;
    let mut pending_newline = false;
    for (_, line) in &lines {
        let mut rendered = String::new();
        let mut has_text = false;
        // Trim trailing blank cells that carry no attributes.
        let last = line
            .cells
            .iter()
            .rposition(|cell| {
                !cell.is_spacer()
                    && (!cell.text().trim().is_empty() || !ExportStyle::for_cell(term, cell).is_default())
            })
            .map(|index| index + 1)
            .unwrap_or(0);
        let mut current = ExportStyle::default();
        let mut html_row = String::new();
        for cell in line.cells.iter().take(last) {
            if cell.is_spacer() {
                continue;
            }
            let text = cell.text();
            if !text.trim().is_empty() {
                has_text = true;
            }
            let style = ExportStyle::for_cell(term, cell);
            match format {
                ExportFormat::Txt => {
                    if style != current {
                        rendered.push_str(&style.sgr());
                        current = style;
                    }
                    rendered.push_str(&text);
                }
                ExportFormat::Html => {
                    if !style.is_default() {
                        html_row.push_str(&format!(
                            "<span style=\"{}\">{}</span>",
                            style.css(),
                            html_escape(&text)
                        ));
                    } else {
                        html_row.push_str(&html_escape(&text));
                    }
                }
            }
        }
        if !any && !has_text && rendered.is_empty() && html_row.is_empty() {
            continue;
        }
        any = true;
        if pending_newline {
            if format == ExportFormat::Html {
                html.push('\n');
            } else {
                out.push('\n');
            }
        }
        match format {
            ExportFormat::Txt => {
                if current != ExportStyle::default() {
                    rendered.push_str("\x1b[0m");
                }
                out.push_str(&rendered);
            }
            ExportFormat::Html => html.push_str(&html_row),
        }
        pending_newline = !line.wrapped;
    }
    // Drop trailing empty lines.
    match format {
        ExportFormat::Txt => {
            while out.ends_with('\n') || out.ends_with(' ') {
                if out.ends_with('\n') {
                    out.pop();
                } else {
                    break;
                }
            }
            out.push('\n');
        }
        ExportFormat::Html => {
            let mut body = html.strip_suffix('\n').unwrap_or(&html).to_string();
            body.push_str("</pre></body></html>\n");
            return body;
        }
    }
    out
}

fn restore_scroll_after_feed(term: &mut Terminal, offset_before: usize, pushed_before: u64) {
    if offset_before == 0 {
        return;
    }
    if term.scrolled_lines < pushed_before || term.scroll_offset == 0 {
        term.scroll_offset = 0;
    } else {
        let pushed = (term.scrolled_lines - pushed_before) as usize;
        term.scroll_offset = (offset_before + pushed).min(term.max_scroll_offset());
    }
}

fn view_selection(term: &Terminal, selection: Option<Selection>) -> Option<Selection> {
    let selection = selection?;
    let mode = selection.mode;
    let sel = selection.normalized();
    let rows = term.rows;
    let top = term
        .scrolled_lines
        .saturating_sub(term.scroll_offset as u64);
    let bottom = top.saturating_add(rows.saturating_sub(1) as u64);
    let start = sel.0 .0 as u64;
    let end = sel.1 .0 as u64;
    if end < top || start > bottom {
        return None;
    }
    let (anchor_row, anchor_col) = if start < top {
        (0, if mode == SelectionMode::Block { sel.0 .1 } else { 0 })
    } else {
        (term.viewport_row(sel.0 .0)?, sel.0 .1)
    };
    let (head_row, head_col) = if end > bottom {
        (
            rows.saturating_sub(1),
            if mode == SelectionMode::Block {
                sel.1 .1
            } else {
                term.cols.saturating_sub(1)
            },
        )
    } else {
        (term.viewport_row(sel.1 .0)?, sel.1 .1)
    };
    Some(Selection {
        anchor: (anchor_row, anchor_col),
        head: (head_row, head_col),
        mode,
    })
}

fn canonical_plus(binding: &str) -> String {
    if binding.ends_with("+=") && binding.contains("shift+") {
        binding.replace("shift+", "")
    } else {
        binding.to_string()
    }
}

/// Given OSC 133 marks and a clicked absolute line, return the half-open
/// line range of the output belonging to the command under the cursor.
fn command_output_range(marks: &[ShellMark], clicked: i64) -> Option<(u64, u64)> {
    let mut blocks: Vec<(u64, u64)> = Vec::new();
    let mut open: Option<u64> = None;
    for mark in marks {
        if mark.kind == 'C' {
            open = Some(mark.abs_row);
        } else if mark.kind == 'D' {
            if let Some(start) = open.take() {
                if mark.abs_row > start {
                    blocks.push((start, mark.abs_row));
                }
            }
        }
    }
    // Clicking inside a command's output selects exactly that block.
    if let Some(&(start, end)) = blocks
        .iter()
        .find(|(start, end)| clicked >= *start as i64 && clicked < *end as i64)
    {
        return Some((start, end));
    }
    // Clicking on a prompt line selects the output of the command that follows
    // that prompt, never the previous command's output as well.
    let on_prompt = marks
        .iter()
        .any(|mark| matches!(mark.kind, 'A' | 'B') && mark.abs_row as i64 == clicked);
    if on_prompt {
        return blocks
            .into_iter()
            .find(|(start, _)| *start as i64 >= clicked);
    }
    None
}

/// Line range (half-open) of the most recently finished command output.
fn last_command_output_range(marks: &[ShellMark]) -> Option<(u64, u64)> {
    let mut open: Option<u64> = None;
    let mut last = None;
    for mark in marks {
        if mark.kind == 'C' {
            open = Some(mark.abs_row);
        } else if mark.kind == 'D' {
            if let Some(start) = open.take() {
                if mark.abs_row > start {
                    last = Some((start, mark.abs_row));
                }
            }
        }
    }
    last
}

/// Next non-zero exit code mark in `dir` relative to the viewport top.
fn error_jump_target(marks: &[ShellMark], top_abs: u64, dir: i32) -> Option<u64> {
    let mut errors = marks.iter().filter_map(|mark| {
        (mark.kind == 'D' && matches!(mark.exit_code, Some(code) if code != 0))
            .then_some(mark.abs_row)
    });
    if dir < 0 {
        errors.filter(|&line| line < top_abs).max()
    } else {
        errors.find(|&line| line > top_abs)
    }
}

/// Extract the text of the most recently finished command output.
fn last_output_text(term: &Terminal) -> Option<String> {
    let (start, end) = last_command_output_range(term.shell_marks())?;
    let max_col = term.cols.saturating_sub(1);
    selection_text_for(
        term,
        Some(Selection {
            anchor: (start as usize, 0),
            head: (end.saturating_sub(1) as usize, max_col),
                mode: SelectionMode::Linear,
            }),
    )
}

const SEARCH_MATCH_CAP: usize = 20_000;

#[cfg_attr(not(test), allow(dead_code))]
fn search_terminal(
    term: &Terminal,
    query: &str,
    case_sensitive: bool,
    use_regex: bool,
) -> Vec<SearchMatch> {
    search_terminal_with(term, query, case_sensitive, use_regex, false)
}

fn search_terminal_with(
    term: &Terminal,
    query: &str,
    case_sensitive: bool,
    use_regex: bool,
    whole_word: bool,
) -> Vec<SearchMatch> {
    let mut matches = Vec::new();
    if query.is_empty() {
        return matches;
    }
    let mut pattern = if use_regex {
        query.to_string()
    } else {
        regex::escape(query)
    };
    if whole_word {
        pattern = format!(r"\b(?:{pattern})\b");
    }
    let Ok(re) = regex::RegexBuilder::new(&pattern)
        .case_insensitive(!case_sensitive)
        .size_limit(256 * 1024)
        .build()
    else {
        return matches;
    };
    // Soft-wrapped rows form one logical line so matches can span wraps.
    let lines = term.searchable_lines();
    let mut groups: Vec<Vec<(u64, &Line)>> = Vec::new();
    let mut current: Vec<(u64, &Line)> = Vec::new();
    for (row, line) in lines {
        let continues = current.last().is_some_and(|(_, prev)| prev.wrapped);
        if !continues && !current.is_empty() {
            groups.push(std::mem::take(&mut current));
        }
        current.push((row, line));
    }
    if !current.is_empty() {
        groups.push(current);
    }

    for group in groups.into_iter().rev() {
        let mut text = String::new();
        let mut owners: Vec<(u64, usize)> = Vec::new();
        for &(row, line) in &group {
            for (col, cell) in line.cells.iter().enumerate() {
                if cell.is_spacer() {
                    continue;
                }
                let before = text.len();
                text.push(cell.ch);
                if let Some(extra) = &cell.extra {
                    text.push_str(extra);
                }
                let added = text[before..].chars().count();
                for _ in 0..added {
                    owners.push((row, col));
                }
            }
        }
        let group_matches: Vec<_> = re.find_iter(&text).collect();
        for m in group_matches.into_iter().rev() {
            if m.end() <= m.start() || m.start() >= text.len() {
                continue;
            }
            let start_char = text[..m.start()].chars().count();
            let end_char = text[..m.end()].chars().count();
            let Some(&(start_row, start_col)) = owners.get(start_char) else {
                continue;
            };
            let (end_row, end_col) = owners
                .get(end_char.saturating_sub(1))
                .copied()
                .unwrap_or((start_row, start_col));
            let end = if end_row == start_row {
                end_col + 1
            } else {
                // Cross-wrap matches highlight from their start column to
                // the end of their first physical row.
                group
                    .iter()
                    .find(|(row, _)| *row == start_row)
                    .map(|(_, line)| line.cells.len())
                    .unwrap_or(start_col + 1)
            };
            matches.push(SearchMatch {
                abs_row: start_row,
                start: start_col,
                end: end.max(start_col + 1),
            });
            if matches.len() >= SEARCH_MATCH_CAP {
                matches.reverse();
                return matches;
            }
        }
    }
    matches.reverse();
    matches
}

/// Find a plain URL touching the given viewport cell, including URLs that
/// were soft-wrapped over several rows.
fn url_at_view_cell(term: &Terminal, view_row: usize, view_col: usize) -> Option<String> {
    if view_row >= term.rows || view_col >= term.cols {
        return None;
    }
    let scroll = term.scroll_offset;
    let mut first = view_row;
    while first > 0 {
        let prev = term.view_line(first - 1, scroll)?;
        if !prev.wrapped {
            break;
        }
        first -= 1;
    }
    let mut text = String::new();
    let mut cells: Vec<(usize, usize)> = Vec::new();
    let mut row = first;
    loop {
        let line = term.view_line(row, scroll)?;
        for (col, cell) in line.cells.iter().enumerate() {
            if cell.is_spacer() {
                continue;
            }
            let before = text.len();
            text.push(cell.ch);
            if let Some(extra) = &cell.extra {
                text.push_str(extra);
            }
            let added = text[before..].chars().count();
            for _ in 0..added {
                cells.push((row, col));
            }
        }
        if !line.wrapped || row + 1 >= term.rows {
            break;
        }
        row += 1;
    }
    for (start, end, url) in find_urls(&text) {
        let start_char = text[..start].chars().count();
        let end_char = text[..end].chars().count();
        let hit = cells
            .get(start_char..end_char)
            .is_some_and(|slice| slice.contains(&(view_row, view_col)));
        if hit {
            return Some(url);
        }
    }
    None
}

fn normalize_shortcut(raw: &str) -> String {
    let replaced = raw.trim().replace("++", "+plus");
    let mut modifiers: Vec<&str> = Vec::new();
    let mut key = String::new();
    for part in replaced.split('+') {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers.push("ctrl"),
            "alt" | "option" => modifiers.push("alt"),
            "shift" => modifiers.push("shift"),
            "super" | "meta" | "win" | "cmd" => modifiers.push("super"),
            _ => {
                key = match token.to_ascii_lowercase().as_str() {
                    "plus" => "=".to_string(),
                    "minus" => "-".to_string(),
                    "esc" => "escape".to_string(),
                    "return" => "enter".to_string(),
                    "del" => "delete".to_string(),
                    "spacebar" => "space".to_string(),
                    other => other.to_string(),
                };
            }
        }
    }
    modifiers.sort_by_key(|m| match *m {
        "ctrl" => 0,
        "alt" => 1,
        "shift" => 2,
        _ => 3,
    });
    modifiers.dedup();
    if key.is_empty() {
        return String::new();
    }
    if modifiers.is_empty() {
        key
    } else {
        format!("{}+{}", modifiers.join("+"), key)
    }
}

fn event_key_label(event: &KeyEvent) -> String {
    match event.physical_key {
        PhysicalKey::Code(code) => {
            let label = match code {
                KeyCode::KeyA => "a",
                KeyCode::KeyB => "b",
                KeyCode::KeyC => "c",
                KeyCode::KeyD => "d",
                KeyCode::KeyE => "e",
                KeyCode::KeyF => "f",
                KeyCode::KeyG => "g",
                KeyCode::KeyH => "h",
                KeyCode::KeyI => "i",
                KeyCode::KeyJ => "j",
                KeyCode::KeyK => "k",
                KeyCode::KeyL => "l",
                KeyCode::KeyM => "m",
                KeyCode::KeyN => "n",
                KeyCode::KeyO => "o",
                KeyCode::KeyP => "p",
                KeyCode::KeyQ => "q",
                KeyCode::KeyR => "r",
                KeyCode::KeyS => "s",
                KeyCode::KeyT => "t",
                KeyCode::KeyU => "u",
                KeyCode::KeyV => "v",
                KeyCode::KeyW => "w",
                KeyCode::KeyX => "x",
                KeyCode::KeyY => "y",
                KeyCode::KeyZ => "z",
                KeyCode::Digit0 => "0",
                KeyCode::Digit1 => "1",
                KeyCode::Digit2 => "2",
                KeyCode::Digit3 => "3",
                KeyCode::Digit4 => "4",
                KeyCode::Digit5 => "5",
                KeyCode::Digit6 => "6",
                KeyCode::Digit7 => "7",
                KeyCode::Digit8 => "8",
                KeyCode::Digit9 => "9",
                KeyCode::Comma => ",",
                KeyCode::Period => ".",
                KeyCode::Minus => "-",
                KeyCode::Equal => "=",
                KeyCode::Slash => "/",
                KeyCode::Backslash => "\\",
                KeyCode::Space => "space",
                KeyCode::Tab => "tab",
                KeyCode::Enter => "enter",
                KeyCode::Escape => "escape",
                KeyCode::ArrowLeft => "left",
                KeyCode::ArrowRight => "right",
                KeyCode::ArrowUp => "up",
                KeyCode::ArrowDown => "down",
                KeyCode::PageUp => "pageup",
                KeyCode::PageDown => "pagedown",
                KeyCode::Home => "home",
                KeyCode::End => "end",
                KeyCode::Delete => "delete",
                KeyCode::Backspace => "backspace",
                KeyCode::NumpadAdd => "=",
                KeyCode::NumpadSubtract => "-",
                KeyCode::Numpad0 => "0",
                other => return format!("{other:?}").to_ascii_lowercase(),
            };
            label.to_string()
        }
        PhysicalKey::Unidentified(_) => String::new(),
    }
}

fn is_modifier_key(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            NamedKey::Alt
                | NamedKey::AltGraph
                | NamedKey::Control
                | NamedKey::Meta
                | NamedKey::Shift
        )
    )
}

fn shortcut_name(event: &KeyEvent, mods: ModifiersState) -> String {
    let key = event_key_label(event);
    if key.is_empty() {
        return String::new();
    }
    let mut parts: Vec<&str> = Vec::new();
    if mods.control_key() {
        parts.push("ctrl");
    }
    if mods.alt_key() {
        parts.push("alt");
    }
    if mods.shift_key() {
        parts.push("shift");
    }
    if mods.meta_key() {
        parts.push("super");
    }
    if parts.is_empty() {
        key
    } else {
        format!("{}+{}", parts.join("+"), key)
    }
}

/// Quote a dropped path for the shell, using ANSI-C `$'...'` quoting when
/// control characters are present so raw Ctrl/ESC/CR bytes can never reach
/// the PTY.
fn shell_quote_path(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    if text.chars().any(|c| c.is_control()) {
        let mut out = String::from("$'");
        for ch in text.chars() {
            match ch {
                '\'' => out.push_str("\\'"),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c.is_control() => {
                    let mut buf = [0u8; 4];
                    for b in c.encode_utf8(&mut buf).as_bytes() {
                        out.push_str(&format!("\\x{b:02x}"));
                    }
                }
                c => out.push(c),
            }
        }
        out.push('\'');
        return out;
    }
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Decode a `file://` URI (or a plain filesystem path) into a local path.
fn file_uri_to_path(uri: &str) -> Option<String> {
    let uri = uri.trim();
    if uri.is_empty() {
        return None;
    }
    let raw = if let Some(rest) = uri.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        if !rest.starts_with('/') {
            return None;
        }
        rest
    } else if uri.starts_with('/') || uri.starts_with("./") || uri.starts_with("../") {
        uri
    } else {
        return None;
    };
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(value) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    let path = String::from_utf8(out).ok()?;
    (!path.is_empty()).then_some(path)
}

fn looks_like_drop_path(line: &str) -> bool {
    let line = line.trim();
    if line.is_empty() || line.contains('\0') {
        return false;
    }
    (line.starts_with('/') || line.starts_with("./") || line.starts_with("../"))
        && std::path::Path::new(line).exists()
}

/// Multi-line or destructive text pasted while bracketed paste is off needs
/// explicit confirmation before it is sent to the shell.
fn is_unsafe_paste(text: &str, bracketed: bool) -> bool {
    if bracketed {
        return false;
    }
    if text.contains('\n') || text.contains('\r') {
        return true;
    }
    let lower = text.to_ascii_lowercase();
    // Split shell separators into their own tokens so `;sudo` and `x|sh`
    // cannot hide dangerous commands from the token checks below.
    let mut tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in lower.chars() {
        if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else if matches!(ch, ';' | '|' | '&' | '(' | ')' | '`' | '<' | '>') {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            tokens.push(ch.to_string());
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    let normalized: Vec<&str> = tokens
        .iter()
        .map(|token| token.rsplit('/').next().unwrap_or(token))
        .collect();
    let padded = format!(" {} ", normalized.join(" "));
    const DANGEROUS: &[&str] = &[
        " sudo ",
        " doas ",
        " pkexec ",
        " rm -rf ",
        " rm -fr ",
        " rm -r -f ",
        " shutdown ",
        " reboot ",
        " mkfs",
        " dd if=",
        " chmod -r 777 ",
        ":(){",
    ];
    let compact = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    if DANGEROUS
        .iter()
        .any(|pattern| padded.contains(pattern) || compact.contains(pattern))
    {
        return true;
    }
    // Piping downloaded or generated content straight into a shell.
    tokens.windows(2).any(|pair| {
        pair[0] == "|"
            && matches!(
                pair[1].rsplit('/').next().unwrap_or(""),
                "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish"
            )
    })
}

/// Find plain URLs in a logical line and return byte ranges.
fn find_urls(text: &str) -> Vec<(usize, usize, String)> {
    const PREFIXES: [&str; 5] = ["https://", "http://", "file://", "mailto:", "www."];
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < text.len() {
        let Some((start, prefix)) = PREFIXES
            .iter()
            .filter_map(|prefix| text[index..].find(prefix).map(|rel| (index + rel, *prefix)))
            .min_by_key(|(start, _)| *start)
        else {
            break;
        };
        let mut end = text.len();
        for (offset, ch) in text[start..].char_indices() {
            if offset == 0 {
                continue;
            }
            if ch.is_whitespace() || ch.is_control() || matches!(ch, '<' | '>' | '"' | '\'' | '`') {
                end = start + offset;
                break;
            }
        }
        loop {
            let candidate = &text[start..end];
            let last = candidate.chars().next_back().unwrap_or(' ');
            let unbalanced = match last {
                ')' => candidate.matches(')').count() > candidate.matches('(').count(),
                ']' => candidate.matches(']').count() > candidate.matches('[').count(),
                '}' => candidate.matches('}').count() > candidate.matches('{').count(),
                _ => false,
            };
            if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') || unbalanced {
                end -= last.len_utf8();
            } else {
                break;
            }
        }
        let candidate = &text[start..end];
        let valid = match prefix {
            "www." => candidate.len() > 4,
            "mailto:" => candidate.len() > 7,
            _ => candidate.len() > prefix.len() + 1,
        };
        if valid {
            let url = if prefix == "www." {
                format!("https://{candidate}")
            } else {
                candidate.to_string()
            };
            out.push((start, end, url));
        }
        index = end.max(start + 1);
    }
    out
}

/// True when the trimmed text is exactly one plain URL recognised by the
/// link detector (used for the selection "Open URL" action).
fn looks_like_url(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    find_urls(trimmed)
        .iter()
        .any(|(start, end, _)| *start == 0 && *end == trimmed.len())
}

/// Normalize clipboard text before sending it to the shell. Control characters
/// other than CR/TAB are dropped so an embedded `ESC[201~` cannot terminate
/// bracketed paste and turn the remainder into typed input.
fn normalize_paste(text: &str) -> String {
    text.replace("\r\n", "\r")
        .replace('\n', "\r")
        .chars()
        .filter(|&c| c == '\r' || c == '\t' || !c.is_control())
        .collect()
}

#[cfg(not(target_os = "android"))]
pub(crate) fn wake_event_loop() {}

#[cfg(target_os = "android")]
pub(crate) fn wake_event_loop() {
    crate::android::wake_event_loop();
}

#[cfg_attr(target_os = "android", allow(dead_code))]
fn pointer_hidden(
    pointer_shape: PointerShape,
    over_link: bool,
    over_handle: Option<bool>,
    resizing: bool,
) -> bool {
    !over_link
        && over_handle.is_none()
        && !resizing
        && pointer_shape == PointerShape::Hidden
}

#[cfg_attr(target_os = "android", allow(dead_code))]
fn cursor_icon_for_pointer_shape(shape: PointerShape) -> CursorIcon {
    match shape {
        PointerShape::Default | PointerShape::Hidden => CursorIcon::Default,
        PointerShape::Pointer => CursorIcon::Pointer,
        PointerShape::Text => CursorIcon::Text,
        PointerShape::Crosshair => CursorIcon::Crosshair,
        PointerShape::Wait => CursorIcon::Wait,
        PointerShape::NotAllowed => CursorIcon::NotAllowed,
        PointerShape::Grab => CursorIcon::Grab,
        PointerShape::ResizeHorizontal => CursorIcon::EwResize,
        PointerShape::ResizeVertical => CursorIcon::NsResize,
    }
}

fn open_url(url: &str) {
    let allowed = ["http://", "https://", "mailto:", "file://"];
    if !allowed.iter().any(|scheme| url.starts_with(scheme)) {
        return;
    }
    #[cfg(target_os = "android")]
    {
        crate::android::open_url(url);
    }
    #[cfg(not(target_os = "android"))]
    {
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

pub fn run_desktop() {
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
        assert_eq!(
            clipboard_write_destinations(""),
            (true, false, Vec::new())
        );
        assert_eq!(
            clipboard_write_destinations("s7"),
            (false, true, vec![7])
        );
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
        assert_eq!(error_jump_target(&marks, 12, -1), Some(9));
        assert_eq!(error_jump_target(&marks, 12, 1), None);
        assert_eq!(error_jump_target(&marks, 8, -1), None);
        assert_eq!(error_jump_target(&marks, 8, 1), Some(9));
        assert_eq!(error_jump_target(&marks, 9, -1), None);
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
        assert!(!silence_due(
            now - Duration::from_secs(10),
            30,
            false,
            now
        ));
        let last = now - Duration::from_secs(30);
        assert!(silence_due(last, 30, false, now));
        // Once notified it never fires again until output resets the flag.
        assert!(!silence_due(last, 30, true, now));
        assert_eq!(next_silence_monitor(None), Some(10));
        assert_eq!(next_silence_monitor(Some(10)), Some(30));
        assert_eq!(next_silence_monitor(Some(30)), Some(60));
        assert_eq!(next_silence_monitor(Some(60)), None);
        let (title, body) = silence_notification_messages("Build", 30);
        assert!(title.contains("Build") && title.contains("30"));
        assert!(!body.is_empty());
        let (title, body) = finish_notice_messages("Build", Some(127));
        assert!(title.contains("Build"));
        assert_eq!(body, "Exit code 127");
        let (_, body) = finish_notice_messages("Build", None);
        assert_eq!(body, "Command finished");
    }

    #[test]
    fn monitor_activity_finish_and_bell_helpers_cover_triggers() {
        assert!(activity_alert_due(1, 0, true, false));
        assert!(!activity_alert_due(0, 0, true, false));
        assert!(!activity_alert_due(1, 0, false, false));
        assert!(!activity_alert_due(1, 0, true, true));

        let marks = vec![
            test_mark('D', 3, Some(1)),
            test_mark('D', 7, Some(127)),
        ];
        assert_eq!(new_finish_mark(&marks, 0), Some(Some(127)));
        assert_eq!(new_finish_mark(&marks, 1), Some(Some(127)));
        assert_eq!(new_finish_mark(&marks, 2), None);
        // A cleared/trimmed history restarts from the first remaining mark.
        assert_eq!(new_finish_mark(&marks[1..], 5), Some(Some(127)));

        assert_eq!(bell_visual_state(false, BellMode::Visual), (true, false));
        assert_eq!(bell_visual_state(true, BellMode::Visual), (false, true));
        assert_eq!(bell_visual_state(true, BellMode::Audible), (false, false));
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
            assert!(ids.contains(&expected), "missing palette command {expected}");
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
                ratio, second, axis, ..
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
            }],
        };
        let ssh_config = vec![snippets::SshHost {
            name: "staging".into(),
            hostname: Some("stage.example.com".into()),
            user: None,
            port: None,
            identity_file: None,
            bookmark: false,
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
        assert_eq!(unicode_picker::glyph_bytes(&check.value), vec![0xe2, 0x9c, 0x93]);

        assert_eq!(list_selection_step(0, 3, -1), 2);
        assert_eq!(list_selection_step(2, 3, 1), 0);
        assert_eq!(list_selection_step(5, 0, 1), 0);
    }

    #[test]
    fn pointer_shapes_drive_cursor_visibility_and_android_icons() {
        assert_eq!(PointerShape::Default.android_icon(), 0);
        assert_eq!(PointerShape::Pointer.android_icon(), 1);
        assert_eq!(PointerShape::ResizeHorizontal.android_icon(), 7);
        assert_eq!(PointerShape::Hidden.android_icon(), 9);
        assert!(pointer_hidden(PointerShape::Hidden, false, None, false));
        assert!(!pointer_hidden(PointerShape::Hidden, true, None, false));
        assert!(!pointer_hidden(PointerShape::Hidden, false, Some(true), false));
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
        assert_eq!(keybar_swipe_page(0, 1), 1);
        assert_eq!(keybar_swipe_page(2, 1), 0);
        assert_eq!(keybar_swipe_page(0, -1), 2);
        assert_eq!(keybar_swipe_page(1, -1), 0);

        let mut plain = Terminal::new(20, 2, 10);
        let press = encode_mobile_key_bytes(&plain, KITTY_KEY_ESCAPE, Some("\x1b".into()), 0);
        assert_eq!(press, b"\x1b");

        let mut events = Terminal::new(20, 2, 10);
        events.feed(b"\x1b[>3u");
        assert_ne!(events.kitty_keyboard_flags() & KITTY_KB_REPORT_EVENTS, 0);
        let bytes = encode_mobile_key_bytes(&events, KITTY_KEY_ESCAPE, Some("\x1b".into()), 0);
        let text = String::from_utf8_lossy(&bytes);
        assert_eq!(bytes.windows(2).filter(|w| *w == b"\x1b[").count(), 2, "{text:?}");
        assert!(text.contains("27;"), "{text:?}");
    }

}
