use super::*;

impl<'a> FrameBuilder<'a> {
    pub(crate) fn draw_topbar(&mut self) {
        let s = self.s();
        let mobile = self.layout.mobile;
        let focused_display = self
            .panes
            .iter()
            .any(|pane| pane.focused && pane.kind.is_display());
        let page_open =
            self.layout.panel.is_some() || self.ui.settings_open || self.ui.hosts_open;
        // Mobile pages (Settings, Hosts) and Display own the full viewport
        // below the status bar; the terminal tab strip belongs to terminals.
        if mobile && (page_open || focused_display) {
            self.ui.topbar_rect = None;
            return;
        }
        let ox = self.layout.content_x();
        let w = self.layout.content_w();
        let title_h = self.layout.titlebar_h;
        let top = self.layout.insets.top;
        let tool_y = top + title_h;
        let tool_h = self.layout.toolbar_h;
        let h = self.layout.topbar_h;
        let c = self.colors;
        let rtl = self.layout.rtl;

        self.ui.topbar_rect = Some(Rect::new(ox, top, w, h));
        // First bar: the window title bar shares the terminal page colour.
        if !mobile {
            self.quad(ox, top, w, title_h, col(c.bg, self.layout.bg_alpha));
        }
        // Second bar shares the terminal background; tonal separation only.
        self.quad(ox, tool_y, w, tool_h, col(c.bg, self.layout.bg_alpha));

        let margin = if mobile { 4.0 * s } else { 10.0 * s };

        // ── Title bar: icon mark + window controls ──────
        if !mobile {
            let logo = titlebar_logo_rect(ox, w, top, title_h, margin, s, rtl);
            self.scene.images.push(ImageDraw {
                image_id: LOGO_SMALL_ID as u64,
                x: logo.x,
                y: logo.y,
                w: logo.w,
                h: logo.h,
                uv: [0.0, 0.0, 1.0, 1.0],
                alpha: 1.0,
                clip: [0.0, 0.0, self.layout.width, self.layout.height],
            });

            // Window controls match the desktop: KDE decorations paint their
            // own Breeze/Vinyl vector buttons (Aurorae assets load as images),
            // while GTK/GNOME desktops use the active icon theme. The 20-unit
            // button, 4-unit gap and 4-unit edge margin match the Breeze/Vinyl
            // titlebar metrics; hover paints the themed circle (red for close)
            // and swaps in the knocked-out glyph.
            let ctrl_sz = 20.0 * s;
            let ctrl_gap = 4.0 * s;
            let controls_w = ctrl_sz * 3.0 + ctrl_gap * 2.0;
            let controls_x = ox
                + if rtl {
                    4.0 * s
                } else {
                    w - 4.0 * s - controls_w
                };
            let ctrl_y = top + (title_h - ctrl_sz) * 0.5;
            let unit = ctrl_sz / 20.0;
            let stroke = 1.01 * unit;
            let maximized = self.ui.maximized;
            let icon_flags = self.ui.window_icons;
            let msg = self.msg();
            let actions = [HitAction::WinMin, HitAction::WinMax, HitAction::WinClose];
            for (i, action) in actions.iter().enumerate() {
                let bx = controls_x + i as f32 * (ctrl_sz + ctrl_gap);
                let rect = Rect::new(bx, ctrl_y, ctrl_sz, ctrl_sz);
                let is_close = i == 2;
                let hovered = self.hovered(&rect);
                let label = match i {
                    0 => msg.minimize,
                    1 if maximized => msg.restore,
                    1 => msg.maximize,
                    _ => msg.close,
                };
                if hovered {
                    self.tooltip_under(rect, label);
                }
                let (img_id, hover_id, has_icon) = match (i, maximized) {
                    (0, _) => (
                        WIN_MIN_ID,
                        WIN_MIN_HOVER_ID,
                        icon_flags & ICON_FLAG_MIN != 0,
                    ),
                    (1, true) => (
                        WIN_RESTORE_ID,
                        WIN_RESTORE_HOVER_ID,
                        icon_flags & ICON_FLAG_RESTORE != 0,
                    ),
                    (1, false) => (
                        WIN_MAX_ID,
                        WIN_MAX_HOVER_ID,
                        icon_flags & ICON_FLAG_MAX != 0,
                    ),
                    _ => (
                        WIN_CLOSE_ID,
                        WIN_CLOSE_HOVER_ID,
                        icon_flags & ICON_FLAG_CLOSE != 0,
                    ),
                };
                let (glyph, fill) = if hovered {
                    let fill = if is_close {
                        [218.0 / 255.0, 68.0 / 255.0, 83.0 / 255.0, 1.0]
                    } else {
                        col(self.colors.fg, 1.0)
                    };
                    (col(self.colors.bg, 1.0), Some(fill))
                } else {
                    (col(self.colors.fg, 0.9), None)
                };
                let cx = rect.center_x();
                let cy = rect.center_y();
                let radius = 9.0 * unit;
                if let Some(fill) = fill {
                    self.rounded(
                        cx - radius,
                        cy - radius,
                        radius * 2.0,
                        radius * 2.0,
                        radius,
                        fill,
                    );
                }
                if has_icon {
                    self.scene.images.push(ImageDraw {
                        image_id: if hovered { hover_id } else { img_id } as u64,
                        x: rect.x,
                        y: rect.y,
                        w: rect.w,
                        h: rect.h,
                        uv: [0.0, 0.0, 1.0, 1.0],
                        alpha: 1.0,
                        clip: [0.0, 0.0, self.layout.width, self.layout.height],
                    });
                } else {
                    // Breeze's 0..18 symbol coordinates map onto the centre.
                    let pt = |px: f32, py: f32| (cx + (px - 9.0) * unit, cy + (py - 9.0) * unit);
                    let mut seg = |a: (f32, f32), b: (f32, f32)| {
                        let (x1, y1) = pt(a.0, a.1);
                        let (x2, y2) = pt(b.0, b.1);
                        self.line(x1, y1, x2, y2, stroke, glyph);
                    };
                    match i {
                        0 => {
                            seg((4.0, 7.0), (9.0, 12.0));
                            seg((9.0, 12.0), (14.0, 7.0));
                        }
                        1 if maximized => {
                            for (a, b) in [
                                ((4.0, 9.0), (9.0, 4.0)),
                                ((9.0, 4.0), (14.0, 9.0)),
                                ((14.0, 9.0), (9.0, 14.0)),
                                ((9.0, 14.0), (4.0, 9.0)),
                            ] {
                                seg(a, b);
                            }
                        }
                        1 => {
                            seg((4.0, 11.0), (9.0, 6.0));
                            seg((9.0, 6.0), (14.0, 11.0));
                        }
                        _ => {
                            seg((5.0, 5.0), (13.0, 13.0));
                            seg((13.0, 5.0), (5.0, 13.0));
                        }
                    }
                }
                self.register(rect, action.clone(), None);
            }
        }

        // ── Toolbar: settings, new tab and tabs ─────
        let icon_btn = (tool_h - 6.0 * s).clamp(22.0 * s, 30.0 * s);
        // Touch users get a 44dp hit slot while desktop keeps the compact
        // visual button. Tabs reserve the full slot so nothing overlaps.
        let hit_btn = if mobile {
            (icon_btn + 10.0 * s).max(44.0 * s)
        } else {
            icon_btn
        };
        let icon_gap = if mobile { 0.0 } else { 4.0 * s };
        // Keep the touch target in bounds while optically centring all four
        // glyphs on the toolbar/tab midline. Mobile uses a slightly smaller
        // visual pill inside the 44dp hit slot so the row feels compact.
        let btn_y = (tool_y + (tool_h - hit_btn) * 0.5).max(tool_y);
        let icon_cy = tool_y + tool_h * 0.5;
        let visual_btn = if mobile { 40.0 * s } else { hit_btn };
        let visual_rect = |rect: Rect| {
            Rect::new(
                rect.center_x() - visual_btn * 0.5,
                icon_cy - visual_btn * 0.5,
                visual_btn,
                visual_btn,
            )
        };

        // Settings toggle. Mobile already exposes Settings in the bottom
        // dock, so the toolbar keeps only tab/search/palette controls there.
        let settings_x = if mobile {
            ox + if rtl { margin } else { w - margin - hit_btn }
        } else {
            let settings_x = ox + if rtl { margin } else { w - margin - hit_btn };
            let settings_rect = Rect::new(settings_x, btn_y, hit_btn, hit_btn);
            let settings_hover = self.hovered(&settings_rect);
            let settings_bg = visual_rect(settings_rect);
            if self.ui.settings_open {
                self.rounded(
                    settings_bg.x,
                    settings_bg.y,
                    settings_bg.w,
                    settings_bg.h,
                    8.0 * s,
                    self.colors.accent_bg,
                );
            } else if settings_hover {
                self.rounded(
                    settings_bg.x,
                    settings_bg.y,
                    settings_bg.w,
                    settings_bg.h,
                    8.0 * s,
                    self.colors.control_bg_hover,
                );
            }
            let icon_color = if self.ui.settings_open {
                col(self.colors.accent, 1.0)
            } else if settings_hover {
                col(self.colors.fg, 1.0)
            } else {
                self.colors.muted
            };
            // Sliders icon: three lines with knobs.
            let cx = settings_rect.center_x();
            let cy = icon_cy;
            let line_w = 12.0 * s;
            let knobs = [-2.8f32, 1.8, -1.0];
            for (i, k) in knobs.iter().enumerate() {
                let ly = cy - 4.2 * s + i as f32 * 4.2 * s;
                self.rounded(
                    cx - line_w * 0.5,
                    ly - 0.7 * s,
                    line_w,
                    1.4 * s,
                    0.7 * s,
                    icon_color,
                );
                let kx = cx + *k * s;
                self.rounded(
                    kx - 1.8 * s,
                    ly - 1.8 * s,
                    3.6 * s,
                    3.6 * s,
                    1.8 * s,
                    icon_color,
                );
            }
            if settings_hover {
                let label = self.msg().settings;
                self.tooltip_under(settings_rect, label);
            }
            self.register(settings_rect, HitAction::SettingsToggle, None);
            settings_x
        };

        // New tab button.
        let new_x = if mobile {
            settings_x
        } else if rtl {
            settings_x + hit_btn + icon_gap
        } else {
            settings_x - icon_gap - hit_btn
        };
        let new_rect = Rect::new(new_x, btn_y, hit_btn, hit_btn);
        let new_hover = self.hovered(&new_rect);
        if new_hover {
            let bg = visual_rect(new_rect);
            self.rounded(
                bg.x,
                bg.y,
                bg.w,
                bg.h,
                8.0 * s,
                self.colors.control_bg_hover,
            );
        }
        let plus_color = if new_hover {
            col(self.colors.fg, 1.0)
        } else {
            self.colors.muted
        };
        let pcx = new_rect.center_x();
        let pcy = icon_cy;
        self.rounded(
            pcx - 5.5 * s,
            pcy - 0.85 * s,
            11.0 * s,
            1.7 * s,
            0.85 * s,
            plus_color,
        );
        self.rounded(
            pcx - 0.85 * s,
            pcy - 5.5 * s,
            1.7 * s,
            11.0 * s,
            0.85 * s,
            plus_color,
        );
        if new_hover {
            let label = self.msg().new_tab;
            self.tooltip_under(new_rect, label);
        }
        self.register(new_rect, HitAction::NewTab, None);

        // Android has no hardware shortcuts, so give touch users direct access
        // to scrollback search and the command palette in the toolbar.
        let mut last_icon_x = new_x;
        if mobile {
            let btn_gap = icon_gap;
            let search_x = if rtl {
                last_icon_x + hit_btn + btn_gap
            } else {
                last_icon_x - btn_gap - hit_btn
            };
            let search_rect = Rect::new(search_x, btn_y, hit_btn, hit_btn);
            let search_hover = self.hovered(&search_rect);
            let search_bg = visual_rect(search_rect);
            if self.overlays.search.is_some() {
                self.rounded(
                    search_bg.x,
                    search_bg.y,
                    search_bg.w,
                    search_bg.h,
                    8.0 * s,
                    self.colors.accent_bg,
                );
            } else if search_hover {
                self.rounded(
                    search_bg.x,
                    search_bg.y,
                    search_bg.w,
                    search_bg.h,
                    8.0 * s,
                    self.colors.control_bg_hover,
                );
            }
            let color = if self.overlays.search.is_some() {
                col(self.colors.accent, 1.0)
            } else if search_hover {
                col(self.colors.fg, 1.0)
            } else {
                self.colors.muted
            };
            let cx = search_rect.center_x() - 1.7 * s;
            let cy = icon_cy - 2.0 * s;
            let radius = 4.2 * s;
            let stroke = 2.0 * s;
            self.bordered(
                cx - radius,
                cy - radius,
                radius * 2.0,
                radius * 2.0,
                radius,
                [0.0, 0.0, 0.0, 0.0],
                stroke,
                color,
            );
            // Small glint inside the lens for a bolder, rounded magnifier.
            self.line(
                cx - radius * 0.42,
                cy - radius * 0.05,
                cx - radius * 0.05,
                cy - radius * 0.42,
                1.5 * s,
                color,
            );
            self.line(
                cx + radius * 0.74,
                cy + radius * 0.74,
                cx + radius * 1.62 + 1.0 * s,
                cy + radius * 1.62 + 1.0 * s,
                2.4 * s,
                color,
            );
            self.register(search_rect, HitAction::SearchToggle, None);
            last_icon_x = search_x;

            let palette_x = if rtl {
                last_icon_x + hit_btn + btn_gap
            } else {
                last_icon_x - btn_gap - hit_btn
            };
            let palette_rect = Rect::new(palette_x, btn_y, hit_btn, hit_btn);
            let palette_hover = self.hovered(&palette_rect);
            let palette_bg = visual_rect(palette_rect);
            if self.overlays.palette.is_some() {
                self.rounded(
                    palette_bg.x,
                    palette_bg.y,
                    palette_bg.w,
                    palette_bg.h,
                    8.0 * s,
                    self.colors.accent_bg,
                );
            } else if palette_hover {
                self.rounded(
                    palette_bg.x,
                    palette_bg.y,
                    palette_bg.w,
                    palette_bg.h,
                    8.0 * s,
                    self.colors.control_bg_hover,
                );
            }
            let color = if self.overlays.palette.is_some() {
                col(self.colors.accent, 1.0)
            } else if palette_hover {
                col(self.colors.fg, 1.0)
            } else {
                self.colors.muted
            };
            let lw = 12.0 * s;
            let lx = palette_rect.center_x() - lw * 0.5;
            for i in 0..3 {
                let ly = icon_cy - 4.4 * s + i as f32 * 4.4 * s;
                self.rounded(lx, ly - 0.9 * s, lw, 1.8 * s, 0.9 * s, color);
            }
            self.register(palette_rect, HitAction::PaletteToggle, None);
            last_icon_x = palette_x;
        }

        // Broadcast / zoom status pills sit beside the tab strip and shrink
        // the strip so long tab titles do not collide with them.
        let tabs_icon_gap = if mobile { 3.0 * s } else { 8.0 * s };
        let mut tabs_left = if rtl {
            last_icon_x + hit_btn + tabs_icon_gap
        } else {
            ox + margin
        };
        let mut tabs_right = if rtl {
            ox + w - margin
        } else {
            last_icon_x - tabs_icon_gap
        };
        {
            let mut pills: Vec<(String, [u8; 3], HitAction)> = Vec::new();
            if self.overlays.broadcast {
                pills.push((
                    self.msg().broadcast_label.to_string(),
                    [245, 158, 11],
                    HitAction::BroadcastToggle,
                ));
            }
            if self.overlays.zoomed {
                pills.push((
                    self.msg().zoom_label.to_string(),
                    self.colors.accent,
                    HitAction::ZoomToggle,
                ));
            }
            let pill_h = 28.0 * s;
            let pill_y = tool_y + (tool_h - pill_h) * 0.5;
            let pill_font = 11.0 * s;
            let pill_gap = 6.0 * s;
            let pill_pad = 12.0 * s;
            let min_tabs_w = 72.0 * s;
            for (label, rgb, action) in pills {
                let total_w = (tabs_right - tabs_left).max(0.0);
                let usable = (total_w - min_tabs_w - pill_gap).max(0.0);
                if usable < 20.0 * s {
                    break;
                }
                let natural_tw = self.measure_w(&label, FontFamily::Ui, pill_font);
                let natural_pw = natural_tw + pill_pad * 2.0;
                let pw = natural_pw.min(usable);
                let shown = if natural_pw > pw {
                    self.elide(
                        &label,
                        FontFamily::Ui,
                        pill_font,
                        (pw - pill_pad * 2.0).max(1.0),
                    )
                } else {
                    label.clone()
                };
                let px = if rtl {
                    (tabs_right - pw).max(tabs_left)
                } else {
                    tabs_left.min((tabs_right - pw).max(tabs_left))
                };
                let pill_clip = (
                    tabs_left,
                    pill_y,
                    tabs_right.max(tabs_left),
                    pill_y + pill_h,
                );
                self.bordered(
                    px,
                    pill_y,
                    pw,
                    pill_h,
                    9.0 * s,
                    col(rgb, 0.18),
                    1.0 * s,
                    col(rgb, 0.85),
                );
                let text_rect = Rect::new(
                    px + pill_pad,
                    pill_y,
                    (pw - pill_pad * 2.0).max(1.0),
                    pill_h,
                );
                self.text_aligned(
                    text_rect,
                    &shown,
                    pill_font,
                    col(rgb, 1.0),
                    FontFamily::Ui,
                    true,
                    if rtl { Align::End } else { Align::Start },
                    Some(pill_clip),
                );
                self.register(Rect::new(px, pill_y, pw, pill_h), action, None);
                if rtl {
                    tabs_right = (tabs_right - pw - pill_gap).max(tabs_left + min_tabs_w);
                } else {
                    tabs_left =
                        (tabs_left + pw + pill_gap).min((tabs_right - min_tabs_w).max(tabs_left));
                }
            }
        }
        let tabs_region = Rect::new(tabs_left, tool_y, (tabs_right - tabs_left).max(0.0), tool_h);
        self.draw_tabs(tabs_region);
    }

