use super::*;

impl<'a> FrameBuilder<'a> {
    pub(crate) fn draw_topbar(&mut self) {
        let s = self.s();
        let ox = self.layout.content_x();
        let w = self.layout.content_w();
        let title_h = self.layout.titlebar_h;
        let top = self.layout.insets.top;
        let tool_y = top + title_h;
        let tool_h = self.layout.toolbar_h;
        let h = self.layout.topbar_h;
        let c = self.colors;
        let rtl = self.layout.rtl;

        let mobile = self.layout.mobile;
        self.ui.topbar_rect = Some(Rect::new(ox, top, w, h));
        // First bar: the window title bar shares the terminal page colour.
        if !mobile {
            self.quad(ox, top, w, title_h, col(c.bg, self.layout.bg_alpha));
        }
        // Second bar shares the terminal background; only the bottom border
        // separates it from the viewport.
        self.quad(ox, tool_y, w, tool_h, col(c.bg, self.layout.bg_alpha));
        self.quad(ox, top + h - 1.0 * s, w, 1.0 * s, c.control_border);

        let margin = 10.0 * s;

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
        let btn_y = tool_y + (tool_h - icon_btn) * 0.5;

        // Settings toggle.
        let settings_x = ox + if rtl { margin } else { w - margin - icon_btn };
        let settings_rect = Rect::new(settings_x, btn_y, icon_btn, icon_btn);
        let settings_hover = self.hovered(&settings_rect);
        if self.ui.settings_open {
            self.rounded(
                settings_rect.x,
                settings_rect.y,
                settings_rect.w,
                settings_rect.h,
                8.0 * s,
                self.colors.accent_bg,
            );
        } else if settings_hover {
            self.rounded(
                settings_rect.x,
                settings_rect.y,
                settings_rect.w,
                settings_rect.h,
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
        let cy = settings_rect.center_y();
        let line_w = 13.0 * s;
        let knobs = [-3.0f32, 2.0, -1.0];
        for (i, k) in knobs.iter().enumerate() {
            let ly = cy - 4.5 * s + i as f32 * 4.5 * s;
            self.rounded(
                cx - line_w * 0.5,
                ly - 0.75 * s,
                line_w,
                1.5 * s,
                0.75 * s,
                icon_color,
            );
            let kx = cx + *k * s;
            self.rounded(
                kx - 2.0 * s,
                ly - 2.0 * s,
                4.0 * s,
                4.0 * s,
                2.0 * s,
                icon_color,
            );
        }
        if settings_hover {
            let label = self.msg().settings;
            self.tooltip_under(settings_rect, label);
        }
        self.register(settings_rect, HitAction::SettingsToggle, None);

        // New tab button.
        let new_x = if rtl {
            settings_x + icon_btn + 4.0 * s
        } else {
            settings_x - 4.0 * s - icon_btn
        };
        let new_rect = Rect::new(new_x, btn_y, icon_btn, icon_btn);
        let new_hover = self.hovered(&new_rect);
        if new_hover {
            self.rounded(
                new_rect.x,
                new_rect.y,
                new_rect.w,
                new_rect.h,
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
        let pcy = new_rect.center_y();
        self.rounded(
            pcx - 6.0 * s,
            pcy - 0.9 * s,
            12.0 * s,
            1.8 * s,
            0.9 * s,
            plus_color,
        );
        self.rounded(
            pcx - 0.9 * s,
            pcy - 6.0 * s,
            1.8 * s,
            12.0 * s,
            0.9 * s,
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
            let btn_gap = 4.0 * s;
            let search_x = if rtl {
                last_icon_x + icon_btn + btn_gap
            } else {
                last_icon_x - btn_gap - icon_btn
            };
            let search_rect = Rect::new(search_x, btn_y, icon_btn, icon_btn);
            let search_hover = self.hovered(&search_rect);
            if self.overlays.search.is_some() {
                self.rounded(
                    search_rect.x,
                    search_rect.y,
                    search_rect.w,
                    search_rect.h,
                    8.0 * s,
                    self.colors.accent_bg,
                );
            } else if search_hover {
                self.rounded(
                    search_rect.x,
                    search_rect.y,
                    search_rect.w,
                    search_rect.h,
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
            let cx = search_rect.center_x() - 1.4 * s;
            let cy = search_rect.center_y() - 1.4 * s;
            let radius = 4.7 * s;
            let stroke = 2.2 * s;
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
                2.6 * s,
                color,
            );
            self.register(search_rect, HitAction::SearchToggle, None);
            last_icon_x = search_x;

            let palette_x = if rtl {
                last_icon_x + icon_btn + btn_gap
            } else {
                last_icon_x - btn_gap - icon_btn
            };
            let palette_rect = Rect::new(palette_x, btn_y, icon_btn, icon_btn);
            let palette_hover = self.hovered(&palette_rect);
            if self.overlays.palette.is_some() {
                self.rounded(
                    palette_rect.x,
                    palette_rect.y,
                    palette_rect.w,
                    palette_rect.h,
                    8.0 * s,
                    self.colors.accent_bg,
                );
            } else if palette_hover {
                self.rounded(
                    palette_rect.x,
                    palette_rect.y,
                    palette_rect.w,
                    palette_rect.h,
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
            let lw = 13.0 * s;
            let lx = palette_rect.center_x() - lw * 0.5;
            for i in 0..3 {
                let ly = palette_rect.center_y() - 4.5 * s + i as f32 * 4.5 * s;
                self.rounded(lx, ly - 1.0 * s, lw, 2.0 * s, 1.0 * s, color);
            }
            self.register(palette_rect, HitAction::PaletteToggle, None);
            last_icon_x = palette_x;
        }

        // Broadcast / zoom status pills sit beside the tab strip and shrink
        // the strip so long tab titles do not collide with them.
        let mut tabs_left = if rtl {
            last_icon_x + icon_btn + 8.0 * s
        } else {
            ox + margin
        };
        let mut tabs_right = if rtl {
            ox + w - margin
        } else {
            last_icon_x - 8.0 * s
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
            let pill_h = 24.0 * s;
            let pill_y = tool_y + (tool_h - pill_h) * 0.5;
            let pill_font = 10.5 * s;
            let pill_gap = 6.0 * s;
            let min_tabs_w = 72.0 * s;
            for (label, rgb, action) in pills {
                let total_w = (tabs_right - tabs_left).max(0.0);
                let usable = (total_w - min_tabs_w - pill_gap).max(0.0);
                if usable < 20.0 * s {
                    break;
                }
                let natural_tw = self.measure_w(&label, FontFamily::Ui, pill_font);
                let natural_pw = natural_tw + 16.0 * s;
                let pw = natural_pw.min(usable);
                let shown = if natural_pw > pw {
                    self.elide(
                        &label,
                        FontFamily::Ui,
                        pill_font,
                        (pw - 16.0 * s).max(1.0),
                    )
                } else {
                    label.clone()
                };
                let px = if rtl {
                    (tabs_right - pw).max(tabs_left)
                } else {
                    tabs_left.min((tabs_right - pw).max(tabs_left))
                };
                let pill_clip = (tabs_left, pill_y, tabs_right.max(tabs_left), pill_y + pill_h);
                self.bordered(
                    px,
                    pill_y,
                    pw,
                    pill_h,
                    6.0 * s,
                    col(rgb, 0.18),
                    1.0 * s,
                    col(rgb, 0.85),
                );
                self.text(
                    px + 8.0 * s,
                    pill_y + (pill_h - pill_font * 1.35) * 0.5,
                    pill_font,
                    col(rgb, 1.0),
                    FontFamily::Ui,
                    &shown,
                    true,
                    Some(pill_clip),
                );
                self.register(Rect::new(px, pill_y, pw, pill_h), action, None);
                if rtl {
                    tabs_right = (tabs_right - pw - pill_gap).max(tabs_left + min_tabs_w);
                } else {
                    tabs_left = (tabs_left + pw + pill_gap).min((tabs_right - min_tabs_w).max(tabs_left));
                }
            }
        }
        let tabs_region = Rect::new(tabs_left, tool_y, (tabs_right - tabs_left).max(0.0), tool_h);
        self.draw_tabs(tabs_region);
    }

    pub(crate) fn draw_tabs(&mut self, region: Rect) {
        let s = self.s();
        let n = self.tabs.len();
        if n == 0 || region.w <= 0.0 {
            self.ui.hover_tab = None;
            return;
        }
        let rtl = self.layout.rtl;
        let gap = 4.0 * s;
        let title_size = 12.0 * s;
        let close_w = 17.0 * s;
        // Keep the glyph compact but give fingers a 28dp target.
        let close_hit_w = close_w.max(28.0 * s);
        let pad_l = 9.0 * s;
        let pad_r = 6.0 * s;
        let icon_w = 14.0 * s;
        let icon_gap = 6.0 * s;
        let max_w = 190.0 * s;
        let mut natural: Vec<f32> = Vec::with_capacity(n);
        for tab in self.tabs {
            let tw = self.measure_w(tab.title, FontFamily::Ui, title_size);
            let mut status_w = 0.0;
            if tab.has_bell_badge {
                status_w += 9.0 * s;
            }
            if tab.has_unread_activity {
                status_w += 9.0 * s;
            }
            if tab.silence_alert {
                status_w += 9.0 * s;
            }
            if tab.read_only {
                status_w += 13.0 * s;
            }
            let w = (pad_l
                + icon_w
                + icon_gap
                + tw
                + status_w
                + 4.0 * s
                + close_w
                + pad_r)
                .clamp(84.0 * s, max_w);
            natural.push(w);
        }
        let min_tab_w = 56.0 * s;
        let min_total = n as f32 * min_tab_w + gap * (n.saturating_sub(1)) as f32;
        // Every tab shares the strip until the 56dp floor; beyond that the
        // remaining tabs live behind an overflow button and scrollable list.
        let overflow = min_total > region.w + 0.5;
        let list_btn_w = 34.0 * s;
        let strip_w = if overflow {
            (region.w - list_btn_w - gap).max(0.0)
        } else {
            region.w
        };
        let strip_x = if overflow && rtl {
            region.x + list_btn_w + gap
        } else {
            region.x
        };
        let strip_rect = Rect::new(strip_x, region.y, strip_w, region.h);
        // Only tabs that can actually be shown contribute gap space; hidden
        // overflow tabs must not shrink every visible tab.
        let visible_tabs = if overflow {
            (((strip_w + gap) / (min_tab_w + gap)).floor() as usize).clamp(1, n)
        } else {
            n
        };
        let total_gap = gap * (visible_tabs.saturating_sub(1)) as f32;
        let avail = (strip_w - total_gap).max(0.0);
        let natural_sum: f32 = natural.iter().sum();
        let tab_w = if !overflow && natural_sum <= avail {
            None
        } else {
            Some((avail / visible_tabs as f32).max(min_tab_w))
        };

        let tab_h = 30.0 * s;
        let ty = region.y + (region.h - tab_h) * 0.5;
        let start = if overflow {
            let active = self.active.min(n.saturating_sub(1));
            if active < visible_tabs {
                0
            } else {
                (active + 1 - visible_tabs).min(n.saturating_sub(visible_tabs))
            }
        } else {
            0
        };
        let mut cursor = if rtl {
            strip_rect.right()
        } else {
            strip_rect.x
        };
        let mut hover_tab = None;
        let mut hovered_rect = None;
        for i in start..n {
            let mut w = tab_w.unwrap_or(natural[i]).min(max_w);
            if i > start {
                if rtl {
                    if cursor - w < strip_rect.x - 0.5 {
                        break;
                    }
                } else if cursor + w > strip_rect.x + strip_w + 0.5 {
                    break;
                }
            }
            w = w.min(strip_w.max(1.0));
            let rx = if rtl { cursor - w } else { cursor };
            let rect = Rect::new(rx, ty, w, tab_h);
            let active = i == self.active;
            let hovered = self.hovered(&rect);
            if hovered {
                hover_tab = Some(i);
                hovered_rect = Some(rect);
            }
            let c = self.colors;
            if active {
                let bg = c.accent_bg;
                let border = col(c.accent, 0.27);
                self.bordered(rect.x, rect.y, rect.w, rect.h, 9.0 * s, bg, 1.0 * s, border);
            } else if hovered {
                let bg = c.control_bg_hover;
                self.rounded(rect.x, rect.y, rect.w, rect.h, 9.0 * s, bg);
            }
            let fg = if active {
                col(self.colors.fg, 1.0)
            } else if hovered {
                col(self.colors.fg, 0.9)
            } else {
                self.colors.muted
            };
            if let Some(rgb) = self.tabs[i].tab_color {
                let color_x = if rtl {
                    rect.right() - 6.0 * s
                } else {
                    rect.x + 3.0 * s
                };
                self.rounded(
                    color_x,
                    rect.y + 6.0 * s,
                    3.0 * s,
                    (rect.h - 12.0 * s).max(4.0 * s),
                    1.5 * s,
                    col(rgb, 0.95),
                );
            }
            let mut status_w = 0.0;
            if self.tabs[i].has_bell_badge {
                status_w += 9.0 * s;
            }
            if self.tabs[i].has_unread_activity {
                status_w += 9.0 * s;
            }
            if self.tabs[i].silence_alert {
                status_w += 9.0 * s;
            }
            if self.tabs[i].read_only {
                status_w += 13.0 * s;
            }
            // Folder icon.
            let fx = if rtl {
                rect.right() - pad_l - icon_w
            } else {
                rect.x + pad_l
            };
            let fy = rect.center_y() - 5.0 * s;
            let folder = if active {
                col(self.colors.accent, 0.95)
            } else {
                col(self.colors.fg, 0.62)
            };
            self.rounded(fx + 5.0 * s, fy, 6.0 * s, 3.0 * s, 1.0 * s, folder);
            self.rounded(fx, fy + 2.0 * s, 13.0 * s, 8.0 * s, 2.0 * s, folder);
            // Title, mirrored around the folder/close allocation in RTL.
            let (title_left, title_avail, align) = if rtl {
                let left = rect.x + pad_r + close_w + 2.0 * s + status_w;
                let right = fx - icon_gap;
                (left, (right - left).max(0.0), Align::End)
            } else {
                let left = fx + icon_w + icon_gap;
                let right = rect.right() - close_w - pad_r - 2.0 * s - status_w;
                (left, (right - left).max(0.0), Align::Start)
            };
            let clip = Rect::new(
                title_left,
                rect.y,
                title_avail,
                rect.h,
            );
            let fallback = self.msg().default_tab;
            let title = if self.tabs[i].title.is_empty() {
                fallback
            } else {
                self.tabs[i].title
            };
            self.text_aligned(
                clip,
                title,
                title_size,
                fg,
                FontFamily::Ui,
                active,
                align,
                Some(clip.tuple()),
            );
            // Status dots sit between the title and the close button.
            let mut dot_x = if rtl {
                rect.x + pad_r + close_w + 4.0 * s
            } else {
                rect.right() - pad_r - close_w - 4.0 * s
            };
            let dot_cy = rect.center_y();
            let dot_r = 3.0 * s;
            let status = [
                (self.tabs[i].has_bell_badge, [245, 158, 11]),
                (self.tabs[i].has_unread_activity, [96, 165, 250]),
                (self.tabs[i].silence_alert, [192, 132, 252]),
            ];
            for (shown, rgb) in status {
                if !shown {
                    continue;
                }
                if rtl {
                    dot_x += dot_r;
                    self.rounded(
                        dot_x - dot_r,
                        dot_cy - dot_r,
                        dot_r * 2.0,
                        dot_r * 2.0,
                        dot_r,
                        col(rgb, 0.98),
                    );
                    dot_x += dot_r + 2.0 * s;
                } else {
                    dot_x -= dot_r;
                    self.rounded(
                        dot_x - dot_r,
                        dot_cy - dot_r,
                        dot_r * 2.0,
                        dot_r * 2.0,
                        dot_r,
                        col(rgb, 0.98),
                    );
                    dot_x -= dot_r + 2.0 * s;
                }
            }
            if self.tabs[i].read_only {
                let lw = 8.0 * s;
                let lx = if rtl { dot_x } else { dot_x - lw };
                let ly = rect.center_y() - 5.0 * s;
                let lock_col = col(self.colors.fg, 0.8);
                self.bordered(
                    lx + 1.5 * s,
                    ly,
                    lw - 3.0 * s,
                    5.0 * s,
                    2.0 * s,
                    [0.0, 0.0, 0.0, 0.0],
                    1.3 * s,
                    lock_col,
                );
                self.rounded(lx, ly + 3.5 * s, lw, 5.5 * s, 1.3 * s, lock_col);
            }
            // Close button.
            let close_rect = Rect::new(
                if rtl {
                    rect.x + pad_r
                } else {
                    rect.right() - pad_r - close_w
                },
                rect.center_y() - close_w * 0.5,
                close_w,
                close_w,
            );
            let hit_size = close_hit_w.min(tab_h).min(rect.w);
            let hit_cx = close_rect.center_x().clamp(
                rect.x + hit_size * 0.5,
                (rect.right() - hit_size * 0.5).max(rect.x + hit_size * 0.5),
            );
            let close_hit = Rect::new(
                hit_cx - hit_size * 0.5,
                rect.center_y() - hit_size * 0.5,
                hit_size,
                hit_size,
            );
            let close_hover = self.hovered(&close_hit);
            if close_hover {
                self.rounded(
                    close_rect.x,
                    close_rect.y,
                    close_rect.w,
                    close_rect.h,
                    5.0 * s,
                    col(self.colors.accent, 0.2),
                );
            }
            let close_color = if close_hover || active || hovered {
                col(self.colors.fg, 0.9)
            } else {
                col(self.colors.fg, 0.5)
            };
            self.text_aligned(
                close_rect,
                "×",
                12.0 * s,
                close_color,
                FontFamily::Ui,
                false,
                Align::Center,
                None,
            );
            if close_hover {
                let label = self.msg().close_tab;
                self.tooltip_under(close_rect, label);
            }
            self.register(rect, HitAction::SelectTab(i), Some(region));
            self.register(close_hit, HitAction::CloseTab(i), Some(region));
            if rtl {
                cursor -= w + gap;
            } else {
                cursor += w + gap;
            }
        }
        if overflow {
            let btn = Rect::new(
                if rtl {
                    region.x
                } else {
                    region.right() - list_btn_w
                },
                ty,
                list_btn_w,
                tab_h,
            );
            let btn_hover = self.hovered(&btn);
            let fill = if btn_hover {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            };
            self.rounded(btn.x, btn.y, btn.w, btn.h, 9.0 * s, fill);
            let fg = if self.ui.tab_list_open {
                col(self.colors.accent, 1.0)
            } else {
                col(self.colors.fg, 0.8)
            };
            self.text_aligned(
                btn,
                "…",
                14.0 * s,
                fg,
                FontFamily::Ui,
                true,
                Align::Center,
                None,
            );
            if btn_hover {
                let label = self.msg().tab_list_title;
                self.tooltip_under(btn, label);
            }
            self.register(btn, HitAction::TabListToggle, Some(region));
        }
        self.ui.hover_tab = hover_tab;
        if let Some(i) = hover_tab {
            if let Some(tab) = self.tabs.get(i) {
                let path = tab.cwd;
                let close_under = self
                    .ui
                    .tooltip_text
                    .as_ref()
                    .is_some_and(|(label, _)| *label == self.msg().close_tab);
                if !path.is_empty() && !close_under {
                    let tab_rect = hovered_rect.unwrap_or(region);
                    let tw = self.measure_w(path, FontFamily::Ui, 11.0 * s);
                    let max_tw = 420.0 * s;
                    let label = if tw > max_tw {
                        let mut clipped = path.to_string();
                        while !clipped.is_empty()
                            && self.measure_w(&clipped, FontFamily::Ui, 11.0 * s) > max_tw
                        {
                            clipped.remove(0);
                        }
                        format!("…{}", clipped)
                    } else {
                        path.to_string()
                    };
                    let lw = self.measure_w(&label, FontFamily::Ui, 11.0 * s);
                    let tip_w = lw + 18.0 * s;
                    let tip_h = 24.0 * s;
                    let min_x = 6.0 * s;
                    let max_x = (self.layout.width - 6.0 * s - tip_w).max(min_x);
                    let mut tip_x = if rtl {
                        tab_rect.right() - tip_w
                    } else {
                        tab_rect.x
                    };
                    tip_x = tip_x.clamp(min_x, max_x);
                    let tip = Rect::new(
                        tip_x,
                        self.layout.insets.top + self.layout.topbar_h + 6.0 * s,
                        tip_w,
                        tip_h,
                    );
                    self.ui.tooltip_rect = Some(tip);
                    self.ui.tooltip_above = false;
                    self.ui.tooltip_text = Some((label, tip));
                }
            }
        }
    }

    /// Overflow list of every open tab with per-row close buttons.
    pub(crate) fn draw_tab_list_overlay(&mut self) {
        let n = self.tabs.len();
        if n == 0 {
            self.ui.tab_list_open = false;
            return;
        }
        let s = self.s();
        let rtl = self.layout.rtl;
        let align = if rtl { Align::End } else { Align::Start };
        let backdrop_h = if self.layout.mobile && self.layout.keybar.h > 0.0 {
            self.layout.keybar.y.max(0.0)
        } else {
            self.layout.height
        };
        let area = Rect::new(0.0, 0.0, self.layout.width, backdrop_h);
        self.quad(area.x, area.y, area.w, area.h, [0.0, 0.0, 0.0, 0.38]);
        self.register(area, HitAction::TabListDismiss, None);
        let avail = self.overlay_area();
        let w = (440.0 * s).min(avail.w);
        let row_h = TAB_LIST_ROW_HEIGHT * s;
        let header_h = 46.0 * s;
        let footer_h = 36.0 * s;
        let pad = 10.0 * s;
        let max_rows = (((avail.h - header_h - footer_h - pad) / row_h).floor() as i32)
            .clamp(1, 16) as usize;
        let visible = n.min(max_rows);
        let scroll = self.ui.tab_list_scroll.min(n.saturating_sub(visible));
        self.ui.tab_list_scroll = scroll;
        self.ui.tab_list_visible = visible;
        let h = header_h + visible as f32 * row_h + footer_h;
        let x = ((self.layout.width - w) * 0.5)
            .clamp(avail.x, (avail.right() - w).max(avail.x));
        let preferred_y = (self.layout.height * 0.16).max(24.0 * s);
        let y = preferred_y.clamp(avail.y, (avail.bottom() - h).max(avail.y));
        self.bordered(
            x,
            y,
            w,
            h,
            12.0 * s,
            col(self.colors.panel_bg, 0.99),
            1.0 * s,
            self.colors.control_border,
        );
        self.register(Rect::new(x, y, w, h), HitAction::Noop, None);
        let title = self.msg().tab_list_title;
        let close_size = 30.0 * s;
        let close_btn = Rect::new(
            if rtl {
                x + pad
            } else {
                x + w - pad - close_size
            },
            y + (header_h - close_size) * 0.5,
            close_size,
            close_size,
        );
        let title_left = if rtl {
            close_btn.right() + 8.0 * s
        } else {
            x + pad
        };
        let title_right = if rtl {
            x + w - pad
        } else {
            close_btn.x - 8.0 * s
        };
        self.text_aligned(
            Rect::new(title_left, y + 12.0 * s, (title_right - title_left).max(1.0), 15.0 * s * 1.35),
            title,
            15.0 * s,
            col(self.colors.fg, 0.98),
            FontFamily::Ui,
            true,
            align,
            Some((title_left, y, title_right.max(title_left), y + h)),
        );
        let close_hover = self.hovered(&close_btn);
        if close_hover {
            self.rounded(
                close_btn.x,
                close_btn.y,
                close_btn.w,
                close_btn.h,
                7.0 * s,
                col(self.colors.accent, 0.2),
            );
        }
        self.text_aligned(
            close_btn,
            "×",
            16.0 * s,
            col(self.colors.fg, 0.9),
            FontFamily::Ui,
            false,
            Align::Center,
            None,
        );
        self.register(close_btn, HitAction::TabListDismiss, None);
        self.quad(
            x + pad,
            y + header_h - 1.0 * s,
            w - pad * 2.0,
            1.0 * s,
            self.colors.border,
        );
        for row in 0..visible {
            let index = scroll + row;
            let ty = y + header_h + row as f32 * row_h;
            let rect = Rect::new(x + pad, ty + 2.0 * s, w - pad * 2.0, row_h - 4.0 * s);
            let active = index == self.active;
            let hovered = self.hovered(&rect);
            if active {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    7.0 * s,
                    self.colors.accent_bg,
                );
            } else if hovered {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    7.0 * s,
                    self.colors.control_bg_hover,
                );
            }
            if let Some(rgb) = self.tabs[index].tab_color {
                self.rounded(
                    if rtl {
                        rect.right() - 9.0 * s
                    } else {
                        rect.x + 6.0 * s
                    },
                    rect.y + 8.0 * s,
                    3.0 * s,
                    (rect.h - 16.0 * s).max(4.0 * s),
                    1.5 * s,
                    col(rgb, 0.95),
                );
            }
            let fallback = self.msg().default_tab;
            let label = if self.tabs[index].title.is_empty() {
                fallback
            } else {
                self.tabs[index].title
            };
            let close_w = 30.0 * s;
            let text_w = (rect.w - close_w - 20.0 * s).max(1.0);
            let shown = self.elide(label, FontFamily::Ui, 13.0 * s, text_w);
            let text_left = if rtl {
                rect.x + close_w + 4.0 * s
            } else {
                rect.x + 16.0 * s
            };
            self.text_aligned(
                Rect::new(text_left, rect.y, text_w, rect.h),
                &shown,
                13.0 * s,
                if active {
                    col(self.colors.fg, 1.0)
                } else {
                    col(self.colors.fg, 0.88)
                },
                FontFamily::Ui,
                active,
                align,
                Some((rect.x, rect.y, rect.right(), rect.bottom())),
            );
            let row_close = Rect::new(
                if rtl {
                    rect.x
                } else {
                    rect.right() - close_w
                },
                rect.center_y() - close_w * 0.5,
                close_w,
                close_w,
            );
            let row_close_hover = self.hovered(&row_close);
            if row_close_hover {
                self.rounded(
                    row_close.x,
                    row_close.y,
                    row_close.w,
                    row_close.h,
                    6.0 * s,
                    col(self.colors.accent, 0.2),
                );
            }
            self.text_aligned(
                row_close,
                "×",
                15.0 * s,
                if row_close_hover || active {
                    col(self.colors.fg, 0.95)
                } else {
                    col(self.colors.fg, 0.55)
                },
                FontFamily::Ui,
                false,
                Align::Center,
                Some((rect.x, rect.y, rect.right(), rect.bottom())),
            );
            self.register(rect, HitAction::TabListSelect(index), None);
            self.register(row_close, HitAction::TabListCloseTab(index), None);
        }
        let footer_y = y + header_h + visible as f32 * row_h;
        self.quad(
            x + pad,
            footer_y,
            w - pad * 2.0,
            1.0 * s,
            self.colors.border,
        );
        let btn_w = 38.0 * s;
        let btn_h = 28.0 * s;
        let by = footer_y + (footer_h - btn_h) * 0.5;
        let (up, down) = if rtl {
            (
                Rect::new(x + w - pad - btn_w, by, btn_w, btn_h),
                Rect::new(x + pad, by, btn_w, btn_h),
            )
        } else {
            (
                Rect::new(x + pad, by, btn_w, btn_h),
                Rect::new(x + w - pad - btn_w, by, btn_w, btn_h),
            )
        };
        let can_up = scroll > 0;
        let can_down = scroll + visible < n;
        for (rect, label, action, enabled) in [
            (up, "↑", HitAction::TabListScrollUp, can_up),
            (down, "↓", HitAction::TabListScrollDown, can_down),
        ] {
            let hovered = self.hovered(&rect);
            if enabled && hovered {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    6.0 * s,
                    self.colors.control_bg_hover,
                );
            }
            self.text_aligned(
                rect,
                label,
                13.0 * s,
                if enabled {
                    col(self.colors.fg, 0.9)
                } else {
                    self.colors.muted
                },
                FontFamily::Ui,
                false,
                Align::Center,
                None,
            );
            if enabled {
                self.register(rect, action, None);
            }
        }
        let status = format!("{}–{} / {}", scroll + 1, scroll + visible, n);
        let (status_left, status_right) = if rtl {
            (down.right() + 6.0 * s, up.x - 6.0 * s)
        } else {
            (up.right() + 6.0 * s, down.x - 6.0 * s)
        };
        let status_rect = Rect::new(
            status_left,
            footer_y,
            (status_right - status_left).max(1.0),
            footer_h,
        );
        self.text_aligned(
            status_rect,
            &status,
            12.0 * s,
            self.colors.muted,
            FontFamily::Ui,
            false,
            Align::Center,
            Some(status_rect.tuple()),
        );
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
            let mut clipped = label.to_string();
            while !clipped.is_empty() && self.measure_w(&clipped, FontFamily::Ui, size) > max_w {
                let mut chars = clipped.chars();
                chars.next();
                clipped = chars.as_str().to_string();
            }
            format!("…{}", clipped)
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
        let pages = self.keybar.page_count() as u8;
        let page = self.keybar.page_index(self.ui.mobile_keybar_page) as u8;
        self.ui.mobile_keybar_page = page;
        let rows: Vec<Vec<MobileKey>> = self.keybar.rows_for_page(page).to_vec();
        if rows.is_empty() {
            return;
        }
        let margin = 5.0 * s;
        let gap = 3.0 * s;
        let row_h = 34.0 * s;
        let row_gap = 3.0 * s;
        let rows_h = rows.len() as f32 * row_h
            + rows.len().saturating_sub(1) as f32 * row_gap;
        let top = bar.y + ((bar.h - rows_h) * 0.5).max(0.0);
        let font = 11.0 * s;
        let show_page_switcher = pages > 1;
        let page_w = if show_page_switcher { 46.0 * s } else { 0.0 };
        let page_gap = if show_page_switcher { gap } else { 0.0 };
        let avail_x = if self.layout.rtl {
            bar.x + margin + page_w + page_gap
        } else {
            bar.x + margin
        };
        let avail_w = (bar.w - margin * 2.0 - page_w - page_gap).max(1.0);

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
                let extra = (avail_w - content) / out.len() as f32;
                for spec in &mut out {
                    spec.width += extra;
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
        let rtl = self.layout.rtl;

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
                    MobileKey::ReadOnly => self
                        .tabs
                        .get(self.active)
                        .is_some_and(|tab| tab.read_only),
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

        if !show_page_switcher {
            return;
        }
        // Page switcher stays fixed while rows scroll horizontally.
        let page_x = if rtl {
            bar.x + margin
        } else {
            bar.right() - margin - page_w
        };
        let page_rect = Rect::new(page_x, top, page_w, rows_h);
        let hovered = self.hovered(&page_rect);
        self.rounded(
            page_rect.x,
            page_rect.y,
            page_rect.w,
            page_rect.h,
            7.0 * s,
            if hovered {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            },
        );
        let page_label = format!("{}/{}", page + 1, pages);
        let tw = self.measure_w(&page_label, FontFamily::Ui, font);
        let line_h = font * 1.35;
        self.text(
            page_rect.x + (page_rect.w - tw) * 0.5,
            page_rect.y + (page_rect.h - line_h) * 0.5,
            font,
            col(c.fg, 0.78),
            FontFamily::Ui,
            &page_label,
            false,
            Some(page_rect.tuple()),
        );
        self.register(
            page_rect,
            HitAction::KeybarPage((page + 1) % pages.max(1)),
            None,
        );
    }

    pub(crate) fn draw_pane_chromes(&mut self) {
        let s = self.s();
        let panes = self.panes;
        let msg = self.msg();
        let amber = col([245, 158, 11], 1.0);
        for pane in panes {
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
