//! Background Tokio RDP session runner: TCP/TLS handshake, TOFU certificate
//! verification, active-session loop, input/resize/clipboard channels and
//! framebuffer publication.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use darky_core::snippets::RdpClipboardPolicy;
use darky_display::{DamageRect, FrameStore};
use ironrdp_cliprdr::backend::CliprdrBackendFactory as _;
use ironrdp_cliprdr::pdu::{ClipboardFormat, ClipboardFormatId};
use ironrdp_cliprdr::{Cliprdr, CliprdrClient};
use ironrdp_connector::connection_activation::ConnectionActivationState;
use ironrdp_connector::{BitmapConfig, ClientConnector, ConnectionResult, DesktopSize, ServerName};
use ironrdp_core::WriteBuf;
use ironrdp_displaycontrol::client::DisplayControlClient;
use ironrdp_displaycontrol::pdu::MonitorLayoutEntry;
use ironrdp_dvc::DrdynvcClient;
use ironrdp_graphics::image_processing::PixelFormat;
use ironrdp_pdu::gcc::KeyboardType;
use ironrdp_pdu::rdp::capability_sets::MajorPlatformType;
use ironrdp_pdu::rdp::client_info::{CompressionType, PerformanceFlags, TimezoneInfo};
use ironrdp_session::image::DecodedImage;
use ironrdp_session::{
    ActiveStage, ActiveStageBuilder, ActiveStageOutput, DrawingOrdersConfig,
    GracefulDisconnectReason, SessionResult, fast_path,
};
use ironrdp_tls::extract_tls_server_public_key;
use ironrdp_tokio::{
    FramedWrite as _, connect_begin, connect_finalize, single_sequence_step_read, split_tokio_framed,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use x509_cert::der::Encode as _;

use crate::clipboard::{ClipboardOutbox, ClipboardShared, TextClipboardFactory, new_outbox};
use crate::credentials::RdpCredentials;
use crate::framebuffer::RdpFramebuffer;
use crate::network::DarkyNetworkClient;
use crate::scancodes::{
    MouseButton, evdev_to_scancode, mouse_button, mouse_move, mouse_wheel, unicode_events,
};
use crate::tofu::{Fingerprint, TofuDecision, TofuStore, VerificationOutcome, verify_fingerprint};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const RESIZE_DEBOUNCE: Duration = Duration::from_millis(90);
const CLIPBOARD_OUTBOX_POLL: Duration = Duration::from_millis(100);
const CLIPBOARD_TIMEOUT_POLL: Duration = Duration::from_secs(5);
const CLOSE_GRACE: Duration = Duration::from_secs(3);
const SHUTDOWN_FLUSH_DELAY: Duration = Duration::from_millis(50);

/// Challenge presented to the UI when a server certificate is unknown or has
/// changed. The prompter must block until the user answers and return `true`
/// to accept (persisting the fingerprint) or `false` to reject.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TofuChallenge {
    pub host: String,
    pub port: u16,
    pub decision: TofuDecision,
    pub fingerprint: Fingerprint,
}

pub type TofuPrompter = Arc<dyn Fn(&TofuChallenge) -> bool + Send + Sync>;

/// Input events accepted by a running RDP session.
#[derive(Clone, Debug)]
pub enum RdpInput {
    /// Map an evdev keycode (e.g. from Darky's key maps) to a set-1 scancode.
    Key { evdev: u32, pressed: bool },
    /// Committed IME text, translated to Unicode fast-path key events.
    Text(String),
    MouseMove {
        x: u16,
        y: u16,
    },
    MouseButton {
        button: MouseButton,
        pressed: bool,
        x: u16,
        y: u16,
    },
    MouseWheel {
        units: i16,
        x: u16,
        y: u16,
    },
    /// Request a DisplayControl desktop resize (debounced by the session loop).
    Resize {
        width: u16,
        height: u16,
        scale_factor: u32,
        physical_size: Option<(u32, u32)>,
    },
    /// Local clipboard text changed and should be advertised to the server.
    ClipboardChanged,
    Close,
}

