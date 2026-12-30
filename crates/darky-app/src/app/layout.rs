use crate::*;

/// Pixels scrolled per wheel notch in the settings panel.
pub(crate) const SETTINGS_WHEEL_STEP: f32 = 96.0;

/// Next scroll offset for the settings panel. Kept pure so the speed and
/// clamping rules are covered by unit tests.
pub(crate) fn settings_scroll_target(current: f32, delta_lines: f32, scale: f32, max: f32) -> f32 {
    (current - delta_lines * SETTINGS_WHEEL_STEP * scale).clamp(0.0, max.max(0.0))
}

/// Scroll the settings panel by a raw pixel drag (touch or touchpad).
/// Positive `delta_y` moves the finger down and therefore scrolls content up.
pub(crate) fn settings_scroll_by_pixels(current: f32, delta_y: f32, max: f32) -> f32 {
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
pub(crate) fn settings_scroll_from_delta(
    current: f32,
    delta: MouseScrollDelta,
    scale: f32,
    max: f32,
) -> f32 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => settings_scroll_target(current, y, scale, max),
        MouseScrollDelta::PixelDelta(pos) => settings_scroll_by_pixels(current, pos.y as f32, max),
        _ => current.clamp(0.0, max.max(0.0)),
    }
}

/// Row heights (in logical pixels before DPI scaling) for the scrollable
/// overlays. Shared by rendering and touch-drag scrolling so a drag advances
/// exactly one row per row height.
pub(crate) const PALETTE_ROW_HEIGHT: f32 = 32.0;
pub(crate) const LIST_OVERLAY_ROW_HEIGHT: f32 = 40.0;
pub(crate) const TAB_LIST_ROW_HEIGHT: f32 = 36.0;

/// Move a scrollable overlay's first visible row by `rows` whole rows,
/// clamped to the valid `0..=len-visible` range.
pub(crate) fn overlay_scroll_offset(
    current: usize,
    len: usize,
    visible: usize,
    rows: isize,
) -> usize {
    let visible = visible.max(1);
    let max_scroll = len.saturating_sub(visible);
    let current = current.min(max_scroll) as isize;
    let next = current.saturating_add(rows);
    if next <= 0 {
        0
    } else {
        (next as usize).min(max_scroll)
    }
}

/// Adjust a scroll offset so `selected` is inside the visible window after
/// keyboard navigation.
pub(crate) fn scroll_selection_into_view(
    scroll: usize,
    selected: usize,
    visible: usize,
    len: usize,
) -> usize {
    if len == 0 {
        return 0;
    }
    let selected = selected.min(len - 1);
    let visible = visible.max(1);
    let max_scroll = len.saturating_sub(visible);
    let mut scroll = scroll.min(max_scroll);
    if selected < scroll {
        scroll = selected.min(max_scroll);
    } else if selected >= scroll.saturating_add(visible) {
        scroll = selected
            .saturating_add(1)
            .saturating_sub(visible)
            .min(max_scroll);
    }
    scroll
}

