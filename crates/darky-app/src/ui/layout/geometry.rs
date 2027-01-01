use super::*;

/// Resolve a placement's absolute grid origin (row, column) in cells.
/// Relative placements (`P`/`Q` + `H`/`V`) are chained back to their root;
/// virtual placeholder parents use the top-left placeholder cell.
pub(crate) fn resolve_placement_origin(
    placement: &Placement,
    placements: &[&Placement],
    placeholder_origins: &PlaceholderOrigins,
    depth: usize,
) -> Option<(i64, i64)> {
    if placement.parent_image_id == 0 && placement.parent_placement_id == 0 {
        return Some((placement.abs_row as i64, placement.cell_x as i64));
    }
    if depth >= 64 {
        return None;
    }
    let parent = placements.iter().rev().find(|p| {
        p.image_id == placement.parent_image_id && p.placement_id == placement.parent_placement_id
    })?;
    let (row, col) = if parent.virtual_placeholder {
        placeholder_origins
            .get(&(parent.image_id, parent.placement_id))
            .map(|&(r, c)| (r as i64, c as i64))?
    } else {
        resolve_placement_origin(parent, placements, placeholder_origins, depth + 1)?
    };
    Some((
        row + placement.rel_row_offset as i64,
        col + placement.rel_col_offset as i64,
    ))
}


/// Decode `U+10EEEE` placeholder cells on the visible screen and group them
/// by `(image_id, placement_id)`. Also returns the top-left placeholder cell
/// of each virtual placement for relative-child resolution.
pub(crate) fn collect_placeholders(
    term: &Terminal,
    top_abs: i64,
    rows: usize,
    scroll: usize,
) -> (PlaceholderGroups, PlaceholderOrigins) {
    let mut groups: PlaceholderGroups = HashMap::new();
    let mut origins: PlaceholderOrigins = HashMap::new();
    for row in 0..rows {
        let Some(line) = term.view_line(row, scroll) else {
            continue;
        };
        let abs_row = top_abs.saturating_add(row as i64);
        if abs_row < 0 {
            continue;
        }
        let abs_row = abs_row as u64;
        let mut prev: Option<PlaceholderCell> = None;
        for (col, cell) in line.cells.iter().enumerate() {
            if cell.ch != '\u{10EEEE}' {
                prev = None;
                continue;
            }
            let Some(decoded) = decode_placeholder_cell_in_run(cell, prev.as_ref()) else {
                prev = None;
                continue;
            };
            let key = (decoded.info.image_id, decoded.info.placement_id);
            groups
                .entry(key)
                .or_default()
                .push((abs_row, col, decoded.info));
            origins
                .entry(key)
                .and_modify(|origin| {
                    if (abs_row, col) < *origin {
                        *origin = (abs_row, col);
                    }
                })
                .or_insert((abs_row, col));
            prev = Some(decoded);
        }
    }
    (groups, origins)
}

pub(crate) const MAX_MEASURE_CACHE: usize = 4096;

pub const TITLEBAR_BASE_H: f32 = 34.0;

pub const TOOLBAR_BASE_H: f32 = 40.0;

pub const KEYBAR_BASE_H: f32 = 44.0;

/// Height of the Android bottom navigation dock (Terminal, Display, Hosts,
/// Settings).
pub const DOCK_BASE_H: f32 = 56.0;

/// Height of the Android keybar for `rows` visual rows. One row keeps the
/// historical 44dp height; extra rows add 37dp each so a two-row Termux-style
/// bar does not squeeze terminal content.
pub fn keybar_rows_height(rows: usize, scale: f32) -> f32 {
    let rows = rows.max(1) as f32;
    (KEYBAR_BASE_H * scale) + (rows - 1.0) * 37.0 * scale
}

/// Reserved `(dock_h, keybar_h)` on Android. Desktop has no bottom chrome.
fn mobile_chrome_heights(
    mobile: bool,
    scale: f32,
    settings_open: bool,
    keybar_rows: usize,
    keyboard_visible: bool,
) -> (f32, f32) {
    if !mobile {
        return (0.0, 0.0);
    }
    // The dock yields the bottom edge to the IME so the shortcut keybar and
    // terminal get the available height while typing.
    let dock_h = if keyboard_visible {
        0.0
    } else {
        DOCK_BASE_H * scale
    };
    // The shortcut keybar is hidden while settings are open so the panel
    // owns the body height; the dock stays visible for navigation.
    let keybar_h = if !settings_open && keybar_rows > 0 {
        keybar_rows_height(keybar_rows, scale)
    } else {
        0.0
    };
    (dock_h, keybar_h)
}