/// Events emitted from the session thread to the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RdpEvent {
    Connected {
        width: u16,
        height: u16,
    },
    Resized {
        width: u16,
        height: u16,
    },
    ClipboardText(String),
    Closed {
        reason: String,
    },
    Failed {
        message: String,
    },
}

/// Connection/session configuration. Credentials are kept in a zeroizing
/// wrapper and never included in logs or debug output.
pub struct RdpSessionConfig {
    /// Server identity used for TLS SNI, CredSSP and TOFU keying.
    pub host: String,
    /// Server port used for TOFU keying.
    pub port: u16,
    /// TCP target host (may be `127.0.0.1` when using an SSH tunnel).
    pub connect_host: String,
    /// TCP target port (may be the local tunnel port).
    pub connect_port: u16,
    pub credentials: RdpCredentials,
    pub desktop_width: u16,
    pub desktop_height: u16,
    pub dynamic_resize: bool,
    pub clipboard_policy: RdpClipboardPolicy,
    pub clipboard_foreground: bool,
    /// TOFU store path; `None` uses Darky's default known-hosts database.
    pub tofu_store_path: Option<PathBuf>,
    /// UI prompter for unknown/changed certificates. `None` rejects.
    pub tofu_prompt: Option<TofuPrompter>,
    /// Called after new frames, clipboard text or lifecycle events are ready.
    pub wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl RdpSessionConfig {
    pub fn new(host: impl Into<String>, port: u16, credentials: RdpCredentials) -> Self {
        let host = host.into();
        Self {
            connect_host: host.clone(),
            connect_port: port,
            host,
            port,
            credentials,
            desktop_width: darky_core::snippets::DEFAULT_RDP_WIDTH,
            desktop_height: darky_core::snippets::DEFAULT_RDP_HEIGHT,
            dynamic_resize: true,
            clipboard_policy: RdpClipboardPolicy::Disabled,
            clipboard_foreground: false,
            tofu_store_path: None,
            tofu_prompt: None,
            wake: None,
        }
    }

    fn tofu_path(&self) -> PathBuf {
        self.tofu_store_path
            .clone()
            .unwrap_or_else(TofuStore::default_path)
    }

    fn validate(&self) -> Result<(), String> {
        if self.host.trim().is_empty()
            || self
                .host
                .chars()
                .any(|ch| ch.is_control() || ch.is_whitespace())
        {
            return Err("RDP host is invalid".to_string());
        }
        if self.port == 0 {
            return Err("RDP port must be between 1 and 65535".to_string());
        }
        if self.connect_host.trim().is_empty()
            || self
                .connect_host
                .chars()
                .any(|ch| ch.is_control() || ch.is_whitespace())
        {
            return Err("RDP connect host is invalid".to_string());
        }
        if self.connect_port == 0 {
            return Err("RDP connect port must be between 1 and 65535".to_string());
        }
        if self.desktop_width == 0 || self.desktop_width > 8192 {
            return Err("RDP desktop width must be between 1 and 8192".to_string());
        }
        if self.desktop_height == 0 || self.desktop_height > 8192 {
            return Err("RDP desktop height must be between 1 and 8192".to_string());
        }
        Ok(())
    }
}

/// Handle to a background RDP session thread.
pub struct RdpSession {
    frame_store: Arc<FrameStore>,
    input_tx: UnboundedSender<RdpInput>,
    events: Arc<Mutex<VecDeque<RdpEvent>>>,
    clipboard: ClipboardShared,
    thread: Option<JoinHandle<()>>,
}

impl RdpSession {
    /// Validate `config` and start the background session thread.
    pub fn spawn(config: RdpSessionConfig) -> Result<Self, String> {
        config.validate()?;
        let frame_store = Arc::new(FrameStore::new(
            u32::from(config.desktop_width),
            u32::from(config.desktop_height),
        ));
        let events = Arc::new(Mutex::new(VecDeque::new()));
        let clipboard = ClipboardShared::new(config.clipboard_policy, config.clipboard_foreground);
        let outbox = new_outbox();
        let (input_tx, input_rx) = mpsc::unbounded_channel();

        let resources = SessionResources {
            frame_store: frame_store.clone(),
            events: events.clone(),
            wake: config.wake.clone(),
            clipboard: clipboard.clone(),
            clipboard_factory: if config.clipboard_policy.enabled() {
                Some(TextClipboardFactory::new(
                    clipboard.clone(),
                    outbox.clone(),
                    std::env::temp_dir().to_string_lossy().into_owned(),
                ))
            } else {
                None
            },
            outbox,
        };

        let thread = thread::Builder::new()
            .name("darky-rdp".to_string())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(err) => {
                        resources.emit(RdpEvent::Failed {
                            message: format!("could not start RDP runtime: {err}"),
                        });
                        return;
                    }
                };
                if let Err(message) = runtime.block_on(run_session(config, input_rx, resources)) {
                    eprintln!("darky-rdp: session ended: {message}");
                }
            })
            .map_err(|err| format!("could not start RDP thread: {err}"))?;

        Ok(Self {
            frame_store,
            input_tx,
            events,
            clipboard,
            thread: Some(thread),
        })
    }

    pub fn frame_store(&self) -> Arc<FrameStore> {
        self.frame_store.clone()
    }

    pub fn clipboard(&self) -> &ClipboardShared {
        &self.clipboard
    }

    pub fn send_input(&self, input: RdpInput) -> bool {
        self.input_tx.send(input).is_ok()
    }

    pub fn key(&self, evdev: u32, pressed: bool) -> bool {
        self.send_input(RdpInput::Key { evdev, pressed })
    }

    pub fn text(&self, text: impl Into<String>) -> bool {
        self.send_input(RdpInput::Text(text.into()))
    }

    pub fn mouse_move(&self, x: u16, y: u16) -> bool {
        self.send_input(RdpInput::MouseMove { x, y })
    }

    pub fn mouse_button(&self, button: MouseButton, pressed: bool, x: u16, y: u16) -> bool {
        self.send_input(RdpInput::MouseButton {
            button,
            pressed,
            x,
            y,
        })
    }

    pub fn mouse_wheel(&self, units: i16, x: u16, y: u16) -> bool {
        self.send_input(RdpInput::MouseWheel { units, x, y })
    }

    pub fn resize(&self, width: u16, height: u16) -> bool {
        self.send_input(RdpInput::Resize {
            width,
            height,
            scale_factor: 100,
            physical_size: None,
        })
    }

    pub fn clipboard_changed(&self) -> bool {
        self.send_input(RdpInput::ClipboardChanged)
    }

    pub fn close(&self) -> bool {
        self.send_input(RdpInput::Close)
    }

    pub fn drain_events(&self) -> Vec<RdpEvent> {
        let mut queue = self
            .events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        queue.drain(..).collect()
    }

    /// Wait for the background session thread to finish. Intended for tests.
    pub fn join(mut self) -> Result<(), String> {
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| "RDP session thread panicked".to_string())?;
        }
        Ok(())
    }
}

