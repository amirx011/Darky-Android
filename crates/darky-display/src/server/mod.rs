//! Pure-Rust Wayland server core for Darky's embedded compositor.
//!
//! A single dedicated `darky-wayland` thread owns all client sockets, the
//! compositor framebuffer and the protocol object graph. `darky-app` talks to
//! it through [`DisplayServerHandle`], which only queues control messages and
//! reads immutable [`DisplayFrame`] snapshots.

use crate::frame::{accumulate_damage, DamageRect, DisplayFrame, FrameStore};
use crate::keymap::keymap_bytes_with_nul;
use crate::shm::{self, BufferGeometry, ShmPool};
use crate::wire::{self, ArgReader, ArgWriter, RawMessage};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

// ── Global names and protocol versions ──────────────────────────────────────
const GLOBAL_COMPOSITOR: u32 = 1;
const GLOBAL_SUBCOMPOSITOR: u32 = 2;
const GLOBAL_SHM: u32 = 3;
const GLOBAL_OUTPUT: u32 = 4;
const GLOBAL_SEAT: u32 = 5;
const GLOBAL_XDG_WM_BASE: u32 = 6;
const GLOBAL_TEXT_INPUT: u32 = 7;
const GLOBAL_DATA_DEVICE_MANAGER: u32 = 8;
const GLOBAL_VIEWPORTER: u32 = 9;
const GLOBAL_SINGLE_PIXEL_BUFFER: u32 = 10;
const GLOBAL_XDG_DECORATION: u32 = 11;
const GLOBAL_PRESENTATION: u32 = 12;
const GLOBAL_XDG_ACTIVATION: u32 = 13;
const GLOBAL_FRACTIONAL_SCALE: u32 = 14;
const GLOBAL_CURSOR_SHAPE: u32 = 15;
const GLOBAL_IDLE_INHIBIT: u32 = 16;

pub(super) const GLOBALS: [(&str, u32, u32); 16] = [
    ("wl_compositor", GLOBAL_COMPOSITOR, 4),
    ("wl_subcompositor", GLOBAL_SUBCOMPOSITOR, 1),
    ("wl_shm", GLOBAL_SHM, 1),
    ("wl_output", GLOBAL_OUTPUT, 3),
    ("wl_seat", GLOBAL_SEAT, 5),
    ("xdg_wm_base", GLOBAL_XDG_WM_BASE, 1),
    ("zwp_text_input_manager_v3", GLOBAL_TEXT_INPUT, 1),
    ("wl_data_device_manager", GLOBAL_DATA_DEVICE_MANAGER, 3),
    ("wp_viewporter", GLOBAL_VIEWPORTER, 1),
    ("wp_single_pixel_buffer_manager_v1", GLOBAL_SINGLE_PIXEL_BUFFER, 1),
    ("zxdg_decoration_manager_v1", GLOBAL_XDG_DECORATION, 2),
    ("wp_presentation", GLOBAL_PRESENTATION, 1),
    ("xdg_activation_v1", GLOBAL_XDG_ACTIVATION, 1),
    ("wp_fractional_scale_manager_v1", GLOBAL_FRACTIONAL_SCALE, 1),
    ("wp_cursor_shape_manager_v1", GLOBAL_CURSOR_SHAPE, 1),
    ("zwp_idle_inhibit_manager_v1", GLOBAL_IDLE_INHIBIT, 1),
];

const SEAT_POINTER: u32 = 1;
const SEAT_KEYBOARD: u32 = 2;
const SEAT_TOUCH: u32 = 4;
const SEAT_CAPABILITIES: u32 = SEAT_POINTER | SEAT_KEYBOARD | SEAT_TOUCH;

const KEYBOARD_KEYMAP_FORMAT_XKB_V1: u32 = 1;
const KEY_STATE_RELEASED: u32 = 0;
const KEY_STATE_PRESSED: u32 = 1;
const BUTTON_STATE_RELEASED: u32 = 0;
const BUTTON_STATE_PRESSED: u32 = 1;

