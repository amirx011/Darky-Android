use super::*;

impl<'a> FrameBuilder<'a> {
    /// Rounded settings surface. Borders are intentionally omitted: grouped
    /// containers rely on the slightly elevated control fill against the page
    /// background, matching modern mobile settings lists.
    pub(crate) fn settings_card(&mut self, x: f32, y: f32, w: f32, h: f32) -> (Rect, Rect) {
        let s = self.s();
        let outer = Rect::new(x, y, w, h);
        self.rounded(x, y, w, h, 16.0 * s, self.colors.control_bg);
        let px = 14.0 * s;
        let py = 14.0 * s;
        let inner = Rect::new(
            x + px,
            y + py,
            (w - 2.0 * px).max(10.0),
            (h - 2.0 * py).max(1.0),
        );
        (inner, outer)
    }

    /// Flat grouped list container used by the redesigned Settings page.
    pub(crate) fn settings_group(&mut self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let s = self.s();
        self.rounded(x, y, w, h, 16.0 * s, self.colors.control_bg);
        Rect::new(x, y, w, h)
    }

    /// Small caption above a grouped settings container.
    pub(crate) fn settings_group_label(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        rtl: bool,
        text: &str,
        clip: Rect,
    ) -> f32 {
        let s = self.s();
        let size = 12.0 * s;
        let shown = self.elide(text, FontFamily::Ui, size, (w - 8.0 * s).max(10.0));
        let tw = self.measure_w(&shown, FontFamily::Ui, size);
        let tx = if rtl { x + w - 4.0 * s - tw } else { x + 4.0 * s };
        self.text(
            tx,
            y,
            size,
            self.colors.muted,
            FontFamily::Ui,
            &shown,
            true,
            Some(clip.tuple()),
        );
        20.0 * s
    }

    pub(crate) fn settings_divider(&mut self, x: f32, y: f32, w: f32) {
        let s = self.s();
        if w > 0.0 {
            self.quad(x, y, w, 1.0 * s, col(self.colors.fg, 0.06));
        }
    }

    /// Collapsible grouped settings card with a clickable header row.
    /// Returns the group rect, the y offset where expanded body content starts,
    /// and the total outer height.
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
        let header_h = 46.0 * s;
        let divider_h = if expanded { 1.0 * s } else { 0.0 };
        let card_h = header_h + divider_h + if expanded { body_h } else { 0.0 };
        let card = self.settings_group(x, y, w, card_h);
        let header = Rect::new(card.x, card.y, card.w, header_h);
        let hit_rect = Rect::new(card.x, card.y, card.w, header_h);
        if self.hovered(&hit_rect) {
            self.rounded(
                header.x + 4.0 * s,
                header.y + 3.0 * s,
                (header.w - 8.0 * s).max(1.0),
                (header.h - 6.0 * s).max(1.0),
                12.0 * s,
                self.colors.control_bg_hover,
            );
        }

        let pad_x = 14.0 * s;
        let title_size = 13.5 * s;
        let summary_size = 12.0 * s;
        let chev_w = 16.0 * s;
        let gap = 8.0 * s;
        let chev_rect = if rtl {
            Rect::new(header.x + pad_x * 0.35, header.y, chev_w, header.h)
        } else {
            Rect::new(
                header.right() - pad_x * 0.35 - chev_w,
                header.y,
                chev_w,
                header.h,
            )
        };
        let content_left = if rtl {
            chev_rect.right() + gap
        } else {
            header.x + pad_x
        };
        let content_right = if rtl {
            header.right() - pad_x
        } else {
            chev_rect.x - gap
        };
        let content_w = (content_right - content_left).max(10.0);

        let summary_limit = if summary.is_empty() {
            0.0
        } else {
            (content_w * 0.46).max(0.0)
        };
        let summary_shown = self.elide(summary, FontFamily::Ui, summary_size, summary_limit);
        let summary_w = if summary.is_empty() || summary_limit <= 0.0 {
            0.0
        } else {
            self.measure_w(&summary_shown, FontFamily::Ui, summary_size)
        };
        let summary_gap = if summary_w > 0.0 { 10.0 * s } else { 0.0 };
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
            col(self.colors.fg, 0.96),
            FontFamily::Ui,
            true,
            Align::Start,
            Some(clip.tuple()),
        );
        if summary_w > 0.0 {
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
        let cx = chev_rect.center_x();
        let cy = chev_rect.center_y();
        let half = 4.0 * s;
        let rise = 2.0 * s;
        let chev_color = col(self.colors.fg, 0.55);
        let width = 1.6 * s;
        if expanded {
            self.line(cx - half, cy + rise, cx, cy - rise, width, chev_color);
            self.line(cx, cy - rise, cx + half, cy + rise, width, chev_color);
        } else {
            self.line(cx - half, cy - rise, cx, cy + rise, width, chev_color);
            self.line(cx, cy + rise, cx + half, cy - rise, width, chev_color);
        }
        self.register(hit_rect, action, Some(clip));
        if expanded {
            self.settings_divider(x + pad_x, y + header_h, (w - pad_x * 2.0).max(0.0));
        }
        (
            card,
            y + header_h + divider_h,
            card_h,
        )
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
            col(self.colors.fg, 0.96),
            FontFamily::Ui,
            text,
            true,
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
            rect.x, rect.y, rect.w, rect.h, 10.0 * s, bg, 1.0 * s, border,
        );
        let shown = self.elide(
            label,
            FontFamily::Ui,
            13.0 * s,
            (rect.w - 20.0 * s).max(10.0),
        );
        self.text_aligned(
            rect,
            &shown,
            13.0 * s,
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
    pub(crate) fn draw_settings_hint(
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
        self.rounded(
            x,
            y,
            w,
            h,
            12.0 * s,
            col(self.colors.fg, 0.05),
        );
        let inset = 3.0 * s;
        let gap = 2.0 * s;
        let item_w = (w - inset * 2.0 - gap * (n as f32 - 1.0)) / n as f32;
        let item_h = (h - inset * 2.0).max(1.0);
        let accent = self.colors.accent;
        let fg = col(self.colors.fg, 0.88);
        for (idx, (label, active, action)) in options.iter().enumerate() {
            let pos = if rtl { n - 1 - idx } else { idx };
            let bx = x + inset + pos as f32 * (item_w + gap);
            let draw_rect = Rect::new(bx, y + inset, item_w, item_h);
            let hit_rect = Rect::new(bx, y, item_w, h);
            let hovered = self.hovered(&hit_rect);
            if *active {
                self.rounded(
                    draw_rect.x,
                    draw_rect.y,
                    draw_rect.w,
                    draw_rect.h,
                    9.0 * s,
                    self.colors.accent_bg,
                );
            } else if hovered {
                self.rounded(
                    draw_rect.x,
                    draw_rect.y,
                    draw_rect.w,
                    draw_rect.h,
                    9.0 * s,
                    self.colors.control_bg_hover,
                );
            }
            let shown = self.elide(
                label,
                FontFamily::Ui,
                13.0 * s,
                (item_w - 10.0 * s).max(10.0),
            );
            self.text_aligned(
                draw_rect,
                &shown,
                13.0 * s,
                if *active {
                    col(accent, 1.0)
                } else {
                    fg
                },
                FontFamily::Ui,
                *active,
                Align::Center,
                Some(clip.tuple()),
            );
            self.register(hit_rect, action.clone(), Some(clip));
        }
    }
}
