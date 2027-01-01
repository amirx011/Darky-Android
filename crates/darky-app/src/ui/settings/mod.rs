use super::*;

mod android;
mod appearance;
mod commands;
mod controls;
mod terminal;

impl<'a> FrameBuilder<'a> {
    pub(crate) fn draw_settings(&mut self, panel: Rect) {
        let s = self.s();
        // Dropdown scroll geometry is repopulated by draw_dropdown_menu when a
        // menu is open; clearing here prevents stale hit/scroll rectangles.
        self.ui.dropdown_menu_rect = None;
        self.ui.dropdown_visible = 0;
        self.ui.dropdown_total = 0;
        let c_bg = self.colors.panel_bg;
        let panel_alpha = if self.layout.mobile {
            1.0
        } else if self.colors.light {
            0.94
        } else {
            0.92
        };
        self.quad_clip = None;
        self.quad(panel.x, panel.y, panel.w, panel.h, col(c_bg, panel_alpha));
        let border_x = if self.layout.rtl {
            panel.right() - 1.0 * s
        } else {
            panel.x
        };
        self.quad(border_x, panel.y, 1.0 * s, panel.h, self.colors.border);
        self.ui.panel_rect = Some(panel);

        let rtl = self.layout.rtl;
        let lang = self.lang;
        let msg = self.msg();
        let fg = col(self.colors.fg, 1.0);
        let muted = self.colors.muted;
        let accent = self.colors.accent;

        let pad = 16.0 * s;
        let inner_x = panel.x + pad;
        let inner_w = (panel.w - 2.0 * pad - 4.0 * s).max(10.0);
        let label_x = if rtl { inner_x + inner_w } else { inner_x };

        // Build dropdown data before mutating the frame builder. Colour
        // families are separate from the appearance mode: each swatch shows
        // that family's table for the currently resolved light/dark mode.
        let light = self.theme.light;
        let theme_items: Vec<DropdownItem> = COLOR_THEMES
            .iter()
            .filter_map(|id| {
                let theme = theme_for_color(self.presets, id, light)?;
                Some(DropdownItem {
                    id: (*id).to_string(),
                    label: theme_label(lang, id, &theme.name),
                    sub: if theme.light {
                        msg.theme_light.to_string()
                    } else {
                        msg.theme_dark.to_string()
                    },
                    swatches: [
                        theme.background.clone(),
                        theme.accent.clone(),
                        theme
                            .palette
                            .get(2)
                            .cloned()
                            .unwrap_or_else(|| theme.foreground.clone()),
                        theme.foreground.clone(),
                    ],
                })
            })
            .collect();
        let starship_items: Vec<DropdownItem> = STARSHIP_THEMES
            .iter()
            .filter_map(|palette_id| {
                let short = palette_short(palette_id);
                let theme = self.presets.themes.get(short)?;
                Some(DropdownItem {
                    id: (*palette_id).to_string(),
                    label: theme_label(lang, short, &theme.name),
                    sub: if theme.light {
                        msg.theme_light.to_string()
                    } else {
                        msg.theme_dark.to_string()
                    },
                    swatches: [
                        theme.background.clone(),
                        theme.accent.clone(),
                        theme
                            .palette
                            .get(2)
                            .cloned()
                            .unwrap_or_else(|| theme.foreground.clone()),
                        theme.foreground.clone(),
                    ],
                })
            })
            .collect();
        let starship_current = starship_items
            .iter()
            .find(|item| item.id == self.config.starship_theme)
            .or_else(|| starship_items.first());
        let (starship_label, starship_sub, starship_swatches) = match starship_current {
            Some(item) => (item.label.clone(), item.sub.clone(), item.swatches.clone()),
            None => (
                "Darky Blue".to_string(),
                msg.theme_dark.to_string(),
                [
                    "#090B0F".to_string(),
                    "#94B9F8".to_string(),
                    "#8CD2A0".to_string(),
                    "#F3F7FD".to_string(),
                ],
            ),
        };

        // Fixed header and tab bar; only the tab body below scrolls.
        let header_h = 48.0 * s;
        let tabs_h = 34.0 * s;
        let body_y = panel.y + header_h + tabs_h + 12.0 * s;
        let header_clip = Rect::new(panel.x, panel.y, panel.w, header_h);
        let body = Rect::new(panel.x, body_y, panel.w, (panel.bottom() - body_y).max(1.0));
        let clip = body;
        self.quad_clip = Some(body);

        let mut anchors = SettingsAnchors::default();
        let mut y = body.y + 14.0 * s - self.ui.settings_scroll;
        match self.ui.settings_tab {
            SettingsTab::Appearance => self.draw_settings_appearance(
                &mut y,
                inner_x,
                inner_w,
                clip,
                &mut anchors,
                &starship_label,
                &starship_sub,
                &starship_swatches,
            ),
            SettingsTab::Terminal => {
                self.draw_settings_terminal(&mut y, inner_x, inner_w, clip)
            }
            SettingsTab::Commands => self.draw_settings_commands(&mut y, inner_x, inner_w, clip),
        }
        y += 8.0 * s;

        let content_h = y + self.ui.settings_scroll - body.y;
        let max_scroll = (content_h - body.h).max(0.0);
        self.ui.max_settings_scroll = max_scroll;
        if self.ui.settings_scroll > max_scroll {
            self.ui.settings_scroll = max_scroll;
        }
        self.quad_clip = None;

        // Scrollbar.
        if max_scroll > 0.0 {
            let bar_w = 3.0 * s;
            let bar_x = if rtl {
                panel.x + 3.0 * s
            } else {
                panel.right() - 6.0 * s
            };
            let bar_y = body.y + 6.0 * s;
            let bar_h = (body.h - 12.0 * s).max(1.0);
            self.rounded(
                bar_x,
                bar_y,
                bar_w,
                bar_h,
                bar_w * 0.5,
                col(self.colors.fg, 0.08),
            );
            let min_thumb = (24.0 * s).min(bar_h);
            let thumb_h = (bar_h * (body.h / content_h.max(1.0))).clamp(min_thumb, bar_h);
            let thumb_y = bar_y + (bar_h - thumb_h) * (self.ui.settings_scroll / max_scroll);
            self.rounded(
                bar_x,
                thumb_y,
                bar_w,
                thumb_h,
                bar_w * 0.5,
                col(self.colors.fg, 0.28),
            );
        }

        // Fixed header: title and close button.
        let title_size = 15.0 * s;
        let title = msg.settings_title;
        let title_w = self.measure_w(title, FontFamily::Ui, title_size);
        let title_x = if rtl { label_x - title_w } else { label_x };
        self.text(
            title_x,
            panel.y + 14.0 * s,
            title_size,
            fg,
            FontFamily::Ui,
            title,
            true,
            Some(header_clip.tuple()),
        );
        let close_sz = 26.0 * s;
        let close_rect = Rect::new(
            if rtl {
                inner_x
            } else {
                inner_x + inner_w - close_sz
            },
            panel.y + 10.0 * s,
            close_sz,
            close_sz,
        );
        let close_hover = self.hovered(&close_rect);
        if close_hover {
            self.rounded(
                close_rect.x,
                close_rect.y,
                close_rect.w,
                close_rect.h,
                7.0 * s,
                self.colors.control_bg_hover,
            );
        }
        self.text_aligned(
            close_rect,
            "×",
            14.0 * s,
            if close_hover { fg } else { muted },
            FontFamily::Ui,
            false,
            Align::Center,
            None,
        );
        if close_hover {
            self.tooltip_under(close_rect, msg.close_settings);
        }
        self.register(close_rect, HitAction::SettingsClose, Some(header_clip));

        // Tab bar: segmented pill switcher.
        let track = Rect::new(inner_x, panel.y + header_h, inner_w, tabs_h);
        self.bordered(
            track.x,
            track.y,
            track.w,
            track.h,
            10.0 * s,
            self.colors.control_bg,
            1.0 * s,
            self.colors.control_border,
        );
        let tab_pad = 3.0 * s;
        let tab_w = (track.w - tab_pad * 2.0) / 3.0;
        let tabs = [
            (SettingsTab::Appearance, msg.tab_appearance),
            (SettingsTab::Terminal, msg.tab_terminal),
            (SettingsTab::Commands, msg.tab_commands),
        ];
        for (idx, (tab, label)) in tabs.iter().enumerate() {
            let tx = if rtl {
                track.right() - tab_pad - (idx as f32 + 1.0) * tab_w
            } else {
                track.x + tab_pad + idx as f32 * tab_w
            };
            let rect = Rect::new(
                tx,
                track.y + tab_pad,
                tab_w,
                (track.h - tab_pad * 2.0).max(1.0),
            );
            let active = self.ui.settings_tab == *tab;
            let hovered = self.hovered(&rect);
            if active {
                self.bordered(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    8.0 * s,
                    self.colors.accent_bg,
                    1.0 * s,
                    col(accent, 0.55),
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
            let shown = self.elide(label, FontFamily::Ui, 10.5 * s, (tab_w - 8.0 * s).max(10.0));
            self.text_aligned(
                rect,
                &shown,
                10.5 * s,
                if active {
                    col(accent, 1.0)
                } else {
                    col(self.colors.fg, 0.85)
                },
                FontFamily::Ui,
                active,
                Align::Center,
                Some(track.tuple()),
            );
            self.register(rect, HitAction::SettingsTab(*tab), None);
        }

        // Open dropdown menus are painted last so they cover the body and
        // their hit boxes win over the controls underneath. Use the shared
        // layer guard so nested overlays restore the previous layer state.
        let theme_menu_open = self.ui.theme_menu_open;
        let starship_menu_open = self.ui.starship_menu_open;
        if theme_menu_open || starship_menu_open {
            self.with_overlay_layer(|fb| {
                if theme_menu_open {
                    if let Some(theme_btn) = anchors.theme {
                        let selected = fb.config.theme.clone();
                        fb.draw_dropdown_menu(theme_btn, &theme_items, &selected, body, true);
                    }
                }
                if starship_menu_open {
                    if let Some(starship_btn) = anchors.starship {
                        let selected = fb.config.starship_theme.clone();
                        fb.draw_dropdown_menu(
                            starship_btn,
                            &starship_items,
                            &selected,
                            body,
                            false,
                        );
                    }
                }
            });
        }
    }

    pub(crate) fn draw_settings_reset(
        &mut self,
        y: &mut f32,
        inner_x: f32,
        inner_w: f32,
        clip: Rect,
    ) {
        let s = self.s();
        let msg = self.msg();
        let fg = col(self.colors.fg, 1.0);
        let accent = self.colors.accent;
        let btn_h = 38.0 * s;
        let gap = 10.0 * s;

        let reset_rect = Rect::new(inner_x, *y, inner_w, btn_h);
        let reset_hover = self.hovered(&reset_rect);
        self.bordered(
            reset_rect.x,
            reset_rect.y,
            reset_rect.w,
            reset_rect.h,
            10.0 * s,
            if reset_hover {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            },
            1.0 * s,
            if reset_hover {
                col(accent, 0.4)
            } else {
                self.colors.control_border
            },
        );
        self.text_aligned(
            reset_rect,
            msg.reset_defaults,
            11.5 * s,
            fg,
            FontFamily::Ui,
            false,
            Align::Center,
            Some(clip.tuple()),
        );
        self.register(reset_rect, HitAction::Reset, Some(clip));
        *y += btn_h + gap;
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn slider(
        &mut self,
        y: &mut f32,
        inner_x: f32,
        inner_w: f32,
        label_x: f32,
        rtl: bool,
        label: &str,
        value_text: &str,
        kind: SliderKind,
        value: f32,
        clip: Rect,
        _panel: Rect,
    ) {
        let s = self.s();
        let label_color = col(self.colors.fg, 0.92);
        let size = 11.5 * s;
        let label_w = self.measure_w(label, FontFamily::Ui, size);
        let val_w = self.measure_w(value_text, FontFamily::Ui, size);
        let ly = *y + 1.0 * s;
        if rtl {
            self.text(
                label_x - label_w,
                ly,
                size,
                label_color,
                FontFamily::Ui,
                label,
                false,
                Some(clip.tuple()),
            );
            self.text(
                inner_x,
                ly,
                size,
                self.colors.muted,
                FontFamily::Ui,
                value_text,
                false,
                Some(clip.tuple()),
            );
        } else {
            self.text(
                label_x,
                ly,
                size,
                label_color,
                FontFamily::Ui,
                label,
                false,
                Some(clip.tuple()),
            );
            self.text(
                inner_x + inner_w - val_w,
                ly,
                size,
                self.colors.muted,
                FontFamily::Ui,
                value_text,
                false,
                Some(clip.tuple()),
            );
        }
        let track_y = *y + 24.0 * s;
        let track_h = 4.0 * s;
        let track = Rect::new(inner_x, track_y, inner_w, track_h);
        let (min, max) = kind.range();
        let t = if value.is_finite() && max > min {
            ((value - min) / (max - min)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let full_track = Rect::new(inner_x, track_y - 16.0 * s, inner_w, 36.0 * s);
        self.rounded(
            track.x,
            track.y,
            track.w,
            track.h,
            2.0 * s,
            self.colors.track,
        );
        let fill_w = (track.w * t).max(track.h);
        self.rounded(
            track.x,
            track.y,
            fill_w.min(track.w),
            track.h,
            2.0 * s,
            col(self.colors.accent, 0.95),
        );
        let knob_size = 12.0 * s;
        let knob_min = track.x - knob_size * 0.5 + 2.0 * s;
        let knob_max = (track.right() - knob_size * 0.5 - 2.0 * s).max(knob_min);
        let knob_x = (track.x + track.w * t - knob_size * 0.5).clamp(knob_min, knob_max);
        let knob_y = track.center_y() - knob_size * 0.5;
        self.rounded(
            knob_x,
            knob_y,
            knob_size,
            knob_size,
            knob_size * 0.5,
            col(self.colors.fg, 1.0),
        );
        self.register(full_track, HitAction::Slider(kind), Some(clip));
        *y += 42.0 * s;
    }
}