const XDG_TOPLEVEL_STATE_MAXIMIZED: u32 = 1;
const XDG_TOPLEVEL_STATE_FULLSCREEN: u32 = 2;
const XDG_TOPLEVEL_STATE_ACTIVATED: u32 = 4;

const TEXT_INPUT_MIME_TYPES: [&str; 4] = [
    "text/plain;charset=utf-8",
    "text/plain;charset=utf8",
    "text/plain",
    "UTF8_STRING",
];

const SERVER_ID_START: u32 = 0xff00_0000;

/// Configuration for the embedded Wayland display server.
pub struct DisplayConfig {
    pub socket_path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub scale: i32,
    pub physical_width_mm: i32,
    pub physical_height_mm: i32,
    /// Upper bound for `wl_shm` buffer dimensions (clamped to 8192 as well).
    pub max_texture_dimension: u32,
    /// Called after a surface commit publishes a new frame so the winit event
    /// loop can wake and render.
    pub wake: Option<Arc<dyn Fn() + Send + Sync>>,
    pub clipboard_policy: String,
    pub foreground: bool,
}

impl DisplayConfig {
    pub fn new(socket_path: impl Into<PathBuf>, width: u32, height: u32) -> Self {
        Self {
            socket_path: socket_path.into(),
            width: width.max(1),
            height: height.max(1),
            scale: 1,
            physical_width_mm: 0,
            physical_height_mm: 0,
            max_texture_dimension: 8192,
            wake: None,
            clipboard_policy: "off".to_string(),
            foreground: false,
        }
    }
}

/// Host -> compositor input or control event.
#[derive(Clone, Debug)]
pub enum DisplayInput {
    PointerMotion { x: f32, y: f32 },
    PointerButton { button: u32, pressed: bool },
    PointerAxis { axis: u32, value: f32 },
    Key { keycode: u32, pressed: bool },
    Modifiers { depressed: u32, latched: u32, locked: u32, group: u32 },
    TouchDown { id: i32, x: f32, y: f32 },
    TouchMotion { id: i32, x: f32, y: f32 },
    TouchUp { id: i32 },
    TouchCancel,
    TextCommit(String),
    TextPreedit { text: String, cursor_begin: i32, cursor_end: i32 },
    TextDeleteSurrounding { before: u32, after: u32 },
    SetHostClipboard(Option<String>),
    SetForeground(bool),
    SetClipboardPolicy(String),
    SetOutput { width: u32, height: u32, scale: i32 },
    CloseToplevel,
}

#[derive(Debug)]
enum Control {
    Input(DisplayInput),
    Presented,
    Stop,
}

struct Shared {
    frames: Arc<FrameStore>,
    control_tx: Sender<Control>,
    wake_write: OwnedFd,
    socket_path: PathBuf,
    clients: Arc<AtomicUsize>,
    stop: AtomicBool,
}