impl Drop for RdpSession {
    fn drop(&mut self) {
        // Dropping the sender wakes `input_rx.recv()` in the session loop,
        // which initiates a graceful shutdown.
        let _ = self.input_tx.send(RdpInput::Close);
    }
}

struct SessionResources {
    frame_store: Arc<FrameStore>,
    events: Arc<Mutex<VecDeque<RdpEvent>>>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    clipboard: ClipboardShared,
    clipboard_factory: Option<TextClipboardFactory>,
    outbox: ClipboardOutbox,
}

impl SessionResources {
    fn emit(&self, event: RdpEvent) {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push_back(event);
        self.wake();
    }

    fn wake(&self) {
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    fn take_remote_clipboard(&self) {
        if let Some(text) = self.clipboard.take_remote_text() {
            self.emit(RdpEvent::ClipboardText(text));
        }
    }
}

async fn run_session(
    config: RdpSessionConfig,
    mut input_rx: UnboundedReceiver<RdpInput>,
    resources: SessionResources,
) -> Result<(), String> {
    let mut desktop = (config.desktop_width, config.desktop_height);
    loop {
        match run_connection(&config, desktop, &mut input_rx, &resources).await {
            Ok(SessionFlow::Reconnect { width, height }) => {
                desktop = (width, height);
            }
            Ok(SessionFlow::Closed { reason }) => {
                resources.emit(RdpEvent::Closed { reason });
                return Ok(());
            }
            Err(err) => {
                let message = err.to_string();
                resources.emit(RdpEvent::Failed {
                    message: message.clone(),
                });
                return Err(message);
            }
        }
    }
}

enum SessionFlow {
    Reconnect { width: u16, height: u16 },
    Closed { reason: String },
}

struct ConnectError(String);

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn connect_err(context: &str, err: impl std::fmt::Display) -> ConnectError {
    ConnectError(format!("{context}: {err}"))
}

trait AsyncReadWrite: AsyncRead + AsyncWrite {}
impl<T> AsyncReadWrite for T where T: AsyncRead + AsyncWrite {}
type UpgradedFramed = ironrdp_tokio::TokioFramed<Box<dyn AsyncReadWrite + Unpin + Send + Sync>>;

async fn active_session(
    framed: UpgradedFramed,
    connection_result: ConnectionResult,
    input_rx: &mut UnboundedReceiver<RdpInput>,
    resources: &SessionResources,
    config: &RdpSessionConfig,
) -> SessionResult<SessionFlow> {
    let (mut reader, mut writer) = split_tokio_framed(framed);
    let desktop_size = connection_result.desktop_size;
    let mut image = DecodedImage::new(PixelFormat::RgbA32, desktop_size.width, desktop_size.height);
    let activation_factory = connection_result.activation_factory;
    let window_support_level = connection_result.window_support_level;
    let drawing_orders_color_depth = connection_result.drawing_orders_color_depth;

    let mut active_stage = ActiveStageBuilder {
        static_channels: connection_result.static_channels,
        user_channel_id: connection_result.user_channel_id,
        io_channel_id: connection_result.io_channel_id,
        message_channel_id: connection_result.message_channel_id,
        share_id: connection_result.share_id,
        compression_type: connection_result.compression_type,
        enable_server_pointer: connection_result.enable_server_pointer,
        pointer_software_rendering: connection_result.pointer_software_rendering,
    }
    .build();
    active_stage.set_window_support_level(window_support_level);
    active_stage.set_drawing_orders(
        drawing_orders_color_depth.map(|color_depth| DrawingOrdersConfig { color_depth }),
    );

    let mut framebuffer =
        RdpFramebuffer::new(u32::from(desktop_size.width), u32::from(desktop_size.height));
    framebuffer.publish(
        &resources.frame_store,
        vec![DamageRect::full(
            framebuffer.width(),
            framebuffer.height(),
        )],
    );
    resources.emit(RdpEvent::Connected {
        width: desktop_size.width,
        height: desktop_size.height,
    });

    let mut clipboard_cleanup = tokio::time::interval(CLIPBOARD_TIMEOUT_POLL);
    let mut clipboard_outbox = tokio::time::interval(CLIPBOARD_OUTBOX_POLL);
    let mut pending_resize: Option<PendingResize> = None;
    let mut resize_deadline: Option<tokio::time::Instant> = None;
    let mut close_deadline: Option<tokio::time::Instant> = None;
    let mut closing = false;
    let clipboard_enabled = resources.clipboard_factory.is_some();

    let reason = 'outer: loop {
        let outputs = tokio::select! {
            frame = reader.read_pdu() => {
                let (action, payload) = frame.map_err(|err| ironrdp_session::custom_err!("read frame", err))?;
                let received_at = reader.last_read_at();
                active_stage.process(&mut image, action, &payload, received_at)?
            }
            input = input_rx.recv(), if !closing => {
                match input {
                    None | Some(RdpInput::Close) => {
                        closing = true;
                        close_deadline = Some(tokio::time::Instant::now() + CLOSE_GRACE);
                        active_stage.graceful_shutdown()?
                    }
                    Some(RdpInput::Key { evdev, pressed }) => {
                        match evdev_to_scancode(evdev) {
                            Some(scancode) => {
                                active_stage.process_fastpath_input(&mut image, &[scancode.event(pressed)])?
                            }
                            None => Vec::new(),
                        }
                    }
                    Some(RdpInput::Text(text)) => {
                        let events = unicode_events(&text);
                        active_stage.process_fastpath_input(&mut image, &events)?
                    }
                    Some(RdpInput::MouseMove { x, y }) => {
                        active_stage.process_fastpath_input(&mut image, &[mouse_move(x, y)])?
                    }
                    Some(RdpInput::MouseButton { button, pressed, x, y }) => {
                        active_stage.process_fastpath_input(
                            &mut image,
                            &[mouse_button(button, pressed, x, y)],
                        )?
                    }
                    Some(RdpInput::MouseWheel { units, x, y }) => {
                        active_stage.process_fastpath_input(&mut image, &[mouse_wheel(units, x, y)])?
                    }
                    Some(RdpInput::Resize { width, height, scale_factor, physical_size }) => {
                        if config.dynamic_resize {
                            pending_resize = Some(PendingResize {
                                width,
                                height,
                                scale_factor,
                                physical_size,
                            });
                            resize_deadline = Some(tokio::time::Instant::now() + RESIZE_DEBOUNCE);
                        }
                        Vec::new()
                    }
                    Some(RdpInput::ClipboardChanged) => {
                        clipboard_local_copy(&mut active_stage, resources)?
                    }
                }
            }
            _ = async {
                match resize_deadline {
                    Some(deadline) => tokio::time::sleep_until(deadline).await,
                    None => std::future::pending().await,
                }
            } => {
                resize_deadline = None;
                if let Some(resize) = pending_resize.take() {
                    let (width, height) = MonitorLayoutEntry::adjust_display_size(
                        u32::from(resize.width),
                        u32::from(resize.height),
                    );
                    if let Some(response_frame) = active_stage.encode_resize(
                        width,
                        height,
                        Some(resize.scale_factor),
                        resize.physical_size,
                    ) {
                        let frame = response_frame?;
                        if frame.is_empty() {
                            Vec::new()
                        } else {
                            vec![ActiveStageOutput::ResponseFrame(frame)]
                        }
                    } else {
                        let width = u16::try_from(width).map_err(|_| {
                            ironrdp_session::reason_err!("resize", "adjusted width out of range")
                        })?;
                        let height = u16::try_from(height).map_err(|_| {
                            ironrdp_session::reason_err!("resize", "adjusted height out of range")
                        })?;
                        return Ok(SessionFlow::Reconnect { width, height });
                    }
                } else {
                    Vec::new()
                }
            }
            _ = async {
                match close_deadline {
                    Some(deadline) => tokio::time::sleep_until(deadline).await,
                    None => std::future::pending().await,
                }
            } => {
                break 'outer GracefulDisconnectReason::UserInitiated;
            }
            _ = clipboard_outbox.tick(), if clipboard_enabled => {
                drain_clipboard_outbox(&mut active_stage, resources)?
            }
            _ = clipboard_cleanup.tick(), if clipboard_enabled => {
                drive_clipboard_timeouts(&mut active_stage)?
            }
        };

        let mut damage: Vec<DamageRect> = Vec::new();
        for out in outputs {
            match out {
                ActiveStageOutput::ResponseFrame(frame) => {
                    writer
                        .write_all(&frame)
                        .await
                        .map_err(|err| ironrdp_session::custom_err!("write response", err))?;
                }
                ActiveStageOutput::GraphicsUpdate(region) => {
                    let mut rects = framebuffer.apply_image(&image, Some(region));
                    damage.append(&mut rects);
                }
                ActiveStageOutput::DeactivateAll => {
                    let mut connection_activation = activation_factory.create();
                    let mut buf = WriteBuf::new();
                    'activation_seq: loop {
                        let written =
                            single_sequence_step_read(&mut reader, &mut connection_activation, &mut buf)
                                .await
                                .map_err(|err| {
                                    ironrdp_session::custom_err!(
                                        "read deactivation-reactivation sequence step",
                                        err
                                    )
                                })?;
                        if written.size().is_some() {
                            writer.write_all(buf.filled()).await.map_err(|err| {
                                ironrdp_session::custom_err!(
                                    "write deactivation-reactivation sequence step",
                                    err
                                )
                            })?;
                        }
                        if let ConnectionActivationState::Finalized {
                            desktop_size,
                            share_id,
                            enable_server_pointer,
                            pointer_software_rendering,
                            window_support_level,
                            drawing_orders_color_depth,
                            ..
                        } = connection_activation.connection_activation_state()
                        {
                            image = DecodedImage::new(
                                PixelFormat::RgbA32,
                                desktop_size.width,
                                desktop_size.height,
                            );
                            framebuffer = RdpFramebuffer::new(
                                u32::from(desktop_size.width),
                                u32::from(desktop_size.height),
                            );
                            damage.clear();
                            framebuffer.publish(
                                &resources.frame_store,
                                vec![DamageRect::full(
                                    framebuffer.width(),
                                    framebuffer.height(),
                                )],
                            );
                            resources.emit(RdpEvent::Resized {
                                width: desktop_size.width,
                                height: desktop_size.height,
                            });
                            active_stage.set_fastpath_processor(
                                fast_path::ProcessorBuilder {
                                    io_channel_id: connection_activation.io_channel_id(),
                                    user_channel_id: connection_activation.user_channel_id(),
                                    share_id,
                                    enable_server_pointer,
                                    pointer_software_rendering,
                                }
                                .build(),
                            );
                            active_stage.set_share_id(share_id);
                            active_stage.set_enable_server_pointer(enable_server_pointer);
                            active_stage.set_window_support_level(window_support_level);
                            active_stage.set_drawing_orders(
                                drawing_orders_color_depth
                                    .map(|color_depth| DrawingOrdersConfig { color_depth }),
                            );
                            break 'activation_seq;
                        }
                    }
                }
                ActiveStageOutput::Terminate(disconnect_reason) => {
                    break 'outer disconnect_reason;
                }
                _ => {}
            }
        }
        if !damage.is_empty() {
            framebuffer.publish(&resources.frame_store, damage);
            resources.wake();
        }

        // Drain any clipboard messages queued by the CLIPRDR backend while
        // processing server PDUs above.
        let extra_outputs = drain_clipboard_outbox(&mut active_stage, resources)?;
        for out in extra_outputs {
            if let ActiveStageOutput::ResponseFrame(frame) = out {
                writer
                    .write_all(&frame)
                    .await
                    .map_err(|err| ironrdp_session::custom_err!("write response", err))?;
            }
        }
        resources.take_remote_clipboard();
    };

    // Best-effort flush so a graceful shutdown frame reaches the server before
    // the socket is dropped.
    tokio::time::sleep(SHUTDOWN_FLUSH_DELAY).await;
    Ok(SessionFlow::Closed {
        reason: reason.description(),
    })
}

#[derive(Clone, Copy, Debug)]
struct PendingResize {
    width: u16,
    height: u16,
    scale_factor: u32,
    physical_size: Option<(u32, u32)>,
}

use clipboard::{clipboard_local_copy, drain_clipboard_outbox, drive_clipboard_timeouts};
use connect::run_connection;

mod clipboard;
mod connect;

#[cfg(test)]
mod tests;