    pub(crate) fn tooltip_under(&mut self, anchor: Rect, label: &str) {
        self.ui.tooltip_above = false;
        self.show_tooltip(anchor, label);
    }

    pub(crate) fn show_tooltip(&mut self, anchor: Rect, label: &str) {
        let s = self.s();
        let size = 11.0 * s;
        let max_w = 420.0 * s;
        let w = self.measure_w(label, FontFamily::Ui, size);
        let shown = if w > max_w {
            crate::ui::fit_input_tail(label, max_w, |candidate| {
                self.measure_w(candidate, FontFamily::Ui, size)
            })
        } else {
            label.to_string()
        };
        let lw = self.measure_w(&shown, FontFamily::Ui, size);
        let tip_w = lw + 18.0 * s;
        let tip_h = 24.0 * s;
        let tip_x = (anchor.x + anchor.w * 0.5 - tip_w * 0.5)
            .clamp(6.0 * s, (self.layout.width - 6.0 * s - tip_w).max(6.0 * s));
        let tip_y = if self.ui.tooltip_above {
            (anchor.y - tip_h - 6.0 * s).max(6.0 * s)
        } else {
            anchor.bottom() + 6.0 * s
        };
        let tip = Rect::new(tip_x, tip_y, tip_w, tip_h);
        self.ui.tooltip_rect = Some(tip);
        self.ui.tooltip_text = Some((shown, tip));
    }

    pub(crate) fn draw_tooltip(&mut self) {
        let Some((label, rect)) = self.ui.tooltip_text.take() else {
            return;
        };
        let s = self.s();
        let tip_bg = if self.colors.light {
            [238.0 / 255.0, 242.0 / 255.0, 248.0 / 255.0, 1.0]
        } else {
            [18.0 / 255.0, 26.0 / 255.0, 36.0 / 255.0, 0.98]
        };
        self.bordered(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            7.0 * s,
            tip_bg,
            1.0 * s,
            self.colors.control_border,
        );
        let size = 11.0 * s;
        let text_y = rect.y + (rect.h - size * 1.35) * 0.5;
        let clip = rect.inset(4.0 * s, 0.0);
        self.text(
            rect.x + 9.0 * s,
            text_y,
            size,
            col(self.colors.fg, 0.92),
            FontFamily::Ui,
            &label,
            false,
            Some(clip.tuple()),
        );
    }
}

mod dock;
mod keybar;
mod tabs;