/// Handle used by `darky-app` to read frames and feed input into the
/// compositor thread.
pub struct DisplayServerHandle {
    shared: Arc<Shared>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl DisplayServerHandle {
    /// Immutable snapshot of the current composited frame.
    pub fn snapshot(&self) -> Arc<DisplayFrame> {
        self.shared.frames.snapshot()
    }

    pub fn generation(&self) -> u64 {
        self.shared.frames.generation()
    }

    pub fn socket_path(&self) -> &Path {
        &self.shared.socket_path
    }

    pub fn client_count(&self) -> usize {
        self.shared.clients.load(Ordering::Acquire)
    }

    pub fn send(&self, input: DisplayInput) {
        if self.shared.stop.load(Ordering::Acquire) {
            return;
        }
        if self.shared.control_tx.send(Control::Input(input)).is_ok() {
            write_wake(&self.shared.wake_write);
        }
    }

    pub fn pointer_motion(&self, x: f32, y: f32) {
        self.send(DisplayInput::PointerMotion { x, y });
    }

    pub fn pointer_button(&self, button: u32, pressed: bool) {
        self.send(DisplayInput::PointerButton { button, pressed });
    }

    pub fn pointer_axis(&self, vertical: bool, value: f32) {
        self.send(DisplayInput::PointerAxis {
            axis: if vertical { 0 } else { 1 },
            value,
        });
    }

    pub fn key(&self, keycode: u32, pressed: bool) {
        self.send(DisplayInput::Key { keycode, pressed });
    }

    pub fn modifiers(&self, depressed: u32, latched: u32, locked: u32, group: u32) {
        self.send(DisplayInput::Modifiers {
            depressed,
            latched,
            locked,
            group,
        });
    }

    pub fn touch_down(&self, id: i32, x: f32, y: f32) {
        self.send(DisplayInput::TouchDown { id, x, y });
    }

    pub fn touch_motion(&self, id: i32, x: f32, y: f32) {
        self.send(DisplayInput::TouchMotion { id, x, y });
    }

    pub fn touch_up(&self, id: i32) {
        self.send(DisplayInput::TouchUp { id });
    }

    pub fn touch_cancel(&self) {
        self.send(DisplayInput::TouchCancel);
    }

    pub fn text_commit(&self, text: impl Into<String>) {
        self.send(DisplayInput::TextCommit(text.into()));
    }

    pub fn text_preedit(&self, text: impl Into<String>, cursor_begin: i32, cursor_end: i32) {
        self.send(DisplayInput::TextPreedit {
            text: text.into(),
            cursor_begin,
            cursor_end,
        });
    }

    pub fn text_delete_surrounding(&self, before: u32, after: u32) {
        self.send(DisplayInput::TextDeleteSurrounding { before, after });
    }

    pub fn set_host_clipboard(&self, text: Option<String>) {
        self.send(DisplayInput::SetHostClipboard(text));
    }

    pub fn set_foreground(&self, foreground: bool) {
        self.send(DisplayInput::SetForeground(foreground));
    }

    pub fn set_clipboard_policy(&self, policy: impl Into<String>) {
        self.send(DisplayInput::SetClipboardPolicy(policy.into()));
    }

    pub fn set_output_size(&self, width: u32, height: u32, scale: i32) {
        self.send(DisplayInput::SetOutput {
            width: width.max(1),
            height: height.max(1),
            scale: scale.max(1),
        });
    }

    pub fn close_toplevel(&self) {
        self.send(DisplayInput::CloseToplevel);
    }

    /// Tell the compositor the latest frame reached the wgpu present cycle,
    /// flushing frame callbacks and clearing accumulated damage.
    pub fn mark_presented(&self) {
        if self.shared.stop.load(Ordering::Acquire) {
            return;
        }
        if self.shared.control_tx.send(Control::Presented).is_ok() {
            write_wake(&self.shared.wake_write);
        }
    }

    pub fn stop(&self) {
        if self.shared.stop.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = self.shared.control_tx.send(Control::Stop);
        write_wake(&self.shared.wake_write);
        if let Some(join) = self
            .join
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            let _ = join.join();
        }
        let _ = std::fs::remove_file(&self.shared.socket_path);
    }
}

