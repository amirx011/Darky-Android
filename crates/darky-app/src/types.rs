use crate::*;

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

pub(crate) struct PendingClipboardRead {
    pub(crate) tab_id: usize,
    pub(crate) kind: ClipboardReadKind,
}

pub(crate) enum ClipboardReadKind {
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

pub(crate) struct PtyQueue {
    pub(crate) events: Mutex<VecDeque<PtyEvent>>,
    pub(crate) closed: AtomicBool,
}

pub(crate) type PtyQueueRef = Arc<PtyQueue>;
pub(crate) type StarshipInstallSlot = Arc<Mutex<Option<Result<std::path::PathBuf, String>>>>;
pub(crate) type ShellInstallSlot = Arc<Mutex<Option<(String, Result<(), String>)>>>;

/// Hold duration before a stationary finger turns into text selection.
pub(crate) const TOUCH_LONG_PRESS: Duration = Duration::from_millis(450);
/// How long copy/paste status feedback stays on screen.
pub(crate) const TOAST_DURATION: Duration = Duration::from_millis(1800);
/// Maximum time synchronized output can defer presentation before the UI
/// forces a frame anyway.
pub(crate) const SYNC_OUTPUT_TIMEOUT: Duration = Duration::from_millis(150);
/// Quiet period before resizing the embedded Wayland output after layout
/// changes so IME/window animations do not reconfigure clients every frame.
pub(crate) const DISPLAY_RESIZE_DEBOUNCE: Duration = Duration::from_millis(80);
/// Minimum quiet period before resizing the PTY while the keyboard animates.
#[cfg(target_os = "android")]
pub(crate) const RESIZE_DEBOUNCE: Duration = Duration::from_millis(80);

/// What a pane shows. Terminal panes own a PTY; local display panes render
/// the embedded Wayland compositor (and future RDP panes can share the path).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TabKind {
    #[default]
    Terminal,
    LocalDisplay,
    RdpSession,
}

impl TabKind {
    pub(crate) fn is_display(self) -> bool {
        matches!(self, TabKind::LocalDisplay | TabKind::RdpSession)
    }

    pub(crate) fn is_local_display(self) -> bool {
        matches!(self, TabKind::LocalDisplay)
    }

    pub(crate) fn is_rdp(self) -> bool {
        matches!(self, TabKind::RdpSession)
    }
}

/// Per-pane state for a local display: viewport zoom/pan plus temporary
/// trackpad gesture tracking.
#[derive(Clone, Debug)]
pub(crate) struct DisplayTabState {
    pub(crate) viewport: DisplayViewport,
    pub(crate) trackpad: bool,
    pub(crate) bar_collapsed: bool,
    /// Pointer position in compositor logical coordinates, used by trackpad
    /// relative motion so consecutive gestures accumulate smoothly.
    pub(crate) pointer: [f32; 2],
    pub(crate) pointer_valid: bool,
    /// Last averaged touching-finger position for trackpad drag, in physical
    /// screen coordinates.
    pub(crate) trackpad_last: Option<(f32, f32)>,
    /// Active touch sequence metadata for trackpad tap / two-finger scroll.
    pub(crate) trackpad_touch: Option<DisplayTrackpadTouch>,
}

