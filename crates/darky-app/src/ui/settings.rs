use super::*;

impl<'a> FrameBuilder<'a> {
    pub(crate) fn settings_card(&mut self, x: f32, y: f32, w: f32, h: f32) -> (Rect, Rect) {
        let s = self.s();
        let outer = Rect::new(x, y, w, h);
        self.push_quad(
            Quad::rect(x, y, w, h, self.colors.control_bg)
                .rounded(12.0 * s)
                .bordered(1.0 * s, self.colors.control_border),
        );
        let px = 12.0 * s;
        let py = 12.0 * s;
        let inner = Rect::new(
            x + px,
            y + py,
            (w - 2.0 * px).max(10.0),
            (h - 2.0 * py).max(1.0),
        );
        (inner, outer)
    }

    pub(crate) fn card_heading(
        &mut self,
        x: f32,
        y: f32,
        rtl: bool,
        text: &str,
        size: f32,
        clip: Rect,
    ) {
        let w = self.measure_w(text, FontFamily::Ui, size);
        let tx = if rtl { x - w } else { x };
        self.text(
            tx,
            y,
            size,
            col(self.colors.fg, 0.95),
            FontFamily::Ui,
            text,
            true,
            Some(clip.tuple()),
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn card_hint(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        rtl: bool,
        text: &str,
        size: f32,
        clip: Rect,
    ) {
        let shown = self.elide(text, FontFamily::Ui, size, w);
        let tw = self.measure_w(&shown, FontFamily::Ui, size);
        let tx = if rtl { x - tw } else { x };
        self.text(
            tx,
            y,
            size,
            self.colors.muted,
            FontFamily::Ui,
            &shown,
            false,
            Some(clip.tuple()),
        );
    }

    #[cfg(target_os = "android")]
    fn settings_action_button(&mut self, rect: Rect, label: &str, action: HitAction, clip: Rect) {
        let s = self.s();
        let hover = self.hovered(&rect);
        self.bordered(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            9.0 * s,
            if hover {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            },
            1.0 * s,
            if hover {
                col(self.colors.accent, 0.4)
            } else {
                self.colors.control_border
            },
        );
        let shown = self.elide(
            label,
            FontFamily::Ui,
            11.5 * s,
            (rect.w - 20.0 * s).max(10.0),
        );
        self.text_aligned(
            rect,
            &shown,
            11.5 * s,
            col(self.colors.fg, 1.0),
            FontFamily::Ui,
            false,
            Align::Center,
            Some(clip.tuple()),
        );
        self.register(rect, action, Some(clip));
    }

    fn settings_hint_height(&mut self, text: &str, size: f32, width: f32) -> f32 {
        let lines = self.wrap_text(text, FontFamily::Ui, size, width);
        lines.len() as f32 * size * 1.35
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_settings_hint(
        &mut self,
        anchor_x: f32,
        y: f32,
        width: f32,
        rtl: bool,
        text: &str,
        size: f32,
        clip: Rect,
    ) -> f32 {
        let lines = self.wrap_text(text, FontFamily::Ui, size, width);
        let line_h = size * 1.35;
        let mut cy = y;
        for line in &lines {
            let lw = self.measure_w(line, FontFamily::Ui, size);
            let tx = if rtl { anchor_x - lw } else { anchor_x };
            self.text(
                tx,
                cy,
                size,
                self.colors.muted,
                FontFamily::Ui,
                line,
                false,
                Some(clip.tuple()),
            );
            cy += line_h;
        }
        cy - y
    }

    fn settings_toggle_row_height(&mut self, label: &str, row_w: f32, s: f32) -> f32 {
        let font = 11.0 * s;
        let switch_w = 36.0 * s;
        let pad = 10.0 * s;
        let gap = 10.0 * s;
        let label_w = (row_w - pad * 2.0 - switch_w - gap).max(10.0);
        let lines = self.wrap_text(label, FontFamily::Ui, font, label_w);
        let line_h = font * 1.35;
        (lines.len().max(1) as f32 * line_h + 18.0 * s).max(40.0 * s)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_settings_toggle_row(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        checked: bool,
        action: HitAction,
        clip: Rect,
    ) -> f32 {
        let s = self.s();
        let rtl = self.layout.rtl;
        let font = 11.0 * s;
        let line_h = font * 1.35;
        let switch_w = 36.0 * s;
        let switch_h = 20.0 * s;
        let pad = 10.0 * s;
        let gap = 10.0 * s;
        let label_w = (w - pad * 2.0 - switch_w - gap).max(10.0);
        let lines = self.wrap_text(label, FontFamily::Ui, font, label_w);
        let h = (lines.len().max(1) as f32 * line_h + 18.0 * s).max(40.0 * s);
        let rect = Rect::new(x, y, w, h);
        let hover = self.hovered(&rect);
        self.bordered(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            9.0 * s,
            if hover {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            },
            1.0 * s,
            if checked {
                col(self.colors.accent, 0.45)
            } else {
                self.colors.control_border
            },
        );
        let (switch_x, label_left, label_right) = if rtl {
            (
                rect.x + pad,
                rect.x + pad + switch_w + gap,
                rect.right() - pad,
            )
        } else {
            (
                rect.right() - pad - switch_w,
                rect.x + pad,
                rect.right() - pad - switch_w - gap,
            )
        };
        let switch_y = rect.y + (rect.h - switch_h) * 0.5;
        let track_color = if checked {
            col(self.colors.accent, 0.9)
        } else {
            self.colors.track
        };
        self.rounded(
            switch_x,
            switch_y,
            switch_w,
            switch_h,
            switch_h * 0.5,
            track_color,
        );
        let knob = switch_h - 6.0 * s;
        let knob_x = if checked {
            if rtl {
                switch_x + 3.0 * s
            } else {
                switch_x + switch_w - knob - 3.0 * s
            }
        } else if rtl {
            switch_x + switch_w - knob - 3.0 * s
        } else {
            switch_x + 3.0 * s
        };
        self.rounded(
            knob_x,
            switch_y + 3.0 * s,
            knob,
            knob,
            knob * 0.5,
            col(self.colors.fg, 0.98),
        );
        let text_block_h = lines.len().max(1) as f32 * line_h;
        let mut ty = rect.y + (rect.h - text_block_h) * 0.5;
        for line in &lines {
            let lw = self.measure_w(line, FontFamily::Ui, font);
            let lx = if rtl { label_right - lw } else { label_left };
            self.text(
                lx,
                ty,
                font,
                col(self.colors.fg, 0.94),
                FontFamily::Ui,
                line,
                false,
                Some(clip.tuple()),
            );
            ty += line_h;
        }
        self.register(rect, action, Some(clip));
        h
    }

    fn settings_choice_row_height(&mut self, label: &str, value: &str, row_w: f32, s: f32) -> f32 {
        let font = 11.0 * s;
        let value_size = 10.5 * s;
        let pad = 10.0 * s;
        let gap = 10.0 * s;
        let value_w = (self.measure_w(value, FontFamily::Ui, value_size) + 20.0 * s).max(44.0 * s);
        let label_w = (row_w - pad * 2.0 - value_w - gap).max(10.0);
        let lines = self.wrap_text(label, FontFamily::Ui, font, label_w);
        let line_h = font * 1.35;
        (lines.len().max(1) as f32 * line_h + 18.0 * s).max(40.0 * s)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_settings_choice_row(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        label: &str,
        value: &str,
        action: HitAction,
        clip: Rect,
    ) -> f32 {
        let s = self.s();
        let rtl = self.layout.rtl;
        let font = 11.0 * s;
        let line_h = font * 1.35;
        let value_size = 10.5 * s;
        let pad = 10.0 * s;
        let gap = 10.0 * s;
        let value_w = (self.measure_w(value, FontFamily::Ui, value_size) + 20.0 * s).max(44.0 * s);
        let label_w = (w - pad * 2.0 - value_w - gap).max(10.0);
        let lines = self.wrap_text(label, FontFamily::Ui, font, label_w);
        let h = (lines.len().max(1) as f32 * line_h + 18.0 * s).max(40.0 * s);
        let rect = Rect::new(x, y, w, h);
        let hover = self.hovered(&rect);
        self.bordered(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            9.0 * s,
            if hover {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            },
            1.0 * s,
            self.colors.control_border,
        );
        let pill_h = 24.0 * s;
        let pill_x = if rtl {
            rect.x + pad
        } else {
            rect.right() - pad - value_w
        };
        let pill_y = rect.y + (rect.h - pill_h) * 0.5;
        self.bordered(
            pill_x,
            pill_y,
            value_w,
            pill_h,
            pill_h * 0.5,
            self.colors.accent_bg,
            1.0 * s,
            col(self.colors.accent, 0.4),
        );
        self.text_aligned(
            Rect::new(pill_x, pill_y, value_w, pill_h),
            value,
            value_size,
            col(self.colors.accent, 1.0),
            FontFamily::Ui,
            true,
            Align::Center,
            Some(clip.tuple()),
        );
        let (label_left, label_right) = if rtl {
            (rect.x + pad + value_w + gap, rect.right() - pad)
        } else {
            (rect.x + pad, rect.right() - pad - value_w - gap)
        };
        let text_block_h = lines.len().max(1) as f32 * line_h;
        let mut ty = rect.y + (rect.h - text_block_h) * 0.5;
        for line in &lines {
            let lw = self.measure_w(line, FontFamily::Ui, font);
            let lx = if rtl { label_right - lw } else { label_left };
            self.text(
                lx,
                ty,
                font,
                col(self.colors.fg, 0.94),
                FontFamily::Ui,
                line,
                false,
                Some(clip.tuple()),
            );
            ty += line_h;
        }
        self.register(rect, action, Some(clip));
        h
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn segmented(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rtl: bool,
        options: &[(&str, bool, HitAction)],
        clip: Rect,
    ) {
        let s = self.s();
        let n = options.len();
        if n == 0 {
            return;
        }
        let gap = 4.0 * s;
        let item_w = (w - gap * (n as f32 - 1.0)) / n as f32;
        let accent = self.colors.accent;
        let fg = col(self.colors.fg, 1.0);
        for (idx, (label, active, action)) in options.iter().enumerate() {
            let bx = if rtl {
                x + w - (idx as f32 + 1.0) * item_w - idx as f32 * gap
            } else {
                x + idx as f32 * (item_w + gap)
            };
            let rect = Rect::new(bx, y, item_w, h);
            let hovered = self.hovered(&rect);
            let bg = if *active {
                self.colors.accent_bg
            } else if hovered {
                self.colors.control_bg_hover
            } else {
                [0.0, 0.0, 0.0, 0.0]
            };
            let border = if *active {
                col(accent, 0.6)
            } else {
                self.colors.control_border
            };
            self.bordered(rect.x, rect.y, rect.w, rect.h, 8.0 * s, bg, 1.0 * s, border);
            let shown = self.elide(
                label,
                FontFamily::Ui,
                10.5 * s,
                (item_w - 8.0 * s).max(10.0),
            );
            self.text_aligned(
                rect,
                &shown,
                10.5 * s,
                if *active { col(accent, 1.0) } else { fg },
                FontFamily::Ui,
                *active,
                Align::Center,
                Some(clip.tuple()),
            );
            self.register(rect, action.clone(), Some(clip));
        }
    }

    pub(crate) fn draw_settings(&mut self, panel: Rect) {
        let s = self.s();
        // Dropdown scroll geometry is repopulated by draw_dropdown_menu when a
        // menu is open; clearing here prevents stale hit/scroll rectangles.
        self.ui.dropdown_menu_rect = None;
        self.ui.dropdown_visible = 0;
        self.ui.dropdown_total = 0;
        let c_bg = self.colors.panel_bg;
        let panel_alpha = if self.colors.light { 0.94 } else { 0.92 };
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
            SettingsTab::Appearance => {
                self.draw_settings_appearance(&mut y, inner_x, inner_w, clip, &mut anchors)
            }
            SettingsTab::Terminal => self.draw_settings_terminal(
                &mut y,
                inner_x,
                inner_w,
                clip,
                &mut anchors,
                &starship_label,
                &starship_sub,
                &starship_swatches,
            ),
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
        let tab_w = (track.w - tab_pad * 2.0) / 2.0;
        let tabs = [
            (SettingsTab::Appearance, msg.tab_appearance),
            (SettingsTab::Terminal, msg.tab_terminal),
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
        // their hit boxes win over the controls underneath.
        self.overlay_layer = true;
        if self.ui.theme_menu_open {
            if let Some(theme_btn) = anchors.theme {
                let selected = self.config.theme.clone();
                self.draw_dropdown_menu(theme_btn, &theme_items, &selected, body, true);
            }
        }
        if self.ui.starship_menu_open {
            if let Some(starship_btn) = anchors.starship {
                let selected = self.config.starship_theme.clone();
                self.draw_dropdown_menu(starship_btn, &starship_items, &selected, body, false);
            }
        }
        self.overlay_layer = false;
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_settings_appearance(
        &mut self,
        y: &mut f32,
        inner_x: f32,
        inner_w: f32,
        clip: Rect,
        anchors: &mut SettingsAnchors,
    ) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let lang = self.lang;
        let msg = self.msg();
        let title_size = 11.5 * s;
        let small_size = 9.5 * s;
        let title_h = 16.0 * s;
        let hint_h = small_size * 1.35;
        let seg_h = 34.0 * s;
        let select_h = 40.0 * s;
        let pad_y = 12.0 * s;
        let gap = 12.0 * s;

        // ── Appearance mode ──────────────────────────
        let card_h = pad_y * 2.0 + title_h + 10.0 * s + seg_h + 8.0 * s + hint_h;
        let (card, _outer) = self.settings_card(inner_x, *y, inner_w, card_h);
        let tx = if rtl { card.x + card.w } else { card.x };
        let mut cy = card.y;
        self.card_heading(tx, cy, rtl, msg.appearance_mode, title_size, clip);
        cy += title_h + 10.0 * s;
        let mode_options: Vec<(&str, bool, HitAction)> = MODES
            .iter()
            .map(|id| {
                let label = match *id {
                    "light" => msg.mode_light,
                    "dark" => msg.mode_dark,
                    _ => msg.mode_system,
                };
                (
                    label,
                    self.config.mode == *id,
                    HitAction::Mode((*id).to_string()),
                )
            })
            .collect();
        self.segmented(card.x, cy, card.w, seg_h, rtl, &mode_options, clip);
        cy += seg_h + 8.0 * s;
        self.card_hint(tx, cy, card.w, rtl, msg.mode_hint, small_size, clip);
        *y += card_h + gap;

        // ── Color theme ──────────────────────────────
        let card_h = pad_y * 2.0 + title_h + 10.0 * s + select_h;
        let (card, _outer) = self.settings_card(inner_x, *y, inner_w, card_h);
        let tx = if rtl { card.x + card.w } else { card.x };
        self.card_heading(tx, card.y, rtl, msg.color_theme, title_size, clip);
        let btn_rect = Rect::new(card.x, card.y + title_h + 10.0 * s, card.w, select_h);
        let current_theme_label = theme_label(lang, &self.config.theme, &self.theme.name);
        let current_theme_sub = if self.theme.light {
            msg.theme_light
        } else {
            msg.theme_dark
        };
        let current_theme_swatches = [
            self.theme.background.clone(),
            self.theme.accent.clone(),
            self.theme
                .palette
                .get(2)
                .cloned()
                .unwrap_or_else(|| self.theme.foreground.clone()),
            self.theme.foreground.clone(),
        ];
        self.draw_select_button(
            btn_rect,
            &current_theme_label,
            current_theme_sub,
            &current_theme_swatches,
            self.ui.theme_menu_open,
            clip,
            HitAction::ThemeMenuToggle,
        );
        anchors.theme = Some(btn_rect);
        *y += card_h + gap;

        self.draw_settings_reset(y, inner_x, inner_w, clip);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_settings_terminal(
        &mut self,
        y: &mut f32,
        inner_x: f32,
        inner_w: f32,
        clip: Rect,
        anchors: &mut SettingsAnchors,
        starship_label: &str,
        starship_sub: &str,
        starship_swatches: &[String; 4],
    ) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let lang = self.lang;
        let msg = self.msg();
        let title_size = 11.5 * s;
        let small_size = 9.5 * s;
        let title_h = 16.0 * s;
        let hint_h = small_size * 1.35;
        let select_h = 40.0 * s;
        let slider_h = 42.0 * s;
        let pad_y = 12.0 * s;
        let gap = 12.0 * s;
        let accent = self.colors.accent;

        // ── Typography ───────────────────────────────
        let card_h = pad_y * 2.0 + title_h + 8.0 * s + slider_h * 3.0;
        let (card, _outer) = self.settings_card(inner_x, *y, inner_w, card_h);
        let tx = if rtl { card.x + card.w } else { card.x };
        let mut cy = card.y;
        self.card_heading(tx, cy, rtl, msg.typography, title_size, clip);
        cy += title_h + 8.0 * s;
        self.slider(
            &mut cy,
            card.x,
            card.w,
            tx,
            rtl,
            msg.font_size,
            &fmt_px(lang, self.config.font_size),
            SliderKind::FontSize,
            self.config.font_size,
            clip,
            card,
        );
        self.slider(
            &mut cy,
            card.x,
            card.w,
            tx,
            rtl,
            msg.line_height,
            &fmt_ratio(lang, self.config.line_height),
            SliderKind::LineHeight,
            self.config.line_height,
            clip,
            card,
        );
        self.slider(
            &mut cy,
            card.x,
            card.w,
            tx,
            rtl,
            msg.padding,
            &fmt_px(lang, self.config.padding),
            SliderKind::Padding,
            self.config.padding,
            clip,
            card,
        );
        *y += card_h + gap;

        // ── Terminal behavior ────────────────────────
        {
            let card_w = (inner_w - 24.0 * s).max(10.0);
            let row_gap = 8.0 * s;
            let label_size = 10.5 * s;
            let label_h = label_size * 1.35;
            let seg_h = 34.0 * s;
            let cursor_style = self.config.cursor_style.clone();
            let cursor_blink = self.config.cursor_blink;
            let close_on_exit = self.config.close_on_exit;
            let confirm_paste = self.config.confirm_paste;
            let allow_osc52 = self.config.allow_osc52;
            let restore_session = self.config.restore_session;
            let policy_value = match self.config.osc52_read_policy.as_str() {
                "ask" => msg.osc52_read_ask,
                "on" => msg.osc52_read_on,
                _ => msg.osc52_read_off,
            };
            let blink_h = self.settings_toggle_row_height(msg.cursor_blink, card_w, s);
            let close_h = self.settings_toggle_row_height(msg.close_on_exit, card_w, s);
            let confirm_h = self.settings_toggle_row_height(msg.confirm_paste, card_w, s);
            let allow_h = self.settings_toggle_row_height(msg.allow_osc52, card_w, s);
            let policy_h =
                self.settings_choice_row_height(msg.osc52_read_policy, policy_value, card_w, s);
            let restore_h = self.settings_toggle_row_height(msg.restore_session, card_w, s);
            let restore_hint_h =
                self.settings_hint_height(msg.restore_session_hint, small_size, card_w);
            let card_h = pad_y * 2.0
                + title_h
                + 10.0 * s
                + label_h
                + 6.0 * s
                + seg_h
                + 12.0 * s
                + blink_h
                + row_gap
                + close_h
                + row_gap
                + confirm_h
                + row_gap
                + allow_h
                + row_gap
                + policy_h
                + row_gap
                + restore_h
                + 6.0 * s
                + restore_hint_h;
            let (card, _outer) = self.settings_card(inner_x, *y, inner_w, card_h);
            let tx = if rtl { card.x + card.w } else { card.x };
            let mut cy = card.y;
            self.card_heading(tx, cy, rtl, msg.terminal_section, title_size, clip);
            cy += title_h + 10.0 * s;

            let cursor_label_w = self.measure_w(msg.cursor_style, FontFamily::Ui, label_size);
            let cursor_label_x = if rtl { tx - cursor_label_w } else { tx };
            self.text(
                cursor_label_x,
                cy,
                label_size,
                col(self.colors.fg, 0.9),
                FontFamily::Ui,
                msg.cursor_style,
                false,
                Some(clip.tuple()),
            );
            cy += label_h + 6.0 * s;
            let cursor_options = [
                (
                    msg.cursor_block,
                    cursor_style == "block",
                    HitAction::CursorStyle("block".to_string()),
                ),
                (
                    msg.cursor_bar,
                    cursor_style == "bar",
                    HitAction::CursorStyle("bar".to_string()),
                ),
                (
                    msg.cursor_underline,
                    cursor_style == "underline",
                    HitAction::CursorStyle("underline".to_string()),
                ),
            ];
            self.segmented(card.x, cy, card.w, seg_h, rtl, &cursor_options, clip);
            cy += seg_h + 12.0 * s;

            cy += self.draw_settings_toggle_row(
                card.x,
                cy,
                card.w,
                msg.cursor_blink,
                cursor_blink,
                HitAction::CursorBlinkToggle,
                clip,
            ) + row_gap;
            cy += self.draw_settings_toggle_row(
                card.x,
                cy,
                card.w,
                msg.close_on_exit,
                close_on_exit,
                HitAction::CloseOnExitToggle,
                clip,
            ) + row_gap;
            cy += self.draw_settings_toggle_row(
                card.x,
                cy,
                card.w,
                msg.confirm_paste,
                confirm_paste,
                HitAction::ConfirmPasteToggle,
                clip,
            ) + row_gap;
            cy += self.draw_settings_toggle_row(
                card.x,
                cy,
                card.w,
                msg.allow_osc52,
                allow_osc52,
                HitAction::AllowOsc52Toggle,
                clip,
            ) + row_gap;
            cy += self.draw_settings_choice_row(
                card.x,
                cy,
                card.w,
                msg.osc52_read_policy,
                policy_value,
                HitAction::Osc52ReadPolicyToggle,
                clip,
            ) + row_gap;
            cy += self.draw_settings_toggle_row(
                card.x,
                cy,
                card.w,
                msg.restore_session,
                restore_session,
                HitAction::RestoreSessionToggle,
                clip,
            );
            cy += 6.0 * s;
            let _ = self.draw_settings_hint(
                tx,
                cy,
                card.w,
                rtl,
                msg.restore_session_hint,
                small_size,
                clip,
            );
            *y += card_h + gap;
        }

        // ── Shell (Android guest) ────────────────────
        #[cfg(target_os = "android")]
        {
            let shell_notice = if self.ui.shell_installing {
                Some((msg.shell_installing.to_string(), false))
            } else {
                self.ui.shell_notice.clone()
            };
            let notice_h = if shell_notice.is_some() {
                6.0 * s + hint_h
            } else {
                0.0
            };
            let card_h = pad_y * 2.0 + title_h + 10.0 * s + select_h + 8.0 * s + hint_h + notice_h;
            let (card, _outer) = self.settings_card(inner_x, *y, inner_w, card_h);
            let tx = if rtl { card.x + card.w } else { card.x };
            let mut cy = card.y;
            self.card_heading(tx, cy, rtl, msg.shell, title_size, clip);
            cy += title_h + 10.0 * s;
            let current_shell =
                crate::integrations::shell_id_from_path(&self.config.shell).unwrap_or("bash");
            let shell_options = [
                (
                    msg.shell_bash,
                    current_shell == "bash",
                    HitAction::ShellPick("bash".to_string()),
                ),
                (
                    msg.shell_zsh,
                    current_shell == "zsh",
                    HitAction::ShellPick("zsh".to_string()),
                ),
                (
                    msg.shell_fish,
                    current_shell == "fish",
                    HitAction::ShellPick("fish".to_string()),
                ),
            ];
            self.segmented(card.x, cy, card.w, select_h, rtl, &shell_options, clip);
            cy += select_h + 8.0 * s;
            self.card_hint(tx, cy, card.w, rtl, msg.shell_hint, small_size, clip);
            cy += hint_h;
            if let Some((text, is_error)) = shell_notice {
                cy += 6.0 * s;
                let color = if is_error {
                    [0.95, 0.5, 0.5, 1.0]
                } else {
                    col(accent, 1.0)
                };
                let shown = self.elide(&text, FontFamily::Ui, small_size, card.w);
                let tw = self.measure_w(&shown, FontFamily::Ui, small_size);
                let nx = if rtl { card.x + card.w - tw } else { card.x };
                self.text(
                    nx,
                    cy,
                    small_size,
                    color,
                    FontFamily::Ui,
                    &shown,
                    false,
                    Some(clip.tuple()),
                );
            }
            *y += card_h + gap;
        }

        // ── Starship theme ───────────────────────────
        let notice = self.ui.settings_notice.clone();
        let notice_h = if notice.is_some() {
            6.0 * s + hint_h
        } else {
            0.0
        };
        let card_h = pad_y * 2.0 + title_h + 10.0 * s + select_h + 8.0 * s + hint_h + notice_h;
        let (card, _outer) = self.settings_card(inner_x, *y, inner_w, card_h);
        let tx = if rtl { card.x + card.w } else { card.x };
        let mut cy = card.y;
        self.card_heading(tx, cy, rtl, msg.starship, title_size, clip);
        cy += title_h + 10.0 * s;
        let starship_btn = Rect::new(card.x, cy, card.w, select_h);
        self.draw_select_button(
            starship_btn,
            starship_label,
            starship_sub,
            starship_swatches,
            self.ui.starship_menu_open,
            clip,
            HitAction::StarshipMenuToggle,
        );
        anchors.starship = Some(starship_btn);
        cy += select_h + 8.0 * s;
        self.card_hint(tx, cy, card.w, rtl, msg.starship_hint, small_size, clip);
        cy += hint_h;
        if let Some((text, is_error)) = notice {
            cy += 6.0 * s;
            let color = if is_error {
                [0.95, 0.5, 0.5, 1.0]
            } else {
                col(accent, 1.0)
            };
            let shown = self.elide(&text, FontFamily::Ui, small_size, card.w);
            let tw = self.measure_w(&shown, FontFamily::Ui, small_size);
            let nx = if rtl { card.x + card.w - tw } else { card.x };
            self.text(
                nx,
                cy,
                small_size,
                color,
                FontFamily::Ui,
                &shown,
                false,
                Some(clip.tuple()),
            );
        }
        *y += card_h + gap;

        // ── Android rootfs & storage essentials ───────
        #[cfg(target_os = "android")]
        {
            let reset_label = if self.ui.android_reset_confirm {
                msg.android_reset_rootfs_confirm
            } else {
                msg.android_reset_rootfs
            };
            let backup_label = if self.ui.android_backup_running {
                msg.android_backup_running
            } else {
                msg.android_backup_rootfs
            };
            let restore_label = if self.ui.android_restore_confirm {
                msg.android_restore_rootfs_confirm
            } else {
                msg.android_restore_rootfs
            };
            let usage_label = match self.ui.android_rootfs_usage {
                Some(bytes) => format!(
                    "{}  ·  {}",
                    msg.android_rootfs_usage,
                    crate::rootfs_util::format_storage_size(bytes)
                ),
                None => msg.android_rootfs_usage.to_string(),
            };
            let actions: Vec<(String, HitAction)> = vec![
                (usage_label, HitAction::AndroidRootfsUsage),
                (backup_label.to_string(), HitAction::AndroidBackupRootfs),
                (restore_label.to_string(), HitAction::AndroidRestoreRootfs),
                (
                    msg.android_grant_storage.to_string(),
                    HitAction::AndroidGrantStorage,
                ),
                (reset_label.to_string(), HitAction::AndroidResetRootfs),
            ];
            let btn_h = 34.0 * s;
            let btn_gap = 6.0 * s;
            let card_h = pad_y * 2.0
                + title_h
                + 10.0 * s
                + actions.len() as f32 * btn_h
                + actions.len().saturating_sub(1) as f32 * btn_gap;
            let (card, _outer) = self.settings_card(inner_x, *y, inner_w, card_h);
            let tx = if rtl { card.x + card.w } else { card.x };
            let mut cy = card.y;
            self.card_heading(tx, cy, rtl, msg.android_section, title_size, clip);
            cy += title_h + 10.0 * s;
            for (label, action) in actions {
                let rect = Rect::new(card.x, cy, card.w, btn_h);
                self.settings_action_button(rect, &label, action, clip);
                cy += btn_h + btn_gap;
            }
            *y += card_h + gap;
        }

        // ── Android background & maintenance ──────────
        #[cfg(target_os = "android")]
        {
            let card_w = (inner_w - 24.0 * s).max(10.0);
            let btn_h = 34.0 * s;
            let btn_gap = 6.0 * s;
            let guide_hint_h =
                self.settings_hint_height(msg.android_guide_hint, small_size, card_w);
            let boot_label = if self.ui.android_boot_enabled {
                msg.android_boot_disable
            } else {
                msg.android_boot_enable
            };
            let card_h = pad_y * 2.0
                + title_h
                + 10.0 * s
                + btn_h
                + 6.0 * s
                + guide_hint_h
                + 12.0 * s
                + btn_h
                + btn_gap
                + btn_h
                + btn_gap
                + btn_h;
            let (card, _outer) = self.settings_card(inner_x, *y, inner_w, card_h);
            let tx = if rtl { card.x + card.w } else { card.x };
            let mut cy = card.y;
            self.card_heading(tx, cy, rtl, msg.android_guide_title, title_size, clip);
            cy += title_h + 10.0 * s;
            self.settings_action_button(
                Rect::new(card.x, cy, card.w, btn_h),
                msg.android_guide_open,
                HitAction::AndroidGuide,
                clip,
            );
            cy += btn_h + 6.0 * s;
            cy += self.draw_settings_hint(
                tx,
                cy,
                card.w,
                rtl,
                msg.android_guide_hint,
                small_size,
                clip,
            );
            cy += 12.0 * s;
            self.settings_action_button(
                Rect::new(card.x, cy, card.w, btn_h),
                boot_label,
                HitAction::AndroidBootToggle,
                clip,
            );
            cy += btn_h + btn_gap;
            self.settings_action_button(
                Rect::new(card.x, cy, card.w, btn_h),
                msg.android_diagnostics,
                HitAction::AndroidDiagnostics,
                clip,
            );
            cy += btn_h + btn_gap;
            self.settings_action_button(
                Rect::new(card.x, cy, card.w, btn_h),
                msg.android_ignore_battery,
                HitAction::AndroidIgnoreBattery,
                clip,
            );
            *y += card_h + gap;
        }

        // ── Android remote control ────────────────────
        #[cfg(target_os = "android")]
        {
            let card_w = (inner_w - 24.0 * s).max(10.0);
            let btn_h = 34.0 * s;
            let btn_gap = 6.0 * s;
            let rc_enabled = self.ui.android_rc_enabled;
            let token = self.ui.android_rc_token.clone();
            let rc_hint_h = self.settings_hint_height(msg.android_rc_hint, small_size, card_w);
            if rc_enabled {
                let token_hint_h =
                    self.settings_hint_height(msg.android_rc_token_hint, small_size, card_w);
                let token_box_h = 38.0 * s;
                let card_h = pad_y * 2.0
                    + title_h
                    + 10.0 * s
                    + rc_hint_h
                    + 8.0 * s
                    + token_hint_h
                    + 8.0 * s
                    + token_box_h
                    + 10.0 * s
                    + btn_h * 3.0
                    + btn_gap * 2.0;
                let (card, _outer) = self.settings_card(inner_x, *y, inner_w, card_h);
                let tx = if rtl { card.x + card.w } else { card.x };
                let mut cy = card.y;
                self.card_heading(tx, cy, rtl, msg.android_rc_section, title_size, clip);
                cy += title_h + 10.0 * s;
                cy += self.draw_settings_hint(
                    tx,
                    cy,
                    card.w,
                    rtl,
                    msg.android_rc_hint,
                    small_size,
                    clip,
                );
                cy += 8.0 * s;
                cy += self.draw_settings_hint(
                    tx,
                    cy,
                    card.w,
                    rtl,
                    msg.android_rc_token_hint,
                    small_size,
                    clip,
                );
                cy += 8.0 * s;
                let token_rect = Rect::new(card.x, cy, card.w, token_box_h);
                self.bordered(
                    token_rect.x,
                    token_rect.y,
                    token_rect.w,
                    token_rect.h,
                    9.0 * s,
                    self.colors.control_bg,
                    1.0 * s,
                    self.colors.control_border,
                );
                let (token_text, token_color) = if token.is_empty() {
                    (msg.android_rc_disabled.to_string(), self.colors.muted)
                } else {
                    (token, col(self.colors.fg, 0.98))
                };
                let shown = self.elide(
                    &token_text,
                    FontFamily::Mono,
                    10.5 * s,
                    (token_rect.w - 20.0 * s).max(10.0),
                );
                self.text_aligned(
                    token_rect,
                    &shown,
                    10.5 * s,
                    token_color,
                    FontFamily::Mono,
                    false,
                    Align::Center,
                    Some(clip.tuple()),
                );
                cy += token_box_h + 10.0 * s;
                self.settings_action_button(
                    Rect::new(card.x, cy, card.w, btn_h),
                    msg.android_rc_copy,
                    HitAction::AndroidRcCopy,
                    clip,
                );
                cy += btn_h + btn_gap;
                self.settings_action_button(
                    Rect::new(card.x, cy, card.w, btn_h),
                    msg.android_rc_regenerate,
                    HitAction::AndroidRcRegenerate,
                    clip,
                );
                cy += btn_h + btn_gap;
                self.settings_action_button(
                    Rect::new(card.x, cy, card.w, btn_h),
                    msg.android_rc_disable,
                    HitAction::AndroidRcDisable,
                    clip,
                );
                *y += card_h + gap;
            } else {
                let card_h = pad_y * 2.0 + title_h + 10.0 * s + rc_hint_h + 8.0 * s + btn_h;
                let (card, _outer) = self.settings_card(inner_x, *y, inner_w, card_h);
                let tx = if rtl { card.x + card.w } else { card.x };
                let mut cy = card.y;
                self.card_heading(tx, cy, rtl, msg.android_rc_section, title_size, clip);
                cy += title_h + 10.0 * s;
                cy += self.draw_settings_hint(
                    tx,
                    cy,
                    card.w,
                    rtl,
                    msg.android_rc_hint,
                    small_size,
                    clip,
                );
                cy += 8.0 * s;
                self.settings_action_button(
                    Rect::new(card.x, cy, card.w, btn_h),
                    msg.android_rc_enable,
                    HitAction::AndroidRcEnable,
                    clip,
                );
                *y += card_h + gap;
            }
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
    pub(crate) fn draw_select_button(
        &mut self,
        rect: Rect,
        label: &str,
        sub: &str,
        swatches: &[String; 4],
        open: bool,
        clip: Rect,
        action: HitAction,
    ) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let hovered = self.hovered(&rect);
        let bg = if open {
            self.colors.accent_bg
        } else if hovered {
            self.colors.control_bg_hover
        } else {
            self.colors.control_bg
        };
        let border = if open {
            col(self.colors.accent, 0.6)
        } else {
            self.colors.control_border
        };
        self.bordered(rect.x, rect.y, rect.w, rect.h, 9.0 * s, bg, 1.0 * s, border);

        let sw_w = 7.0 * s;
        let sw_h = 18.0 * s;
        let sw_total = sw_w * 4.0;
        let sw_x = if rtl {
            rect.right() - 10.0 * s - sw_total
        } else {
            rect.x + 10.0 * s
        };
        let sw_y = rect.y + (rect.h - sw_h) * 0.5;
        for (i, color) in swatches.iter().enumerate() {
            self.quad(sw_x + i as f32 * sw_w, sw_y, sw_w, sw_h, rgba(color, 1.0));
        }
        self.push_quad(
            Quad::rect(sw_x, sw_y, sw_total, sw_h, [0.0; 4])
                .rounded(4.0 * s)
                .bordered(1.0 * s, self.colors.control_border),
        );
        let chev_rect = Rect::new(
            if rtl {
                rect.x + 6.0 * s
            } else {
                rect.right() - 24.0 * s
            },
            rect.y,
            18.0 * s,
            rect.h,
        );
        let text_x = if rtl {
            chev_rect.right() + 4.0 * s
        } else {
            sw_x + sw_total + 8.0 * s
        };
        let text_right = if rtl {
            sw_x - 8.0 * s
        } else {
            chev_rect.x - 4.0 * s
        };
        let text_w = (text_right - text_x).max(0.0);
        let display = format!("{label}  ·  {sub}");
        let shown = self.elide(&display, FontFamily::Ui, 11.5 * s, text_w);
        let text_clip = Rect::new(text_x, rect.y, text_w.max(0.0), rect.h).intersect(&clip);
        self.text_aligned(
            Rect::new(text_x, rect.y, text_w, rect.h),
            &shown,
            11.5 * s,
            col(self.colors.fg, 1.0),
            FontFamily::Ui,
            false,
            if rtl { Align::End } else { Align::Start },
            text_clip.map(|r| r.tuple()).or(Some(clip.tuple())),
        );
        self.text_aligned(
            chev_rect,
            if open { "▴" } else { "▾" },
            10.0 * s,
            self.colors.muted,
            FontFamily::Ui,
            false,
            Align::Center,
            Some(clip.tuple()),
        );
        self.register(rect, action, Some(clip));
    }

    pub(crate) fn draw_dropdown_menu(
        &mut self,
        button: Rect,
        items: &[DropdownItem],
        selected: &str,
        body: Rect,
        is_theme: bool,
    ) {
        if items.is_empty() {
            return;
        }
        let s = self.s();
        let rtl = self.layout.rtl;
        let menu = dropdown_menu_rect(button, items.len(), body, s);
        let pad = DROPDOWN_MENU_PAD * s;
        let item_h = DROPDOWN_ITEM_HEIGHT * s;
        let visible = dropdown_visible_items(menu, items.len(), s);
        let max_scroll = items.len().saturating_sub(visible);
        if self.ui.dropdown_scroll > max_scroll {
            self.ui.dropdown_scroll = max_scroll;
        }
        let scroll = self.ui.dropdown_scroll;
        self.ui.dropdown_visible = visible;
        self.ui.dropdown_total = items.len();
        self.ui.dropdown_menu_rect = Some(menu);
        let content = Rect::new(
            menu.x + pad,
            menu.y + pad,
            (menu.w - pad * 2.0).max(1.0),
            (menu.h - pad * 2.0).max(0.0),
        );
        self.quad_clip = Some(body);
        let menu_bg = mix_rgb(self.colors.panel_bg, [0, 0, 0], 0.18);
        self.push_quad(
            Quad::rect(menu.x, menu.y, menu.w, menu.h, col(menu_bg, 1.0))
                .rounded(10.0 * s)
                .bordered(1.0 * s, self.colors.control_border),
        );
        // Swallow clicks on the menu padding so they cannot reach the
        // controls painted underneath the dropdown.
        self.register(menu, HitAction::Noop, Some(body));
        let clip_tuple = content.tuple();
        for (idx, item) in items.iter().enumerate().skip(scroll).take(visible) {
            let rect = Rect::new(
                menu.x + pad,
                menu.y + pad + (idx - scroll) as f32 * item_h,
                (menu.w - pad * 2.0).max(1.0),
                item_h,
            );
            let selected_item = item.id == selected;
            let hovered = self.hovered(&rect);
            if selected_item {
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
            let sw_w = 7.0 * s;
            let sw_h = 16.0 * s;
            let sw_total = sw_w * 4.0;
            let sw_x = if rtl {
                rect.right() - 8.0 * s - sw_total
            } else {
                rect.x + 8.0 * s
            };
            let sw_y = rect.y + (rect.h - sw_h) * 0.5;
            for (i, color) in item.swatches.iter().enumerate() {
                self.quad(sw_x + i as f32 * sw_w, sw_y, sw_w, sw_h, rgba(color, 1.0));
            }
            let check_w = 18.0 * s;
            let check_rect = Rect::new(
                if rtl {
                    rect.x + 4.0 * s
                } else {
                    rect.right() - 4.0 * s - check_w
                },
                rect.y,
                check_w,
                rect.h,
            );
            let text_x = if rtl {
                check_rect.right() + 4.0 * s
            } else {
                sw_x + sw_total + 8.0 * s
            };
            let text_right = if rtl {
                sw_x - 8.0 * s
            } else {
                check_rect.x - 4.0 * s
            };
            let text_w = (text_right - text_x).max(0.0);
            let display = format!("{}  ·  {}", item.label, item.sub);
            let shown = self.elide(&display, FontFamily::Ui, 11.0 * s, text_w);
            self.text_aligned(
                Rect::new(text_x, rect.y, text_w, rect.h),
                &shown,
                11.0 * s,
                if selected_item {
                    col(self.colors.accent, 1.0)
                } else {
                    col(self.colors.fg, 1.0)
                },
                FontFamily::Ui,
                selected_item,
                if rtl { Align::End } else { Align::Start },
                Some(clip_tuple),
            );
            if selected_item {
                self.text_aligned(
                    check_rect,
                    "✓",
                    11.0 * s,
                    col(self.colors.accent, 1.0),
                    FontFamily::Ui,
                    true,
                    Align::Center,
                    Some(clip_tuple),
                );
            }
            let action = if is_theme {
                HitAction::Theme(item.id.clone())
            } else {
                HitAction::StarshipPick(item.id.clone())
            };
            self.register(rect, action, Some(content));
        }
        if max_scroll > 0 {
            let track_w = 3.0 * s;
            let track_x = if rtl {
                menu.x + pad
            } else {
                menu.right() - pad - track_w
            };
            let track_h = content.h.max(0.0);
            if track_h > 0.0 {
                let thumb_h =
                    (track_h * visible as f32 / items.len() as f32).max((18.0 * s).min(track_h));
                let progress = scroll as f32 / max_scroll as f32;
                let thumb_y = content.y + (track_h - thumb_h) * progress;
                self.rounded(
                    track_x,
                    content.y,
                    track_w,
                    track_h,
                    track_w * 0.5,
                    [
                        self.colors.muted[0],
                        self.colors.muted[1],
                        self.colors.muted[2],
                        0.18,
                    ],
                );
                self.rounded(
                    track_x,
                    thumb_y,
                    track_w,
                    thumb_h,
                    track_w * 0.5,
                    [
                        self.colors.muted[0],
                        self.colors.muted[1],
                        self.colors.muted[2],
                        0.65,
                    ],
                );
            }
        }
        self.quad_clip = None;
    }

    pub(crate) fn draw_dialog_button(
        &mut self,
        rect: Rect,
        label: &str,
        primary: bool,
        action: HitAction,
    ) {
        let s = self.s();
        let hovered = self.hovered(&rect);
        let (bg, border, fg) = if primary {
            (
                col(self.colors.accent, if hovered { 0.30 } else { 0.18 }),
                col(self.colors.accent, 0.6),
                col(self.colors.accent, 1.0),
            )
        } else {
            (
                if hovered {
                    self.colors.control_bg_hover
                } else {
                    self.colors.control_bg
                },
                self.colors.control_border,
                col(self.colors.fg, 0.96),
            )
        };
        self.bordered(rect.x, rect.y, rect.w, rect.h, 9.0 * s, bg, 1.0 * s, border);
        let shown = self.elide(
            label,
            FontFamily::Ui,
            11.5 * s,
            (rect.w - 12.0 * s).max(10.0),
        );
        self.text_aligned(
            rect,
            &shown,
            11.5 * s,
            fg,
            FontFamily::Ui,
            primary,
            Align::Center,
            None,
        );
        self.register(rect, action, None);
    }

    #[cfg(target_os = "android")]
    pub(crate) fn draw_guest_setup_modal(
        &mut self,
        full: Rect,
        setup: crate::android::GuestSetupView,
    ) {
        let s = self.s();
        let c = self.colors;
        let msg = self.msg();
        let rtl = self.layout.rtl;
        self.quad_clip = None;
        self.quad(full.x, full.y, full.w, full.h, [0.0, 0.0, 0.0, 0.72]);
        self.register(full, HitAction::Noop, None);

        let safe = self.modal_safe_rect();
        let pad = 20.0 * s;
        let card_w = (430.0 * s).min((safe.w - 24.0 * s).max(180.0));
        let content_w = (card_w - 2.0 * pad).max(60.0);
        let body_size = 11.0 * s;
        let line_h = body_size * 1.4;
        let failed = setup.error.is_some();
        let title = if failed {
            msg.android_setup_failed
        } else {
            msg.android_setup_title
        };
        let error_lines = setup
            .error
            .as_deref()
            .map(|err| self.wrap_text(err, FontFamily::Ui, body_size, content_w))
            .unwrap_or_default();
        let hint_lines = if failed {
            Vec::new()
        } else {
            self.wrap_text(msg.android_setup_hint, FontFamily::Ui, body_size, content_w)
        };
        let text_h = line_h * (error_lines.len().max(hint_lines.len()) as f32);
        let bar_h = 12.0 * s;
        let btn_h = 34.0 * s;
        let max_card_h = (safe.h - 24.0 * s).max(1.0);
        let card_h = (pad
            + 24.0 * s
            + line_h
            + 10.0 * s
            + text_h
            + 16.0 * s
            + if failed { btn_h + 12.0 * s } else { bar_h }
            + pad)
            .min(max_card_h);
        let card = Rect::new(
            safe.x + (safe.w - card_w).max(0.0) * 0.5,
            safe.y + (safe.h - card_h).max(0.0) * 0.5,
            card_w,
            card_h,
        );
        let card_bg = mix_rgb(c.panel_bg, [0, 0, 0], 0.12);
        self.bordered(
            card.x,
            card.y,
            card.w,
            card.h,
            14.0 * s,
            col(card_bg, 1.0),
            1.0 * s,
            col(c.fg, 0.14),
        );
        self.register(card, HitAction::Noop, None);

        let x = card.x + pad;
        let clip = Some((
            card.x + 4.0 * s,
            card.y,
            card.right() - 4.0 * s,
            card.bottom() - 4.0 * s,
        ));
        let align = if rtl { Align::End } else { Align::Start };
        let mut y = card.y + pad;
        self.text_aligned(
            Rect::new(x, y, content_w, 22.0 * s),
            title,
            15.0 * s,
            if failed {
                col(c.accent, 1.0)
            } else {
                col(c.fg, 1.0)
            },
            FontFamily::Ui,
            true,
            align,
            clip,
        );
        y += 24.0 * s;
        let status = if failed {
            String::new()
        } else {
            format!(
                "{}  {}%",
                msg.android_setup_progress,
                (setup.progress * 100.0).round() as i32
            )
        };
        if !status.is_empty() {
            self.text_aligned(
                Rect::new(x, y, content_w, line_h),
                &status,
                body_size,
                col(c.fg, 0.86),
                FontFamily::Ui,
                false,
                align,
                clip,
            );
            y += line_h + 10.0 * s;
        } else {
            y += 6.0 * s;
        }
        if failed {
            let button_y = card.bottom() - pad - btn_h;
            let error_clip = (
                card.x + 4.0 * s,
                y,
                card.right() - 4.0 * s,
                (button_y - 8.0 * s).max(y),
            );
            for line in &error_lines {
                if y + line_h > error_clip.3 + 0.5 {
                    break;
                }
                self.text_aligned(
                    Rect::new(x, y, content_w, line_h),
                    line,
                    body_size,
                    col(c.fg, 0.78),
                    FontFamily::Ui,
                    false,
                    align,
                    Some(error_clip),
                );
                y += line_h;
            }
            let show_cancel_restore = setup.restore_pending;
            let button_gap = 8.0 * s;
            let button_w = if show_cancel_restore {
                ((content_w - button_gap) * 0.5).min(180.0 * s)
            } else {
                content_w.min(180.0 * s)
            };
            let button_x = if rtl { x + content_w - button_w } else { x };
            let btn = Rect::new(button_x, button_y, button_w, btn_h);
            self.draw_dialog_button(
                btn,
                msg.android_setup_retry,
                true,
                HitAction::GuestSetupRetry,
            );
            if show_cancel_restore {
                let cancel_x = if rtl {
                    button_x - button_gap - button_w
                } else {
                    button_x + button_w + button_gap
                };
                let cancel_btn = Rect::new(cancel_x, button_y, button_w, btn_h);
                self.draw_dialog_button(
                    cancel_btn,
                    msg.android_setup_cancel_restore,
                    false,
                    HitAction::GuestSetupCancelRestore,
                );
            }
        } else {
            let bar_y = card.bottom() - pad - bar_h;
            let hint_clip = (
                card.x + 4.0 * s,
                y,
                card.right() - 4.0 * s,
                (bar_y - 8.0 * s).max(y),
            );
            for line in &hint_lines {
                if y + line_h > hint_clip.3 + 0.5 {
                    break;
                }
                self.text_aligned(
                    Rect::new(x, y, content_w, line_h),
                    line,
                    body_size,
                    col(c.fg, 0.72),
                    FontFamily::Ui,
                    false,
                    align,
                    Some(hint_clip),
                );
                y += line_h;
            }
            let bar = Rect::new(x, bar_y, content_w, bar_h);
            self.bordered(
                bar.x,
                bar.y,
                bar.w,
                bar.h,
                bar_h * 0.5,
                col(c.fg, 0.10),
                1.0 * s,
                col(c.fg, 0.16),
            );
            let frac = setup.progress.clamp(0.0, 1.0);
            if frac > 0.0 {
                let fill_w = (bar.w * frac).max(bar.h);
                let fill = if rtl {
                    Rect::new(bar.right() - fill_w, bar.y, fill_w, bar.h)
                } else {
                    Rect::new(bar.x, bar.y, fill_w, bar.h)
                };
                self.quad(fill.x, fill.y, fill.w, fill.h, col(c.accent, 0.85));
            }
        }
    }

    pub(crate) fn draw_android_help_modal(&mut self, full: Rect) {
        let s = self.s();
        let c = self.colors;
        let msg = self.msg();
        let rtl = self.layout.rtl;
        self.quad_clip = None;
        self.quad(full.x, full.y, full.w, full.h, [0.0, 0.0, 0.0, 0.46]);
        self.register(full, HitAction::Noop, None);

        let safe = self.modal_safe_rect();
        let pad = 18.0 * s;
        let card_w = (440.0 * s).min((safe.w - 24.0 * s).max(180.0));
        let content_w = (card_w - 2.0 * pad).max(60.0);
        let title_size = 15.0 * s;
        let body_size = 11.0 * s;
        let line_h = body_size * 1.35;
        let paragraph_gap = 6.0 * s;
        let btn_h = 34.0 * s;
        let btn_gap = 8.0 * s;

        let intro = self.wrap_text(
            msg.android_guide_intro,
            FontFamily::Ui,
            body_size,
            content_w,
        );
        let step1 = self.wrap_text(
            msg.android_guide_battery,
            FontFamily::Ui,
            body_size,
            content_w,
        );
        let step2 = self.wrap_text(
            msg.android_guide_phantom,
            FontFamily::Ui,
            body_size,
            content_w,
        );
        let step3 = self.wrap_text(
            msg.android_guide_notifications,
            FontFamily::Ui,
            body_size,
            content_w,
        );
        let mut content_h = 28.0 * s;
        for lines in [&intro, &step1, &step2, &step3] {
            content_h += lines.len() as f32 * line_h + paragraph_gap;
        }
        let buttons_h = btn_h * 2.0 + btn_gap;
        let card_h = (pad + content_h + buttons_h + pad).min((safe.h - 16.0 * s).max(1.0));
        let card = Rect::new(
            safe.x + (safe.w - card_w).max(0.0) * 0.5,
            safe.y + (safe.h - card_h).max(0.0) * 0.5,
            card_w,
            card_h,
        );
        let card_bg = mix_rgb(c.panel_bg, [0, 0, 0], 0.12);
        self.bordered(
            card.x,
            card.y,
            card.w,
            card.h,
            14.0 * s,
            col(card_bg, 1.0),
            1.0 * s,
            col(c.fg, 0.14),
        );
        self.register(card, HitAction::Noop, None);

        let content_x = card.x + pad;
        let content_clip = Some((
            card.x + 4.0 * s,
            card.y,
            card.right() - 4.0 * s,
            card.bottom() - pad - buttons_h,
        ));
        let align = if rtl { Align::End } else { Align::Start };
        let mut y = card.y + pad;
        self.text_aligned(
            Rect::new(content_x, y, content_w, 24.0 * s),
            msg.android_guide_title,
            title_size,
            col(c.fg, 1.0),
            FontFamily::Ui,
            true,
            align,
            content_clip,
        );
        y += 28.0 * s;
        for (lines, color) in [
            (&intro, col(c.fg, 0.82)),
            (&step1, col(c.fg, 0.96)),
            (&step2, col(c.fg, 0.96)),
            (&step3, col(c.fg, 0.96)),
        ] {
            for line in lines {
                self.text_aligned(
                    Rect::new(content_x, y, content_w, line_h),
                    line,
                    body_size,
                    color,
                    FontFamily::Ui,
                    false,
                    align,
                    content_clip,
                );
                y += line_h;
            }
            y += paragraph_gap;
        }

        let btn_w = (content_w - btn_gap) * 0.5;
        let (start_x, end_x) = if rtl {
            (content_x + btn_w + btn_gap, content_x)
        } else {
            (content_x, content_x + btn_w + btn_gap)
        };
        let row1_y = card.bottom() - pad - buttons_h;
        let row2_y = row1_y + btn_h + btn_gap;
        self.draw_dialog_button(
            Rect::new(start_x, row1_y, btn_w, btn_h),
            msg.android_guide_app_settings,
            false,
            HitAction::AndroidOpenAppSettings,
        );
        self.draw_dialog_button(
            Rect::new(end_x, row1_y, btn_w, btn_h),
            msg.android_guide_dev_options,
            false,
            HitAction::AndroidOpenDeveloperSettings,
        );
        self.draw_dialog_button(
            Rect::new(start_x, row2_y, btn_w, btn_h),
            msg.android_guide_allow_notifications,
            true,
            HitAction::AndroidAllowNotifications,
        );
        self.draw_dialog_button(
            Rect::new(end_x, row2_y, btn_w, btn_h),
            msg.android_guide_close,
            false,
            HitAction::AndroidGuideClose,
        );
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
        let full_track = Rect::new(inner_x, track_y - 8.0 * s, inner_w, 20.0 * s);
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