/// Keep the selected row visible when touch scrolling moves the viewport.
pub(crate) fn clamp_selection_to_window(
    selected: usize,
    scroll: usize,
    visible: usize,
    len: usize,
) -> usize {
    if len == 0 {
        return 0;
    }
    let visible = visible.max(1);
    let max_scroll = len.saturating_sub(visible);
    let scroll = scroll.min(max_scroll);
    let lo = scroll.min(len - 1);
    let hi = scroll
        .saturating_add(visible)
        .saturating_sub(1)
        .min(len - 1);
    selected.clamp(lo, hi.max(lo))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListMode {
    Snippets,
    SshHosts,
    RdpHosts,
    Unicode,
}

#[derive(Clone, Debug)]
pub(crate) struct ListEntry {
    pub(crate) label: String,
    pub(crate) sub: String,
    pub(crate) value: String,
    pub(crate) auto_enter: bool,
    /// Direct argument vector (SSH bookmarks) used instead of typing `value`.
    pub(crate) argv: Option<Vec<String>>,
    /// Saved RDP bookmark backing this entry, if any.
    pub(crate) rdp_host: Option<snippets::RdpHost>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ListAction {
    Send { text: String, enter: bool },
    Ssh { label: String, argv: Vec<String> },
    Rdp { host: snippets::RdpHost },
    InsertGlyph(String),
    CopyGlyph(String),
}

pub(crate) fn list_action(mode: ListMode, entry: &ListEntry, copy: bool) -> ListAction {
    match mode {
        ListMode::Snippets => ListAction::Send {
            text: entry.value.clone(),
            enter: entry.auto_enter,
        },
        ListMode::SshHosts | ListMode::RdpHosts => {
            if let Some(host) = entry.rdp_host.clone() {
                ListAction::Rdp { host }
            } else if let Some(argv) = entry.argv.clone() {
                ListAction::Ssh {
                    label: entry.label.clone(),
                    argv,
                }
            } else {
                ListAction::Send {
                    text: entry.value.clone(),
                    enter: true,
                }
            }
        }
        ListMode::Unicode => {
            if copy {
                ListAction::CopyGlyph(entry.value.clone())
            } else {
                ListAction::InsertGlyph(entry.value.clone())
            }
        }
    }
}

pub(crate) fn hint_pick_for(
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

pub(crate) fn hint_target_for(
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

pub(crate) fn keybar_swipe_page(page: u8, delta: i32, pages: usize) -> u8 {
    let pages = pages.max(1) as i32;
    (page as i32 + delta).rem_euclid(pages) as u8
}

pub(crate) fn encode_mobile_key_bytes(
    terminal: &Terminal,
    code: u32,
    text: Option<String>,
    mods: u8,
) -> Vec<u8> {
    let flags = terminal.kitty_keyboard_flags();
    if flags == 0
        && code == KITTY_KEY_TAB
        && (mods & KITTY_MOD_SHIFT) != 0
        && (mods & (KITTY_MOD_CTRL | KITTY_MOD_ALT | KITTY_MOD_SUPER)) == 0
    {
        return vec![0x1b, b'[', b'Z'];
    }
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

pub(crate) fn collect_pane_rects(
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

pub(crate) fn list_selection_step(current: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        0
    } else {
        (current as isize + delta).rem_euclid(len as isize) as usize
    }
}

pub(crate) fn list_entries_for(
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
                rdp_host: None,
            })
            .collect(),
        ListMode::SshHosts | ListMode::RdpHosts => {
            let mut entries = Vec::new();
            if mode == ListMode::SshHosts {
                let mut hosts = data.ssh_hosts.clone();
                for host in ssh_config_hosts {
                    if !hosts.iter().any(|existing| existing.name == host.name) {
                        hosts.push(host.clone());
                    }
                }
                entries.extend(hosts.into_iter().map(|host| {
                    let command = host.command_for(host.sftp);
                    let argv = host.argv_for(host.sftp);
                    ListEntry {
                        label: host.name,
                        sub: command.clone(),
                        value: command,
                        auto_enter: true,
                        argv: Some(argv),
                        rdp_host: None,
                    }
                }));
            }
            entries.extend(data.rdp_hosts.iter().cloned().map(|host| {
                let target = host.effective_hostname();
                let mut parts = Vec::new();
                if let Some(user) = host.effective_username() {
                    parts.push(format!("{user}@{target}"));
                } else {
                    parts.push(target.to_string());
                }
                parts.push(format!("port={}", host.effective_port()));
                if let Some(ssh) = host.ssh_host.as_deref() {
                    parts.push(format!("ssh={ssh}"));
                }
                let sub = format!("RDP  ·  {}", parts.join(" "));
                ListEntry {
                    label: host.name.clone(),
                    sub: sub.clone(),
                    value: sub,
                    auto_enter: true,
                    argv: None,
                    rdp_host: Some(host),
                }
            }));
            entries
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
                        rdp_host: None,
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
                    rdp_host: None,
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

pub(crate) fn new_tab_size(
    active: Option<(usize, usize)>,
    last_cols: usize,
    last_rows: usize,
) -> (usize, usize) {
    let (cols, rows) = active.unwrap_or((last_cols, last_rows));
    (cols.max(2), rows.max(2))
}

pub(crate) fn split_pane_size(cols: usize, rows: usize, axis: SplitAxis) -> (usize, usize) {
    let cols = cols.max(4);
    let rows = rows.max(4);
    match axis {
        SplitAxis::Columns => ((cols / 2).max(2), rows),
        SplitAxis::Rows => (cols, (rows / 2).max(2)),
    }
}

pub(crate) fn config_stamp() -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(app_config::config_path()).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

pub(crate) fn effective_mono(config: &Config) -> String {
    let name = config.font_family.trim();
    if name.is_empty() {
        "monospace".to_string()
    } else {
        name.to_string()
    }
}

pub(crate) fn cursor_shape_from_config(style: &str) -> CursorShape {
    match style {
        "bar" => CursorShape::Bar,
        "underline" => CursorShape::Underline,
        _ => CursorShape::Block,
    }
}

pub(crate) fn theme_rgb(hex: &str) -> Rgb {
    hex_to_rgb(hex)
}

pub(crate) fn directory_title(path: &str) -> String {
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
pub(crate) const MAX_BACKGROUND_PIXELS: usize = 64 * 1024 * 1024;

pub(crate) const MAX_BACKGROUND_DIM: u32 = 8192;

pub(crate) fn load_background_png(path: &str) -> Result<(u32, u32, Vec<u8>), String> {
    let bytes = std::fs::read(path).map_err(|err| format!("{path}: {err}"))?;
    decode_background_png(&bytes).ok_or_else(|| format!("{path}: unsupported or oversized PNG"))
}

pub(crate) fn logo_image(id: u32, bytes: &[u8]) -> Option<Image> {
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

pub(crate) fn window_icon() -> Option<Icon> {
    let (width, height, rgba) =
        decode_png_rgba(include_bytes!("../../../../assets/icons/128x128.png"))?;
    let icon: Icon = RgbaIcon::new(rgba, width, height).ok()?.into();
    Some(icon)
}
