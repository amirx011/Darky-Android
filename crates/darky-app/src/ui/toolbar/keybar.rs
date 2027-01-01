use super::*;

impl<'a> FrameBuilder<'a> {
    /// Android bottom accessory bar: configurable rows of keys, sticky
    /// modifiers, clipboard and horizontal scrolling for wide rows.
    pub(crate) fn draw_keybar(&mut self) {
        let s = self.s();
        let bar = self.layout.keybar;
        if bar.h <= 0.0 {
            return;
        }
        let c = self.colors;
        let tool_bg = if c.light {
            mix_rgb(c.bg, [255, 255, 255], 0.35)
        } else {
            mix_rgb(c.bg, [255, 255, 255], 0.06)
        };
        self.quad(bar.x, bar.y, bar.w, bar.h, col(tool_bg, 1.0));
        self.quad(bar.x, bar.y, bar.w, 1.0 * s, c.control_border);

        let msg = self.msg();
        let rdp_active = self
            .panes
            .iter()
            .any(|pane| pane.focused && pane.kind.is_rdp());
        let (page, pages, rows): (u8, usize, Vec<Vec<MobileKey>>) = if rdp_active {
            let rdp_keybar = crate::KeybarLayout::rdp_preset();
            (0, rdp_keybar.page_count(), rdp_keybar.rows_for_page(0).to_vec())
        } else {
            let page = self.keybar.page_index(self.ui.mobile_keybar_page) as u8;
            self.ui.mobile_keybar_page = page;
            (
                page,
                self.keybar.page_count(),
                self.keybar.rows_for_page(page).to_vec(),
            )
        };
        if rows.is_empty() {
            return;
        }
        let margin = 5.0 * s;
        let gap = 3.0 * s;
        let row_h = 34.0 * s;
        let row_gap = 3.0 * s;
        let rows_h = rows.len() as f32 * row_h + rows.len().saturating_sub(1) as f32 * row_gap;
        let top = bar.y + ((bar.h - rows_h) * 0.5).max(0.0);
        let font = 11.0 * s;
        let avail_x = bar.x + margin;
        let avail_w = (bar.w - margin * 2.0).max(1.0);

        struct RowSpec {
            key: MobileKey,
            label: String,
            family: FontFamily,
            width: f32,
        }
        let mut specs: Vec<Vec<RowSpec>> = Vec::with_capacity(rows.len());
        let mut max_scroll = 0.0_f32;
        for row in &rows {
            let mut out = Vec::with_capacity(row.len());
            let mut content = gap * row.len().saturating_sub(1) as f32;
            for &key in row {
                let label = match key {
                    MobileKey::Copy => msg.copy_action.to_string(),
                    MobileKey::Paste => msg.paste_action.to_string(),
                    MobileKey::Hints => msg.key_hints.to_string(),
                    MobileKey::Zoom => msg.key_zoom.to_string(),
                    MobileKey::Broadcast => msg.key_broadcast.to_string(),
                    MobileKey::ReadOnly => msg.key_read_only.to_string(),
                    _ => crate::mobile_key_label(key),
                };
                let family = match key {
                    MobileKey::Left
                    | MobileKey::Up
                    | MobileKey::Down
                    | MobileKey::Right
                    | MobileKey::Pipe
                    | MobileKey::Slash
                    | MobileKey::Tilde
                    | MobileKey::Minus
                    | MobileKey::Backslash
                    | MobileKey::BraceOpen
                    | MobileKey::BraceClose
                    | MobileKey::Colon
                    | MobileKey::Char(_) => FontFamily::Mono,
                    _ => FontFamily::Ui,
                };
                let natural =
                    (self.measure_w(&label, family, font) + 14.0 * s).clamp(30.0 * s, 112.0 * s);
                content += natural;
                out.push(RowSpec {
                    key,
                    label,
                    family,
                    width: natural,
                });
            }
            let overflow = (content - avail_w).max(0.0);
            max_scroll = max_scroll.max(overflow);
            if overflow <= 0.0 && !out.is_empty() {
                // Even columns keep key sizes consistent and align rows with
                // the same key count instead of stretching labels differently.
                let key_w = ((avail_w - gap * out.len().saturating_sub(1) as f32)
                    / out.len() as f32)
                    .max(1.0);
                for spec in &mut out {
                    spec.width = key_w;
                }
            }
            specs.push(out);
        }
        self.ui.keybar_max_scroll = max_scroll;
        self.ui.keybar_scroll = self.ui.keybar_scroll.clamp(0.0, max_scroll);
        if max_scroll <= 0.0 {
            self.ui.keybar_scroll = 0.0;
        }
        let scroll = self.ui.keybar_scroll;

        for (row_index, row) in specs.into_iter().enumerate() {
            let row_y = top + row_index as f32 * (row_h + row_gap);
            let clip = Rect::new(avail_x, row_y, avail_w, row_h);
            let mut x = avail_x - scroll;
            for spec in row {
                let rect = Rect::new(x, row_y, spec.width, row_h);
                x += spec.width + gap;
                if rect.right() <= clip.x || rect.x >= clip.right() {
                    continue;
                }
                let active = match spec.key {
                    MobileKey::Ctrl => self.ui.mobile_ctrl,
                    MobileKey::Alt => self.ui.mobile_alt,
                    MobileKey::Shift => self.ui.mobile_shift,
                    MobileKey::Super => self.ui.mobile_super,
                    MobileKey::Keyboard => self.ui.mobile_keyboard,
                    MobileKey::Zoom => self.overlays.zoomed,
                    MobileKey::Broadcast => self.overlays.broadcast,
                    MobileKey::ReadOnly => {
                        self.tabs.get(self.active).is_some_and(|tab| tab.read_only)
                    }
                    MobileKey::Hints => self.overlays.hints.is_some(),
                    _ => false,
                };
                let sticky = match spec.key {
                    MobileKey::Ctrl => self.ui.mobile_ctrl_sticky,
                    MobileKey::Alt => self.ui.mobile_alt_sticky,
                    MobileKey::Shift => self.ui.mobile_shift_sticky,
                    _ => false,
                };
                let hovered = self
                    .ui
                    .hover
                    .is_some_and(|(hx, hy)| rect.contains(hx, hy) && clip.contains(hx, hy));
                let fill = if active {
                    self.colors.accent_bg
                } else if hovered {
                    self.colors.control_bg_hover
                } else {
                    self.colors.control_bg
                };
                self.rounded(rect.x, rect.y, rect.w, rect.h, 7.0 * s, fill);
                if sticky {
                    self.quad(
                        rect.x + 4.0 * s,
                        rect.bottom() - 3.0 * s,
                        rect.w - 8.0 * s,
                        1.5 * s,
                        col(c.accent, 1.0),
                    );
                }
                let text_color = if active {
                    col(c.accent, 1.0)
                } else {
                    col(c.fg, 0.92)
                };
                let max_text_w = (rect.w - 4.0 * s).max(1.0);
                let mut label_font = font;
                let mut tw = self.measure_w(&spec.label, spec.family, label_font);
                while tw > max_text_w && label_font > 7.0 * s {
                    label_font = (label_font - 0.5 * s).max(7.0 * s);
                    tw = self.measure_w(&spec.label, spec.family, label_font);
                }
                let line_h = label_font * 1.35;
                self.text(
                    rect.x + (rect.w - tw) * 0.5,
                    rect.y + (rect.h - line_h) * 0.5,
                    label_font,
                    text_color,
                    spec.family,
                    &spec.label,
                    active,
                    Some(clip.tuple()),
                );
                self.register(rect, HitAction::MobileKey(spec.key), Some(clip));
            }
        }
        // Page dots sit in the reserved bottom margin of the keybar so users
        // can tell when horizontal swipes switch between configured pages.
        if pages > 1 {
            let dot_gap = 8.0 * s;
            let total = (pages.saturating_sub(1)) as f32 * dot_gap;
            let start_x = bar.center_x() - total * 0.5;
            let cy = bar.bottom() - 2.8 * s;
            for index in 0..pages {
                let active = index == page as usize;
                let radius = if active { 1.7 * s } else { 1.2 * s };
                let cx = start_x + index as f32 * dot_gap;
                let color = if active {
                    col(c.accent, 0.95)
                } else {
                    col(c.fg, 0.32)
                };
                self.rounded(
                    cx - radius,
                    cy - radius,
                    radius * 2.0,
                    radius * 2.0,
                    radius,
                    color,
                );
            }
        }
    }

