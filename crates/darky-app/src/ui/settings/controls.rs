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

    /// Collapsible settings card with a clickable header row. Returns the
    /// inner content rect, the y offset where expanded body content starts,
    /// and the total outer card height.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn settings_section_card(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        summary: &str,
        expanded: bool,
        action: HitAction,
        body_h: f32,
        clip: Rect,
    ) -> (Rect, f32, f32) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let pad_y = 12.0 * s;
        let header_h = 32.0 * s;
        let header_gap = if expanded { 10.0 * s } else { 0.0 };
        let card_h = pad_y * 2.0
            + header_h
            + header_gap
            + if expanded { body_h } else { 0.0 };
        let (card, _outer) = self.settings_card(x, y, w, card_h);
        let header = Rect::new(card.x, card.y, card.w, header_h);
        let hit_rect = Rect::new(
            card.x - 12.0 * s,
            card.y - pad_y,
            card.w + 24.0 * s,
            header_h + pad_y,
        );
        if self.hovered(&hit_rect) {
            self.rounded(
                header.x,
                header.y,
                header.w,
                header.h,
                8.0 * s,
                self.colors.control_bg_hover,
            );
        }

        let title_size = 11.5 * s;
        let summary_size = 9.5 * s;
        let chev_w = 16.0 * s;
        let gap = 6.0 * s;
        let chev_rect = if rtl {
            Rect::new(header.x, header.y, chev_w, header.h)
        } else {
            Rect::new(header.right() - chev_w, header.y, chev_w, header.h)
        };
        let content_left = if rtl {
            chev_rect.right() + gap
        } else {
            header.x
        };
        let content_right = if rtl {
            header.right()
        } else {
            chev_rect.x - gap
        };
        let content_w = (content_right - content_left).max(10.0);

        let summary_limit = if summary.is_empty() {
            0.0
        } else {
            (content_w * 0.42).max(0.0)
        };
        let summary_shown = self.elide(summary, FontFamily::Ui, summary_size, summary_limit);
        let summary_w = if summary.is_empty() {
            0.0
        } else {
            self.measure_w(&summary_shown, FontFamily::Ui, summary_size)
        };
        let summary_gap = if summary.is_empty() { 0.0 } else { 8.0 * s };
        let title_limit = (content_w - summary_w - summary_gap).max(10.0);
        let title_shown = self.elide(title, FontFamily::Ui, title_size, title_limit);
        let title_w = self.measure_w(&title_shown, FontFamily::Ui, title_size);
        let (title_x, summary_x) = if rtl {
            (content_right - title_w, content_left)
        } else {
            (content_left, content_right - summary_w)
        };

        self.text_aligned(
            Rect::new(title_x, header.y, title_w, header.h),
            &title_shown,
            title_size,
            col(self.colors.fg, 0.95),
            FontFamily::Ui,
            true,
            Align::Start,
            Some(clip.tuple()),
        );
        if !summary.is_empty() && summary_w > 0.0 {
            self.text_aligned(
                Rect::new(summary_x, header.y, summary_w, header.h),
                &summary_shown,
                summary_size,
                self.colors.muted,
                FontFamily::Ui,
                false,
                Align::Start,
                Some(clip.tuple()),
            );
        }
        self.text_aligned(
            chev_rect,
            if expanded { "▴" } else { "▾" },
            10.0 * s,
            self.colors.muted,
            FontFamily::Ui,
            false,
            Align::Center,
            Some(clip.tuple()),
        );
        self.register(hit_rect, action, Some(clip));
        (card, card.y + header_h + header_gap, card_h)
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

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn settings_action_button(
        &mut self,
        rect: Rect,
        label: &str,
        action: HitAction,
        clip: Rect,
    ) {
        let s = self.s();
        let hover = self.hovered(&rect);
        let destructive = matches!(
            action,
            HitAction::AndroidResetRootfs | HitAction::AndroidRcDisable
        );
        let (bg, border, fg) = if destructive {
            let red = [239, 68, 68];
            let (bg_alpha, border_alpha, fg_rgb) = if self.colors.light {
                (if hover { 0.16 } else { 0.1 }, 0.55, [185, 28, 28])
            } else {
                (if hover { 0.26 } else { 0.16 }, 0.6, [252, 165, 165])
            };
            (
                col(red, bg_alpha),
                col(red, border_alpha),
                col(fg_rgb, 1.0),
            )
        } else {
            (
                if hover {
                    self.colors.control_bg_hover
                } else {
                    self.colors.control_bg
                },
                if hover {
                    col(self.colors.accent, 0.4)
                } else {
                    self.colors.control_border
                },
                col(self.colors.fg, 1.0),
            )
        };
        self.bordered(
            rect.x, rect.y, rect.w, rect.h, 9.0 * s, bg, 1.0 * s, border,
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
            fg,
            FontFamily::Ui,
            false,
            Align::Center,
            Some(clip.tuple()),
        );
        self.register(rect, action, Some(clip));
    }

    pub(super) fn settings_hint_height(&mut self, text: &str, size: f32, width: f32) -> f32 {
        let lines = self.wrap_text(text, FontFamily::Ui, size, width);
        lines.len() as f32 * size * 1.35
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_settings_hint(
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

    pub(super) fn settings_toggle_row_height(&mut self, label: &str, row_w: f32, s: f32) -> f32 {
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
    pub(super) fn draw_settings_toggle_row(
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

    pub(super) fn settings_choice_row_height(&mut self, label: &str, value: &str, row_w: f32, s: f32) -> f32 {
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
    pub(super) fn draw_settings_choice_row(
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
}