impl Drop for DisplayServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Create the socket directory (0700), bind the Wayland socket (0600) and
/// start the dedicated `darky-wayland` thread.
pub fn start(config: DisplayConfig) -> Result<DisplayServerHandle, String> {
    let socket_path = config.socket_path.clone();
    if let Some(parent) = socket_path.parent() {
        if !parent.as_os_str().is_empty() {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true).mode(0o700);
            builder
                .create(parent)
                .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
            std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
                .map_err(|err| format!("could not chmod {}: {err}", parent.display()))?;
        }
    }
    if let Ok(meta) = std::fs::symlink_metadata(&socket_path) {
        if meta.file_type().is_socket() {
            let _ = std::fs::remove_file(&socket_path);
        } else {
            return Err(format!(
                "refusing to replace non-socket path {}",
                socket_path.display()
            ));
        }
    }
    let listener = UnixListener::bind(&socket_path)
        .map_err(|err| format!("could not bind {}: {err}", socket_path.display()))?;
    listener
        .set_nonblocking(true)
        .map_err(|err| format!("could not make listener non-blocking: {err}"))?;
    std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600))
        .map_err(|err| format!("could not chmod {}: {err}", socket_path.display()))?;
    let (wake_read, wake_write) =
        make_pipe().map_err(|err| format!("could not create wake pipe: {err}"))?;
    let (control_tx, control_rx) = mpsc::channel();
    let frames = Arc::new(FrameStore::new(config.width, config.height));
    let clients = Arc::new(AtomicUsize::new(0));
    let shared = Arc::new(Shared {
        frames: frames.clone(),
        control_tx,
        wake_write,
        socket_path: socket_path.clone(),
        clients: clients.clone(),
        stop: AtomicBool::new(false),
    });
    let thread_config = DisplayConfig {
        socket_path: socket_path.clone(),
        width: config.width,
        height: config.height,
        scale: config.scale.max(1),
        physical_width_mm: config.physical_width_mm,
        physical_height_mm: config.physical_height_mm,
        max_texture_dimension: config.max_texture_dimension,
        wake: config.wake,
        clipboard_policy: config.clipboard_policy,
        foreground: config.foreground,
    };
    let join = thread::Builder::new()
        .name("darky-wayland".to_string())
        .spawn(move || {
            let mut state = ServerState::new(
                listener,
                thread_config,
                frames,
                control_rx,
                wake_read,
                clients,
            );
            state.run();
        })
        .map_err(|err| format!("could not spawn darky-wayland thread: {err}"))?;
    Ok(DisplayServerHandle {
        shared,
        join: Mutex::new(Some(join)),
    })
}

// ── Protocol object model ───────────────────────────────────────────────────

struct ServerState {
    listener: UnixListener,
    frames: Arc<FrameStore>,
    config_wake: Option<Arc<dyn Fn() + Send + Sync>>,
    control_rx: Receiver<Control>,
    wake_read: OwnedFd,
    clients_shared: Arc<AtomicUsize>,
    clients: HashMap<u64, Client>,
    next_client_id: u64,
    next_surface_id: u32,
    surfaces: HashMap<u32, SurfaceState>,
    surface_stack: Vec<u32>,
    width: u32,
    height: u32,
    scale: i32,
    physical_width_mm: i32,
    physical_height_mm: i32,
    max_texture_dimension: u32,
    framebuffer: Vec<u8>,
    serial: u32,
    started: Instant,
    focused_surface: Option<u32>,
    pointer_focus_surface: Option<u32>,
    pointer_pos: (f32, f32),
    modifiers: (u32, u32, u32, u32),
    pending_present_callbacks: Vec<(u64, u32)>,
    pending_presentation_feedback: Vec<(u64, u32, u32)>,
    activation_counter: u32,
    clipboard: ClipboardState,
    /// Text already synthesized into the focused client as IME preedit when
    /// the client has no enabled zwp_text_input_v3 object (e.g. kitty/GLFW).
    fallback_preedit: String,
}

