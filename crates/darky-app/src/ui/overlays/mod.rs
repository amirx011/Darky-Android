use super::*;

mod list;
mod modals;
mod picker;

#[derive(Clone, Copy, Debug)]
pub struct SearchMatch {
    pub abs_row: u64,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct DisplayPaneView<'a> {
    pub viewport: DisplayViewport,
    pub trackpad: bool,
    pub bar_collapsed: bool,
    pub running: bool,
    pub frame_width: u32,
    pub frame_height: u32,
    pub rdp: bool,
    pub rdp_status: &'a str,
    pub rdp_error: &'a str,
}

#[derive(Clone, Copy)]
pub struct PaneView<'a> {
    pub tab_id: usize,
    pub term: &'a Terminal,
    pub rect: Rect,
    pub selection: Option<Selection>,
    pub focused: bool,
    pub broadcast: bool,
    pub flow_paused: bool,
    pub kind: crate::TabKind,
    pub display: Option<DisplayPaneView<'a>>,
}

#[derive(Clone, Debug)]
pub struct SplitHandleUi {
    pub path: Vec<bool>,
    pub columns: bool,
    pub area: Rect,
    pub rect: Rect,
}

pub struct SearchOverlay {
    pub query: String,
    pub case_sensitive: bool,
    pub regex: bool,
    pub whole_word: bool,
    pub count: usize,
    pub current: usize,
}

#[derive(Clone, Debug)]
pub struct PaletteOverlayItem {
    pub label: String,
    pub group_label: String,
}

pub struct PaletteOverlay {
    pub query: String,
    pub items: Vec<PaletteOverlayItem>,
    pub selected: usize,
    pub rename: bool,
}

#[derive(Clone, Debug)]
pub struct HostRowView {
    pub name: String,
    pub sub: String,
    pub detail: String,
    pub badges: Vec<String>,
    pub config: bool,
    pub confirm_delete: bool,
}

#[derive(Clone, Debug)]
pub struct HostFieldView {
    pub field: HostFormField,
    pub label: String,
    pub value: String,
    pub placeholder: String,
}

#[derive(Clone, Debug)]
pub struct HostToggleView {
    pub field: HostFormField,
    pub label: String,
    pub checked: bool,
}

#[derive(Clone, Debug)]
pub struct HostEditorOverlay {
    pub title: String,
    pub fields: Vec<HostFieldView>,
    pub toggles: Vec<HostToggleView>,
    pub focus: HostFormField,
    pub error: Option<String>,
    pub editing: bool,
    pub note: String,
}

#[derive(Clone, Debug)]
pub struct HostsOverlay {
    pub tab: HostsTab,
    pub query: String,
    pub search_focus: bool,
    pub rows: Vec<HostRowView>,
    pub notice: Option<(String, bool)>,
    pub editor: Option<HostEditorOverlay>,
}

#[derive(Clone, Debug)]
pub struct HintBadge {
    pub label: String,
    pub row: usize,
    pub col: usize,
}

pub struct HintsOverlay {
    pub badges: Vec<HintBadge>,
    pub filter: String,
    pub picked: Option<usize>,
}

pub struct ListOverlayItem {
    pub label: String,
    pub sub: String,
}

pub struct ListOverlay {
    pub title: String,
    pub query: String,
    pub placeholder: String,
    pub items: Vec<ListOverlayItem>,
    pub selected: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct SelectionOverlay {
    /// Visible selection of the focused pane, relative to the viewport.
    pub selection: Selection,
    /// False when the selection's start endpoint is scrolled off-screen.
    pub start_visible: bool,
    /// False when the selection's end endpoint is scrolled off-screen.
    pub end_visible: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ZmodemConfirmOverlay<'a> {
    pub kind: crate::zmodem::ZmodemKind,
    pub destination: &'a str,
}

pub struct TofuConfirmOverlay {
    pub host: String,
    pub port: u16,
    pub expected: Option<String>,
    pub fingerprint: String,
}

pub struct CredentialOverlay {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub domain: String,
    pub password_len: usize,
    pub focus: RdpCredentialField,
}

pub struct FrameOverlays<'a> {
    pub search: Option<SearchOverlay>,
    pub palette: Option<PaletteOverlay>,
    pub paste_confirm: bool,
    pub clipboard_read_confirm: bool,
    pub zmodem_confirm: Option<ZmodemConfirmOverlay<'a>>,
    pub rdp_tofu: Option<TofuConfirmOverlay>,
    pub rdp_credential: Option<CredentialOverlay>,
    pub search_matches: &'a [SearchMatch],
    pub search_current: Option<usize>,
    pub split_handles: &'a [SplitHandleUi],
    /// Visible selection overlay of the focused pane.
    pub selection: Option<SelectionOverlay>,
    pub selection_extras: &'a [(String, HitAction)],
    pub hints: Option<HintsOverlay>,
    pub list: Option<ListOverlay>,
    pub hosts: Option<HostsOverlay>,
    pub broadcast: bool,
    pub zoomed: bool,
    /// Selected item highlighted in the Android bottom dock.
    pub dock_active: DockDestination,
}