impl Default for DisplayTabState {
    fn default() -> Self {
        Self {
            viewport: DisplayViewport::new(),
            trackpad: false,
            bar_collapsed: false,
            pointer: [0.0, 0.0],
            pointer_valid: false,
            trackpad_last: None,
            trackpad_touch: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DisplayTrackpadTouch {
    pub(crate) fingers: u8,
    pub(crate) start: (f32, f32),
    pub(crate) last: (f32, f32),
    pub(crate) moved: bool,
    pub(crate) scroll_accum: f32,
}

pub(crate) struct Tab {
    pub(crate) id: usize,
    /// Tab strip group this pane belongs to (split panes share a group).
    pub(crate) group: usize,
    pub(crate) kind: TabKind,
    pub(crate) terminal: Terminal,
    pub(crate) display: DisplayTabState,
    pub(crate) rdp: RdpTabState,
    pub(crate) pty: Option<u32>,
    pub(crate) exited: bool,
    pub(crate) title: String,
    pub(crate) cwd: String,
    pub(crate) selection: Option<Selection>,
    /// Last PTY size sent to the kernel (cols, rows, width px, height px).
    pub(crate) pty_size: (u16, u16, u16, u16),
    /// Deferred PTY resize waiting for the viewport to settle.
    pub(crate) pending_resize: Option<(Instant, u16, u16, u16, u16)>,
    /// Profile that spawned this pane (empty for the default config).
    pub(crate) profile_name: String,
    pub(crate) bell_mode: BellMode,
    pub(crate) monitor_activity: bool,
    pub(crate) monitor_silence_secs: Option<u64>,
    pub(crate) monitor_finish: bool,
    pub(crate) last_output_at: Instant,
    pub(crate) silence_notified: bool,
    pub(crate) has_unread_activity: bool,
    pub(crate) has_bell_badge: bool,
    pub(crate) read_only: bool,
    pub(crate) custom_title: Option<String>,
    pub(crate) tab_color: Option<Rgb>,
    pub(crate) flow_paused: bool,
    /// Number of OSC 133 marks already inspected for finish monitors.
    pub(crate) seen_shell_marks: usize,
    /// Held-back PTY tail that may begin a split ZModem marker.
    pub(crate) zmodem_tail: Vec<u8>,
    /// Ignore late ZModem initiation headers until this instant after a
    /// cancelled or failed transfer so a stale remote side cannot re-prompt.
    pub(crate) zmodem_suppress_until: Option<Instant>,
}

/// A detected ZModem transfer that must be confirmed by the user before any
/// tool is spawned or file picker opened.
pub(crate) struct PendingZmodem {
    pub(crate) tab_id: usize,
    pub(crate) pty_id: u32,
    pub(crate) kind: zmodem::ZmodemKind,
    pub(crate) protocol: Vec<u8>,
    pub(crate) destination: String,
    pub(crate) host_dir: Option<std::path::PathBuf>,
    pub(crate) guest_cwd: Option<String>,
}

/// Pending file-picker callback for a guest-initiated ZModem upload.
pub(crate) struct ZmodemPick {
    pub(crate) tab_id: usize,
    pub(crate) pty_id: u32,
    pub(crate) protocol: Vec<u8>,
    pub(crate) rx: std::sync::mpsc::Receiver<Option<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TouchMode {
    Tap,
    Scroll,
    Select,
    Mouse,
}

#[derive(Clone, Debug)]
pub(crate) struct TouchGesture {
    pub(crate) finger: FingerId,
    pub(crate) start: (f32, f32),
    pub(crate) last: (f32, f32),
    pub(crate) started: Instant,
    pub(crate) moved: bool,
    pub(crate) long_press: bool,
    pub(crate) mode: TouchMode,
    pub(crate) cell: Option<(usize, usize)>,
    pub(crate) anchor: Option<(usize, usize)>,
    /// Word selected by a long press; dragging extends from this whole range.
    pub(crate) initial_selection: Option<Selection>,
    /// The terminal requested mouse reporting when the finger went down.
    pub(crate) mouse_passthrough: bool,
    /// Mouse press has been sent for this gesture.
    pub(crate) mouse_sent: bool,
    /// Drag started on a scrollable settings/panel surface rather than the terminal.
    pub(crate) panel: bool,
    /// Drag started inside an open dropdown menu, so it scrolls the menu rows.
    pub(crate) dropdown: bool,
    /// Touch started inside the mobile keybar.
    pub(crate) keybar: bool,
    /// A horizontal keybar swipe already changed the page.
    pub(crate) keybar_swiped: bool,
    /// Fractional pixels accumulated while drag-scrolling an overlay.
    pub(crate) scroll_accum: f32,
}

/// A finger currently on the surface. Kept separately from `TouchGesture` so
/// a second finger can arrive mid-drag for pinch zoom or parallel taps.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TouchContact {
    pub(crate) finger: FingerId,
    pub(crate) pos: (f32, f32),
    pub(crate) start: (f32, f32),
}

/// Two-finger pinch state: baseline distance and the font size when it began.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PinchState {
    pub(crate) start_distance: f32,
    pub(crate) start_font: f32,
    /** Font size last applied, so zoom steps only on meaningful changes. */
    pub(crate) applied_font: f32,
    /// Display viewport snapshot when a display pinch began.
    pub(crate) start_viewport: Option<DisplayViewport>,
    /// Last averaged finger midpoint for display pinch-pan.
    pub(crate) last_mid: (f32, f32),
}

/// Pending drag-and-drop payload. Data prefetched on `DragEntered` stays
/// pending until `DragDropped`; a data transfer that arrives after the drop
/// is delivered immediately.
#[derive(Default)]
pub(crate) struct DropState {
    pub(crate) pending: Option<Vec<String>>,
    pub(crate) dropped: bool,
}

impl DropState {
    pub(crate) fn enter(&mut self) {
        self.pending = None;
        self.dropped = false;
    }

    pub(crate) fn drop_pending(&mut self) -> Option<Vec<String>> {
        self.dropped = true;
        self.pending.take()
    }

    pub(crate) fn leave(&mut self) {
        self.pending = None;
        self.dropped = false;
    }

    pub(crate) fn data(&mut self, paths: Vec<String>) -> Option<Vec<String>> {
        if self.dropped {
            Some(paths)
        } else {
            self.pending = Some(paths);
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipboardReadSource {
    System,
    Primary,
    Cut(usize),
}

impl ExportStyle {
    pub(crate) fn for_cell(term: &Terminal, cell: &darky_term::Cell) -> Self {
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

    pub(crate) fn sgr(self) -> String {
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

    pub(crate) fn css(self, default_fg: [u8; 3], default_bg: [u8; 3]) -> String {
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

    pub(crate) fn is_default(self) -> bool {
        self == Self::default()
    }
}