    /// Compact collapsible floating bar anchored inside the focused display
    /// pane on mobile. Chips are packed into measured flow rows so narrow
    /// panes wrap instead of clipping controls.
    pub(crate) fn draw_display_bar(&mut self) {
        if !self.layout.mobile
            || self.ui.settings_open
            || (self.layout.settings_overlay && self.layout.panel.is_some())
            || self.overlays.search.is_some()
            || self.overlays.hints.is_some()
            || self.overlays.palette.is_some()
            || self.overlays.list.is_some()
            || self.overlays.paste_confirm
            || self.overlays.clipboard_read_confirm
            || self.overlays.zmodem_confirm.is_some()
            || self.overlays.rdp_tofu.is_some()
            || self.overlays.rdp_credential.is_some()
            || self.ui.tab_list_open
        {
            return;
        }
        let Some(pane) = self
            .panes
            .iter()
            .find(|pane| pane.focused && pane.kind.is_display())
            .copied()
        else {
            return;
        };
        let Some(display) = pane.display else {
            return;
        };
        let rect = pane.rect;
        if rect.w < 40.0 || rect.h < 40.0 {
            return;
        }
        let s = self.s();
        let msg = self.msg();
        let margin = 8.0 * s;
        let chip_h = 32.0 * s;
        let font = 11.5 * s;
        let pad_x = 10.0 * s;
        let gap = 6.0 * s;
        let bar_pad = 6.0 * s;
        let max_bar_w = (rect.w - margin * 2.0).clamp(40.0 * s, 520.0 * s);

        if display.bar_collapsed {
            let label = msg.display_bar_show;
            let tw = self.measure_w(label, FontFamily::Ui, font);
            let chip_w = (tw + pad_x * 2.0).min(max_bar_w);
            let chip = Rect::new(
                rect.center_x() - chip_w * 0.5,
                (rect.bottom() - margin - chip_h).max(rect.y + margin),
                chip_w,
                chip_h,
            );
            let hover = self.hovered(&chip);
            self.bordered(
                chip.x,
                chip.y,
                chip.w,
                chip.h,
                16.0 * s,
                col(
                    self.colors.panel_bg,
                    if hover { 0.98 } else { 0.9 },
                ),
                1.0 * s,
                col(self.colors.accent, 0.55),
            );
            let shown = self.elide(
                label,
                FontFamily::Ui,
                font,
                (chip_w - pad_x * 2.0 + 0.5 * s).max(0.0),
            );
            self.text_aligned(
                chip,
                &shown,
                font,
                col(self.colors.accent, 1.0),
                FontFamily::Ui,
                true,
                Align::Center,
                Some(rect.tuple()),
            );
            self.register(chip, HitAction::DisplayBarCollapse, Some(rect));
            return;
        }

        struct Chip {
            label: &'static str,
            width: f32,
            action: HitAction,
            active: bool,
        }
        let mode_label = if display.trackpad {
            msg.display_trackpad
        } else {
            msg.display_touch
        };
        let specs: [(&'static str, HitAction, bool); 7] = [
            (msg.display_bar_hide, HitAction::DisplayBarCollapse, false),
            (mode_label, HitAction::DisplayModeToggle, display.trackpad),
            (
                msg.display_keyboard,
                HitAction::DisplayKeyboardToggle,
                self.ui.mobile_keyboard,
            ),
            (
                msg.display_keybar,
                HitAction::DisplayKeybarToggle,
                !self.ui.keybar_hidden,
            ),
            (msg.display_right_click, HitAction::DisplayRightClick, false),
            (
                msg.display_zoom_reset,
                HitAction::DisplayZoomReset,
                !display.viewport.is_default(),
            ),
            (msg.display_close, HitAction::DisplayClose, false),
        ];
        let inner_w = (max_bar_w - bar_pad * 2.0).max(10.0);
        let mut rows: Vec<Vec<Chip>> = Vec::new();
        let mut row: Vec<Chip> = Vec::new();
        let mut row_w = 0.0_f32;
        let mut widest = 0.0_f32;
        for (label, action, active) in specs {
            let natural = self.measure_w(label, FontFamily::Ui, font) + pad_x * 2.0;
            let width = natural.min(inner_w);
            let needed = if row.is_empty() {
                width
            } else {
                row_w + gap + width
            };
            if !row.is_empty() && needed > inner_w {
                widest = widest.max(row_w);
                rows.push(std::mem::take(&mut row));
                row_w = 0.0;
            }
            if row.is_empty() {
                row_w = width;
            } else {
                row_w += gap + width;
            }
            row.push(Chip {
                label,
                width,
                action,
                active,
            });
        }
        if !row.is_empty() {
            widest = widest.max(row_w);
            rows.push(row);
        }
        if rows.is_empty() {
            return;
        }
        let rows_h = rows.len() as f32 * chip_h + rows.len().saturating_sub(1) as f32 * gap;
        let bar_w = (widest + bar_pad * 2.0).clamp(20.0 * s, max_bar_w);
        let bar_h = rows_h + bar_pad * 2.0;
        let bar = Rect::new(
            rect.center_x() - bar_w * 0.5,
            (rect.bottom() - margin - bar_h).max(rect.y + margin),
            bar_w,
            bar_h,
        );
        self.bordered(
            bar.x,
            bar.y,
            bar.w,
            bar.h,
            12.0 * s,
            col(self.colors.panel_bg, 0.94),
            1.0 * s,
            self.colors.border,
        );
        let clip = Some(rect);
        let mut cy = bar.y + bar_pad;
        for chips in rows {
            let mut cx = bar.x + bar_pad;
            for chip in chips {
                let chip_rect = Rect::new(cx, cy, chip.width, chip_h);
                cx += chip.width + gap;
                let hover = self.hovered(&chip_rect);
                let fill = if chip.active {
                    self.colors.accent_bg
                } else if hover {
                    self.colors.control_bg_hover
                } else {
                    self.colors.control_bg
                };
                self.rounded(
                    chip_rect.x,
                    chip_rect.y,
                    chip_rect.w,
                    chip_rect.h,
                    9.0 * s,
                    fill,
                );
                let color = if chip.active {
                    col(self.colors.accent, 1.0)
                } else {
                    col(self.colors.fg, 0.92)
                };
                let shown = self.elide(chip.label, FontFamily::Ui, font, chip_rect.w - 4.0 * s);
                self.text_aligned(
                    chip_rect,
                    &shown,
                    font,
                    color,
                    FontFamily::Ui,
                    chip.active,
                    Align::Center,
                    Some(bar.tuple()),
                );
                self.register(chip_rect, chip.action, clip);
            }
            cy += chip_h + gap;
        }
    }

    /// Mobile scrollback affordances: a thin edge thumb whenever history is
    /// available and a floating "Jump to bottom" pill while scrolled back.
    pub(crate) fn draw_scrollback_indicators(&mut self) {
        let s = self.s();
        if !self.layout.mobile
            || self.ui.settings_open
            || (self.layout.settings_overlay && self.layout.panel.is_some())
            || self.overlays.search.is_some()
            || self.overlays.hints.is_some()
            || self.overlays.palette.is_some()
            || self.overlays.list.is_some()
            || self.overlays.paste_confirm
            || self.overlays.clipboard_read_confirm
            || self.overlays.zmodem_confirm.is_some()
            || self.overlays.rdp_tofu.is_some()
            || self.overlays.rdp_credential.is_some()
            || self.ui.tab_list_open
        {
            return;
        }
        let panes = self.panes;
        let msg = self.msg();
        for pane in panes.iter().filter(|pane| pane.focused && !pane.kind.is_display()) {
            let rect = pane.rect;
            let term = pane.term;
            let max_scroll = term.max_scroll_offset();
            if max_scroll == 0 || rect.w <= 0.0 || rect.h <= 0.0 {
                continue;
            }
            let track_w = (3.0 * s).max(1.0);
            let track_h = (rect.h - 16.0 * s).max(1.0);
            let track = if self.layout.rtl {
                Rect::new(rect.x + 2.0 * s, rect.y + 8.0 * s, track_w, track_h)
            } else {
                Rect::new(
                    rect.right() - 2.0 * s - track_w,
                    rect.y + 8.0 * s,
                    track_w,
                    track_h,
                )
            };
            self.rounded(
                track.x,
                track.y,
                track.w,
                track.h,
                track_w * 0.5,
                col(self.colors.fg, 0.10),
            );
            if let Some(thumb) =
                super::terminal_view::scrollbar_thumb_rect(
                    track,
                    term.scroll_offset,
                    max_scroll,
                    term.rows,
                    24.0 * s,
                )
            {
                self.rounded(
                    thumb.x,
                    thumb.y,
                    thumb.w,
                    thumb.h,
                    thumb.w * 0.5,
                    col(self.colors.fg, 0.42),
                );
            }
            if term.scroll_offset > 0 {
                let font = 11.5 * s;
                let label = msg.jump_to_bottom;
                let tw = self.measure_w(label, FontFamily::Ui, font);
                let pill_h = 32.0 * s;
                let pill_w = (tw + 26.0 * s).min((rect.w - 16.0 * s).max(40.0 * s));
                let min_x = rect.x + 8.0 * s;
                let px = (rect.center_x() - pill_w * 0.5)
                    .clamp(min_x, (rect.right() - 8.0 * s - pill_w).max(min_x));
                let py = (rect.bottom() - pill_h - 12.0 * s).max(rect.y + 8.0 * s);
                let pill = Rect::new(px, py, pill_w, pill_h);
                let hover = self.hovered(&pill);
                self.bordered(
                    pill.x,
                    pill.y,
                    pill.w,
                    pill.h,
                    pill_h * 0.5,
                    col(self.colors.panel_bg, 0.96),
                    1.0 * s,
                    col(self.colors.accent, if hover { 0.85 } else { 0.55 }),
                );
                self.text_aligned(
                    pill,
                    label,
                    font,
                    col(self.colors.accent, 1.0),
                    FontFamily::Ui,
                    true,
                    Align::Center,
                    Some(rect.tuple()),
                );
                self.register(pill, HitAction::ScrollToBottom, Some(rect));
            }
        }
    }

    pub(crate) fn draw_pane_chromes(&mut self) {
        let s = self.s();
        let panes = self.panes;
        let msg = self.msg();
        let amber = col([245, 158, 11], 1.0);
        for pane in panes.iter().filter(|pane| !pane.kind.is_display()) {
            let r = pane.rect;
            if pane.broadcast {
                let t = (2.0 * s).max(1.0);
                self.quad(r.x, r.y, r.w, t, amber);
                self.quad(r.x, r.bottom() - t, r.w, t, amber);
                self.quad(r.x, r.y, t, r.h, amber);
                self.quad(r.right() - t, r.y, t, r.h, amber);
            }
            if pane.flow_paused {
                let bar_h = 26.0 * s;
                let bar_w = (r.w - 16.0 * s).max(40.0 * s);
                let bx = r.x + 8.0 * s;
                let by = r.y + 8.0 * s;
                let border = col([245, 158, 11], 0.85);
                self.bordered(
                    bx,
                    by,
                    bar_w,
                    bar_h,
                    7.0 * s,
                    col(self.colors.panel_bg, 0.96),
                    1.0 * s,
                    border,
                );
                let font = 11.5 * s;
                let clip = Some((bx + 8.0 * s, by, bx + bar_w - 8.0 * s, by + bar_h));
                self.text(
                    bx + 8.0 * s,
                    by + (bar_h - font * 1.35) * 0.5,
                    font,
                    col([245, 158, 11], 1.0),
                    FontFamily::Ui,
                    msg.flow_paused_banner,
                    false,
                    clip,
                );
                self.register(
                    Rect::new(bx, by, bar_w, bar_h),
                    HitAction::FlowResume(pane.tab_id),
                    None,
                );
            }
        }
    }

    pub(crate) fn draw_split_handles(&mut self) {
        let handles = self.overlays.split_handles.to_vec();
        for handle in handles {
            let thickness = (2.0 * self.s()).max(1.0);
            let (x, y, w, h) = if handle.columns {
                (
                    handle.rect.x - thickness,
                    handle.rect.y,
                    thickness * 2.0,
                    handle.rect.h,
                )
            } else {
                (
                    handle.rect.x,
                    handle.rect.y - thickness,
                    handle.rect.w,
                    thickness * 2.0,
                )
            };
            self.quad(x, y, w, h, self.colors.border);
        }
    }
}
