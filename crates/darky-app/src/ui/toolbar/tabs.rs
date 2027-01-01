use super::*;

impl<'a> FrameBuilder<'a> {
    pub(crate) fn draw_tabs(&mut self, region: Rect) {
        let s = self.s();
        let n = self.tabs.len();
        if n == 0 || region.w <= 0.0 {
            self.ui.hover_tab = None;
            return;
        }
        let rtl = self.layout.rtl;
        let gap = 4.0 * s;
        let title_size = 12.5 * s;
        let close_w = 18.0 * s;
        // Keep the glyph compact while giving fingers a comfortable target.
        let close_hit_w = close_w.max(30.0 * s);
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
            let w = (pad_l + icon_w + icon_gap + tw + status_w + 4.0 * s + close_w + pad_r)
                .clamp(84.0 * s, max_w);
            natural.push(w);
        }
        let min_tab_w = 56.0 * s;
        let min_total = n as f32 * min_tab_w + gap * (n.saturating_sub(1)) as f32;
        // Every tab shares the strip until the 56dp floor; beyond that the
        // remaining tabs live behind an overflow button and scrollable list.
        let overflow = min_total > region.w + 0.5;
        let list_btn_w = 38.0 * s;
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

        let tab_h = 34.0 * s;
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
        let mut drawn_tabs = 0usize;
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
                let border = col(c.accent, 0.30);
                self.bordered(rect.x, rect.y, rect.w, rect.h, 10.0 * s, bg, 1.0 * s, border);
            } else if hovered {
                let bg = c.control_bg_hover;
                self.rounded(rect.x, rect.y, rect.w, rect.h, 10.0 * s, bg);
            } else {
                let bg = col(c.fg, 0.04);
                self.rounded(rect.x, rect.y, rect.w, rect.h, 10.0 * s, bg);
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
            let clip = Rect::new(title_left, rect.y, title_avail, rect.h);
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
                    6.0 * s,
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
            drawn_tabs += 1;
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
            self.rounded(btn.x, btn.y, btn.w, btn.h, 10.0 * s, fill);
            let fg = if self.ui.tab_list_open {
                col(self.colors.accent, 1.0)
            } else {
                col(self.colors.fg, 0.8)
            };
            let hidden = n.saturating_sub(drawn_tabs);
            let overflow_label = if hidden > 0 {
                format!("…{hidden}")
            } else {
                "…".to_string()
            };
            self.text_aligned(
                btn,
                &overflow_label,
                13.0 * s,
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
                        let size = 11.0 * s;
                        crate::ui::fit_input_tail(path, max_tw, |candidate| {
                            self.measure_w(candidate, FontFamily::Ui, size)
                        })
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
        let backdrop_h = self.bottom_chrome_limit();
        let area = Rect::new(0.0, 0.0, self.layout.width, backdrop_h);
        self.quad(area.x, area.y, area.w, area.h, [0.0, 0.0, 0.0, 0.38]);
        self.register(area, HitAction::TabListDismiss, None);
        let avail = self.overlay_area();
        let w = (440.0 * s).min(avail.w);
        let row_h = TAB_LIST_ROW_HEIGHT * s;
        let header_h = 48.0 * s;
        let footer_h = 44.0 * s;
        let pad = 10.0 * s;
        let max_rows =
            (((avail.h - header_h - footer_h - pad) / row_h).floor() as i32).clamp(1, 16) as usize;
        let visible = n.min(max_rows);
        let scroll = self.ui.tab_list_scroll.min(n.saturating_sub(visible));
        self.ui.tab_list_scroll = scroll;
        self.ui.tab_list_visible = visible;
        let h = header_h + visible as f32 * row_h + footer_h;
        let x = ((self.layout.width - w) * 0.5).clamp(avail.x, (avail.right() - w).max(avail.x));
        let preferred_y = (self.layout.height * 0.16).max(24.0 * s);
        let y = preferred_y.clamp(avail.y, (avail.bottom() - h).max(avail.y));
        self.bordered(
            x,
            y,
            w,
            h,
            14.0 * s,
            col(self.colors.panel_bg, 0.99),
            1.0 * s,
            self.colors.control_border,
        );
        self.register(Rect::new(x, y, w, h), HitAction::Noop, None);
        let title = self.msg().tab_list_title;
        let close_size = 34.0 * s;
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
            Rect::new(
                title_left,
                y + 13.0 * s,
                (title_right - title_left).max(1.0),
                15.0 * s * 1.35,
            ),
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
                8.0 * s,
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
                    8.0 * s,
                    self.colors.accent_bg,
                );
            } else if hovered {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    8.0 * s,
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
                if rtl { rect.x } else { rect.right() - close_w },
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
        let btn_w = 44.0 * s;
        let btn_h = 36.0 * s;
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
                    8.0 * s,
                    self.colors.control_bg_hover,
                );
            }
            self.text_aligned(
                rect,
                label,
                14.0 * s,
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
}