impl ServerState {
    pub(super) fn new(
        listener: UnixListener,
        config: DisplayConfig,
        frames: Arc<FrameStore>,
        control_rx: Receiver<Control>,
        wake_read: OwnedFd,
        clients_shared: Arc<AtomicUsize>,
    ) -> Self {
        let width = config.width.max(1);
        let height = config.height.max(1);
        let mut framebuffer = vec![0u8; width as usize * height as usize * 4];
        for pixel in framebuffer.chunks_mut(4) {
            pixel[3] = 255;
        }
        Self {
            listener,
            frames,
            config_wake: config.wake,
            control_rx,
            wake_read,
            clients_shared,
            clients: HashMap::new(),
            next_client_id: 1,
            next_surface_id: 1,
            surfaces: HashMap::new(),
            surface_stack: Vec::new(),
            width,
            height,
            scale: config.scale.max(1),
            physical_width_mm: config.physical_width_mm,
            physical_height_mm: config.physical_height_mm,
            max_texture_dimension: config.max_texture_dimension.max(1),
            framebuffer,
            serial: 0,
            started: Instant::now(),
            focused_surface: None,
            pointer_focus_surface: None,
            pointer_pos: (0.0, 0.0),
            modifiers: (0, 0, 0, 0),
            pending_present_callbacks: Vec::new(),
            pending_presentation_feedback: Vec::new(),
            activation_counter: 0,
            clipboard: ClipboardState {
                policy: config.clipboard_policy,
                foreground: config.foreground,
                host_text: None,
                guest_selection: None,
            },
            fallback_preedit: String::new(),
        }
    }

    pub(super) fn now_ms(&self) -> u32 {
        self.started.elapsed().as_millis().min(u32::MAX as u128) as u32
    }

    pub(super) fn next_serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        if self.serial == 0 {
            self.serial = 1;
        }
        self.serial
    }

    pub(super) fn logical_size(&self) -> (i32, i32) {
        let scale = self.scale.max(1);
        (
            (self.width as i32 + scale - 1) / scale,
            (self.height as i32 + scale - 1) / scale,
        )
    }

    pub(super) fn wake(&self) {
        if let Some(callback) = &self.config_wake {
            callback();
        }
    }
}

use client::Client;
use protocol::{ClipboardState, SurfaceState};
use wake::{make_pipe, write_wake};

const MAX_CLIPBOARD_WRITERS: usize = 8;
static ACTIVE_CLIPBOARD_WRITERS: AtomicUsize = AtomicUsize::new(0);

fn spawn_clipboard_write(fd: OwnedFd, text: String) {
    let mut active = ACTIVE_CLIPBOARD_WRITERS.load(Ordering::Acquire);
    let reserved = loop {
        if active >= MAX_CLIPBOARD_WRITERS {
            break false;
        }
        match ACTIVE_CLIPBOARD_WRITERS.compare_exchange_weak(
            active,
            active + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => break true,
            Err(current) => active = current,
        }
    };
    if !reserved {
        drop(fd);
        return;
    }
    if thread::Builder::new()
        .name("darky-wl-clip".to_string())
        .spawn(move || {
            let _ = shm::write_owned_fd_timeout(
                &fd,
                text.as_bytes(),
                std::time::Duration::from_secs(5),
            );
            drop(fd);
            ACTIVE_CLIPBOARD_WRITERS.fetch_sub(1, Ordering::AcqRel);
        })
        .is_err()
    {
        ACTIVE_CLIPBOARD_WRITERS.fetch_sub(1, Ordering::AcqRel);
    }
}

fn monotonic_time() -> (u32, u32, u32) {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid, writable `timespec` for the duration of the call.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    if rc != 0 {
        return (0, 0, 0);
    }
    let sec = ts.tv_sec.max(0) as u64;
    (
        (sec >> 32) as u32,
        sec as u32,
        ts.tv_nsec.max(0) as u32,
    )
}

fn log_error(message: &str) {
    #[cfg(target_os = "android")]
    log::warn!("darky-display: {message}");
    #[cfg(not(target_os = "android"))]
    eprintln!("darky-display: {message}");
}

mod client;
mod commit;
mod compositor;
mod extras;
mod protocol;
mod seat;
mod text_input;
mod subsurface;
mod viewporter;
mod wake;
mod xdg;

#[cfg(test)]
mod tests;
