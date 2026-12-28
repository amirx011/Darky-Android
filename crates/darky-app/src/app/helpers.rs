use crate::*;

/// Target pane indices for `send_active`, skipping read-only panes and panes
/// without a PTY. `tabs` entries are `(tab_id, group, has_pty, read_only)`.
pub(crate) fn broadcast_target_indices(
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
pub(crate) fn flow_control_transition(data: &[u8], ixon: bool) -> Option<bool> {
    if data.contains(&0x13) && ixon {
        Some(true)
    } else if data.contains(&0x11) {
        Some(false)
    } else {
        None
    }
}

pub(crate) fn finish_notice_messages(
    lang: Lang,
    title: &str,
    code: Option<i32>,
) -> (String, String) {
    let msg = messages(lang);
    let title = fmt_arg(msg.finish_notice_title, title);
    let body = match code {
        Some(code) => fmt_arg(msg.finish_notice_exit, &fmt_num(lang, &code.to_string())),
        None => msg.finish_notice_done.to_string(),
    };
    (title, body)
}

pub(crate) fn bell_notification_messages(lang: Lang, title: &str) -> (String, String) {
    let msg = messages(lang);
    (
        fmt_arg(msg.bell_notice_title, title),
        msg.bell_notice_body.to_string(),
    )
}

pub(crate) fn activity_notification_messages(lang: Lang, title: &str) -> (String, String) {
    let msg = messages(lang);
    (
        fmt_arg(msg.activity_notice_title, title),
        msg.activity_notice_body.to_string(),
    )
}

pub(crate) fn silence_notification_messages(
    lang: Lang,
    title: &str,
    secs: u64,
) -> (String, String) {
    let msg = messages(lang);
    (
        fmt_args(
            msg.silence_notice_title,
            &[title, &fmt_num(lang, &secs.to_string())],
        ),
        msg.silence_notice_body.to_string(),
    )
}

pub(crate) fn effective_tab_title(custom_title: Option<&str>, fallback: &str) -> String {
    custom_title
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

pub(crate) fn tab_display_title(tab: &Tab) -> String {
    effective_tab_title(tab.custom_title.as_deref(), &tab.title)
}

/// Whether a monitored tab has been silent for its configured duration.
pub(crate) fn silence_due(
    last_output_at: Instant,
    secs: u64,
    notified: bool,
    now: Instant,
) -> bool {
    !notified && now.saturating_duration_since(last_output_at) >= Duration::from_secs(secs)
}

pub(crate) fn next_silence_monitor(current: Option<u64>) -> Option<u64> {
    match current {
        None => Some(10),
        Some(10) => Some(30),
        Some(30) => Some(60),
        _ => None,
    }
}

/// Whether a background tab should post an activity alert for new output.
pub(crate) fn activity_alert_due(
    index: usize,
    active_index: usize,
    monitor_activity: bool,
    has_unread_activity: bool,
) -> bool {
    index != active_index && monitor_activity && !has_unread_activity
}

/// Most recent OSC 133 `D` marker among the newly arrived shell marks.
pub(crate) fn new_finish_mark(marks: &[ShellMark], seen: usize) -> Option<Option<i32>> {
    let start = if marks.len() < seen { 0 } else { seen };
    marks[start..]
        .iter()
        .rev()
        .find(|mark| mark.kind == 'D')
        .map(|mark| mark.exit_code)
}

/// Whether a bell on a tab should mark it with an unread badge.
pub(crate) fn bell_badge_state(active: bool) -> bool {
    !active
}

/// Whether a bell should also post a system notification.
pub(crate) fn bell_notifies(focused: bool) -> bool {
    !focused
}

pub(crate) const TAB_COLORS: [Option<Rgb>; 6] = [
    Some([245, 158, 11]),
    Some([96, 165, 250]),
    Some([192, 132, 252]),
    Some([74, 222, 128]),
    Some([251, 113, 133]),
    None,
];

pub(crate) fn next_tab_color(current: Option<Rgb>) -> Option<Rgb> {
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
pub(crate) fn resolve_profile_theme(
    theme: &str,
    presets: &PresetFile,
) -> Option<(String, Option<&'static str>)> {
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

pub(crate) fn parse_hex_color(value: &str) -> Option<Rgb> {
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

/// Whether an OSC 99 notification should be shown given window focus.
/// `Invisible` is treated as background/unfocused until the platform exposes
/// a separate visibility signal.
pub(crate) fn notification_allowed(occasion: NotificationOccasion, focused: bool) -> bool {
    match occasion {
        NotificationOccasion::Always => true,
        NotificationOccasion::Unfocused | NotificationOccasion::Invisible => !focused,
    }
}

/// Which stores an OSC 52 write targets: system clipboard (`c`), virtual
/// PRIMARY (`p`/`s`) and cut buffers 0..7.
pub(crate) fn clipboard_write_destinations(targets: &str) -> (bool, bool, Vec<usize>) {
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
pub(crate) fn clipboard_read_source(targets: &str) -> ClipboardReadSource {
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

pub(crate) fn encode_osc52_reply(targets: &str, text: &str) -> Vec<u8> {
    use base64::Engine as _;
    let encoded = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
    format!("\x1b]52;{targets};{encoded}\x1b\\").into_bytes()
}

pub(crate) fn encode_mime_rdata_reply(mime: &str, id: Option<&str>, data: &[u8]) -> Vec<u8> {
    use base64::Engine as _;
    let encoded = base64::engine::general_purpose::STANDARD.encode(data);
    match id {
        Some(id) => {
            format!("\x1b]5522;type=rdata;mime={mime};id={id};{encoded}\x1b\\").into_bytes()
        }
        None => format!("\x1b]5522;type=rdata;mime={mime};{encoded}\x1b\\").into_bytes(),
    }
}

/// Latest IME/system-bar inset report from the Android Activity.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ReportedSurfaceInsets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub screen_height: f32,
    pub use_insets: bool,
}

/// Combine content-rect insets with the Java `WindowInsets` report without
/// double-counting an IME resize already reflected in the surface height.
/// `base` is the inset derived from `content_rect()` relative to the surface.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn combine_surface_insets(
    width: u32,
    height: u32,
    base: (f32, f32, f32, f32),
    reported: Option<ReportedSurfaceInsets>,
) -> (f32, f32, f32, f32) {
    let (mut left, mut top, mut right, mut bottom) = base;
    if let Some(report) = reported {
        if report.use_insets {
            left = left.max(report.left);
            top = top.max(report.top);
            right = right.max(report.right);
            let shrunk = (report.screen_height - height as f32).max(0.0);
            let extra_bottom = (report.bottom - shrunk).max(0.0);
            bottom = bottom.max(extra_bottom);
        }
    }
    let max_w = width as f32;
    let max_h = height as f32;
    left = left.clamp(0.0, max_w);
    right = right.clamp(0.0, max_w);
    top = top.clamp(0.0, max_h);
    bottom = bottom.clamp(0.0, max_h);
    (left, top, right, bottom)
}
