//! Darky — native GPU terminal app (winit + wgpu + darky-term).

// The desktop/host build has no unsafe blocks. Android-only JNI/libc glue is
// audited separately during security review.
#![cfg_attr(not(target_os = "android"), forbid(unsafe_code))]

#[cfg(target_os = "android")]
mod android;
#[cfg(any(test, target_os = "android"))]
mod audio_conf;
mod appearance;
mod cli;
mod display;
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
    mod display;
    mod drop;
    mod event_loop;
    pub(crate) mod export;
    pub(crate) mod helpers;
    pub(crate) mod hosts;
    mod input;
    pub(crate) mod input_mapping;
    pub(crate) mod keybar;
    pub(crate) mod layout;
    mod overlays;
    mod pty;
    mod rc;
    pub(crate) mod rdp;
    mod render;
    pub(crate) mod search;
    pub(crate) mod selection;
    mod session;
    mod settings;
    pub(crate) mod split;
    mod storage;
    mod tabs;
    pub(crate) mod text;
}

pub(crate) use app::export::*;
pub(crate) use app::helpers::*;
pub(crate) use app::hosts::*;
pub(crate) use app::input_mapping::*;
pub(crate) use app::keybar::*;
pub(crate) use app::layout::*;
pub(crate) use app::rdp::{
    rdp_mouse_button, rdp_pixel_coord, RdpCredentialPrompt, RdpTofuQueue, RdpTabState,
};
pub(crate) use app::search::*;
pub(crate) use app::selection::*;
pub(crate) use app::split::*;
pub(crate) use app::text::*;

mod state;
mod types;

pub use types::{cell_in_selection, BroadcastMode, Selection, SelectionMode, TabInfo, TabKind};
pub(crate) use state::*;
pub(crate) use types::{
    ClipboardReadKind, ClipboardReadSource, DisplayTabState, DisplayTrackpadTouch, DropState,
    PendingClipboardRead, PendingZmodem, PinchState, PtyQueue, PtyQueueRef, ShellInstallSlot,
    StarshipInstallSlot, Tab, TouchContact, TouchGesture, TouchMode, ZmodemPick,
    DISPLAY_RESIZE_DEBOUNCE, SYNC_OUTPUT_TIMEOUT, TOAST_DURATION, TOUCH_LONG_PRESS,
};
#[cfg(target_os = "android")]
pub(crate) use types::RESIZE_DEBOUNCE;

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
use darky_render::{
    configure_surface, display_geometry, hex_to_rgb, presets, Config, DisplayGeometry,
    DisplayViewport, PresetFile, Renderer, Scene, DISPLAY_IMAGE_ID,
};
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
    compute_layout, CredentialOverlay, DockDestination, FrameBuilder, FrameOverlays, GridGeom,
    HintBadge, HintsOverlay, HitAction, HitBox, HostEditorOverlay, HostFieldView,
    HostFormField, HostRowView, HostToggleView, HostsOverlay, HostsTab, Insets, Layout,
    ListOverlay, ListOverlayItem, MeasureCache, MobileKey, PaletteOverlay, PaletteOverlayItem,
    PaneView, RdpCredentialField, Rect, SearchMatch, SearchOverlay, SelectionHandle,
    SelectionOverlay, SettingsSection, SliderKind, SplitHandleUi, TofuConfirmOverlay, UiState,
    ZmodemConfirmOverlay,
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
        kind: TabKind::Terminal,
        terminal: Terminal::new(40, 10, 100),
        display: DisplayTabState::default(),
        rdp: RdpTabState::default(),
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
    let mut app = App::new(proxy);
    if let Some(host) = cli::take_pending_rdp_connect() {
        app.connect_rdp_bookmark(&host);
    }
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
mod lib_tests;