/// Heights of the two top bars: the window title bar (same colour as the page)
/// and the slightly lighter toolbar carrying tabs and controls. Android is
/// fullscreen so it keeps only the toolbar row.
pub fn topbar_heights(scale: f32) -> (f32, f32) {
    if cfg!(target_os = "android") {
        (0.0, TOOLBAR_BASE_H * scale)
    } else {
        (TITLEBAR_BASE_H * scale, TOOLBAR_BASE_H * scale)
    }
}

pub(crate) fn titlebar_logo_rect(
    content_x: f32,
    content_w: f32,
    top: f32,
    title_h: f32,
    margin: f32,
    scale: f32,
    rtl: bool,
) -> Rect {
    let min_logo = (22.0 * scale).max(0.0);
    let max_logo = (30.0 * scale).max(min_logo);
    let logo_sz = (title_h - 6.0 * scale).clamp(min_logo, max_logo);
    let x = content_x
        + if rtl {
            content_w - margin - logo_sz
        } else {
            margin
        };
    let y = top + (title_h - logo_sz) * 0.5;
    Rect::new(x, y, logo_sz, logo_sz)
}

#[cfg(test)]
pub(crate) fn panel_and_term_rects(
    width: f32,
    height: f32,
    scale: f32,
    settings_open: bool,
    rtl: bool,
    insets: Insets,
) -> (bool, Option<Rect>, Rect) {
    panel_and_term_rects_rows(width, height, scale, settings_open, rtl, insets, 1, false)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn panel_and_term_rects_rows(
    width: f32,
    height: f32,
    scale: f32,
    settings_open: bool,
    rtl: bool,
    insets: Insets,
    keybar_rows: usize,
    keyboard_visible: bool,
) -> (bool, Option<Rect>, Rect) {
    let (title_h, tool_h) = topbar_heights(scale);
    let topbar_h = title_h + tool_h;
    let mobile = cfg!(target_os = "android");
    let (dock_h, keybar_h) = mobile_chrome_heights(
        mobile,
        scale,
        settings_open,
        keybar_rows,
        keyboard_visible,
    );
    let content_x = insets.left;
    let content_w = (width - insets.left - insets.right).max(1.0);
    // Mobile Settings/Hosts are full pages without the terminal topbar.
    let top = insets.top + if mobile && settings_open { 0.0 } else { topbar_h };
    let body_h = (height - top - keybar_h - dock_h - insets.bottom).max(1.0);
    let settings_w = (340.0 * scale).min(content_w * 0.92);
    let settings_overlay = mobile || content_w < 760.0 * scale;
    let panel = if settings_open {
        if mobile {
            // Full-page settings on Android, above the dock when it is shown.
            Some(Rect::new(content_x, top, content_w, body_h))
        } else {
            let x = content_x + if rtl { 0.0 } else { content_w - settings_w };
            Some(Rect::new(x, top, settings_w, body_h))
        }
    } else {
        None
    };
    let term_w = if settings_open && !settings_overlay {
        content_w - settings_w
    } else {
        content_w
    };
    let term_x = if rtl && settings_open && !settings_overlay {
        content_x + settings_w
    } else {
        content_x
    };
    let term = Rect::new(term_x, top, term_w, body_h);
    (settings_overlay, panel, term)
}

/// Snap the layout font size and cell height to physical pixels so glyphs
/// and cell backgrounds share one crisp grid at every DPI scale.
pub(crate) fn snapped_layout_metrics(font_size: f32, scale: f32, line_height: f32) -> (f32, f32) {
    let font_px = (font_size * scale).round().max(6.0);
    let cell_h = (font_px * line_height).round().max(font_px);
    (font_px, cell_h)
}

/// Snap the measured monospace advance to the same integer pixel advance
/// that hinted shaping uses. `ceil()` would leave a one pixel gap per glyph
/// whenever the fractional advance is below .5 (for example 14px -> 8.4),
/// making ASCII runs drift out of their cells.
pub(crate) fn snapped_cell_width(probe: f32, font_px: f32) -> f32 {
    if probe.is_finite() && probe > 0.0 {
        probe.round().max(1.0)
    } else {
        (font_px * 0.6).round().max(1.0)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn compute_layout(
    renderer: &mut Renderer,
    width: f32,
    height: f32,
    scale: f32,
    config: &Config,
    settings_open: bool,
    rtl: bool,
    insets: Insets,
    keybar_rows: usize,
    keyboard_visible: bool,
) -> Layout {
    let (titlebar_h, toolbar_h) = topbar_heights(scale);
    let topbar_h = titlebar_h + toolbar_h;
    let (font_px, cell_h) = snapped_layout_metrics(config.font_size, scale, config.line_height);
    let probe = renderer.measure_text("M", FontFamily::Mono, font_px);
    let cell_w = snapped_cell_width(probe, font_px);
    let pad = config.padding * scale;
    let mobile = cfg!(target_os = "android");
    let (settings_overlay, panel, term) = panel_and_term_rects_rows(
        width,
        height,
        scale,
        settings_open,
        rtl,
        insets,
        keybar_rows,
        keyboard_visible,
    );
    let (dock_h, keybar_h) = mobile_chrome_heights(
        mobile,
        scale,
        settings_open,
        keybar_rows,
        keyboard_visible,
    );
    let content_x = insets.left;
    let content_w = (width - insets.left - insets.right).max(1.0);
    let dock_y = height - insets.bottom - dock_h;
    Layout {
        scale,
        width,
        height,
        insets,
        topbar_h,
        titlebar_h,
        toolbar_h,
        settings_overlay,
        panel,
        term,
        font_px,
        pad,
        cell_w,
        cell_h,
        rtl,
        corner_radius: 12.0 * scale,
        bg_alpha: 1.0,
        mobile,
        keybar: Rect::new(content_x, dock_y - keybar_h, content_w, keybar_h),
        dock: Rect::new(content_x, dock_y, content_w, dock_h),
    }
}

pub(crate) fn rgb_f32(rgb: [u8; 3]) -> [f32; 3] {
    [
        rgb[0] as f32 / 255.0,
        rgb[1] as f32 / 255.0,
        rgb[2] as f32 / 255.0,
    ]
}

pub fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
    ]
}

pub(crate) fn col(rgb: [u8; 3], alpha: f32) -> [f32; 4] {
    let c = rgb_f32(rgb);
    [c[0], c[1], c[2], alpha]
}

pub(crate) fn selection_colors(theme: &ThemeDef) -> ([u8; 3], [u8; 3]) {
    (
        hex_to_rgb(&theme.selection_background),
        hex_to_rgb(&theme.selection_foreground),
    )
}

/// Logical height of one dropdown menu row before DPI scaling.
pub(crate) const DROPDOWN_ITEM_HEIGHT: f32 = 44.0;
/// Logical inner padding of a dropdown menu before DPI scaling.
pub(crate) const DROPDOWN_MENU_PAD: f32 = 4.0;

/// Place a dropdown menu below its button, flipping above when the body is
/// too short, and clamp its height to the scrollable body rect so long menus
/// scroll instead of clipping unreachable rows.
pub(crate) fn dropdown_menu_rect(button: Rect, item_count: usize, body: Rect, s: f32) -> Rect {
    let pad = DROPDOWN_MENU_PAD * s;
    let item_h = DROPDOWN_ITEM_HEIGHT * s;
    let full_h = item_count as f32 * item_h + pad * 2.0;
    let gap = 4.0 * s;
    let bounds = body.inset(0.0, 4.0 * s);
    let menu_h = full_h.min(bounds.h.max(0.0));
    let below = button.bottom() + gap;
    let above = button.y - gap - full_h;
    let top = if below + full_h <= bounds.bottom() {
        below
    } else if above >= bounds.y {
        above
    } else {
        (bounds.bottom() - full_h).max(bounds.y)
    };
    Rect::new(button.x, top, button.w, menu_h)
}

/// Number of dropdown rows that fit inside `menu` at scale `s`.
pub(crate) fn dropdown_visible_items(menu: Rect, item_count: usize, s: f32) -> usize {
    if item_count == 0 {
        return 0;
    }
    let pad = DROPDOWN_MENU_PAD * s;
    let item_h = DROPDOWN_ITEM_HEIGHT * s;
    if item_h <= 0.0 {
        return item_count;
    }
    let content_h = (menu.h - pad * 2.0).max(0.0);
    ((content_h / item_h).floor() as usize)
        .max(1)
        .min(item_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_dock_yields_to_visible_keyboard_while_keybar_stays() {
        let (dock, keybar) = mobile_chrome_heights(true, 2.0, false, 2, false);
        assert_eq!(dock, DOCK_BASE_H * 2.0);
        assert_eq!(keybar, keybar_rows_height(2, 2.0));

        let (dock, keybar) = mobile_chrome_heights(true, 2.0, false, 2, true);
        assert_eq!(dock, 0.0, "hidden dock must not reserve height above IME");
        assert_eq!(keybar, keybar_rows_height(2, 2.0));

        let (dock, keybar) = mobile_chrome_heights(true, 2.0, true, 2, true);
        assert_eq!((dock, keybar), (0.0, 0.0));
        assert_eq!(mobile_chrome_heights(false, 2.0, false, 2, false), (0.0, 0.0));
    }
}
