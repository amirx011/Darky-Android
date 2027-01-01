use super::*;

impl<'a> FrameBuilder<'a> {
    /// Draw an embedded local-display pane: the compositor framebuffer
    /// aspect-fitted into the pane (with zoom/pan viewport) or a stopped
    /// placeholder that can be tapped to start the display.
    pub(crate) fn draw_display_pane(&mut self, pane: &PaneView) {
        let rect = pane.rect;
        self.quad(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            col(self.colors.bg, self.layout.bg_alpha),
        );
        if self.layout.settings_overlay && self.layout.panel.is_some() {
            return;
        }
        let Some(display) = pane.display else {
            return;
        };
        if !display.running || display.frame_width == 0 || display.frame_height == 0 {
            self.draw_display_stopped(rect, display);
            return;
        }
        let Some(geom) = display_geometry(
            display.frame_width,
            display.frame_height,
            [rect.x, rect.y, rect.w, rect.h],
            display.viewport,
        ) else {
            return;
        };
        if geom.rect[2] <= 0.0 || geom.rect[3] <= 0.0 {
            return;
        }
        let clip = [
            geom.clip[0].max(rect.x),
            geom.clip[1].max(rect.y),
            (geom.clip[0] + geom.clip[2]).min(rect.right()),
            (geom.clip[1] + geom.clip[3]).min(rect.bottom()),
        ];
        self.scene.images.push(ImageDraw {
            image_id: DISPLAY_IMAGE_ID,
            x: geom.rect[0],
            y: geom.rect[1],
            w: geom.rect[2],
            h: geom.rect[3],
            uv: [0.0, 0.0, 1.0, 1.0],
            alpha: 1.0,
            clip,
        });
    }

    fn draw_display_stopped(&mut self, rect: Rect, display: DisplayPaneView) {
        let msg = self.msg();
        let s = self.s();
        let clip = Some(rect.tuple());
        let (title_text, hint_text, button_text, action) = if display.rdp {
            let failed = !display.rdp_error.trim().is_empty();
            let connecting = display.rdp_status.to_ascii_lowercase().contains("connecting");
            let title_text = if failed {
                msg.rdp_pane_failed
            } else if connecting {
                msg.rdp_pane_connecting
            } else {
                msg.rdp_pane_disconnected
            };
            let hint_text = if failed {
                display.rdp_error
            } else {
                msg.rdp_pane_reconnect_hint
            };
            (
                title_text,
                hint_text,
                msg.rdp_pane_reconnect_hint,
                HitAction::RdpPaneReconnect,
            )
        } else {
            (
                msg.display_stopped_title,
                msg.display_stopped_hint,
                msg.local_display_start,
                HitAction::LocalDisplayStartStop,
            )
        };

        let compact = rect.h < 300.0 * s || rect.w < 320.0 * s;
        let max_w = (rect.w - 48.0 * s).clamp(120.0 * s, 420.0 * s);
        let title_size = if compact { 16.0 * s } else { 18.0 * s };
        let title_h = title_size * 1.35;
        let hint_size = if compact { 11.5 * s } else { 12.5 * s };
        let hint_lines = self.wrap_text(hint_text, FontFamily::Ui, hint_size, max_w);
        let line_h = hint_size * 1.4;
        let max_hint_lines = if compact { 3 } else { 5 };
        let shown_hint_lines = hint_lines.len().min(max_hint_lines);
        let hint_h = shown_hint_lines as f32 * line_h;
        let icon_size = if compact { 50.0 * s } else { 62.0 * s };
        let gap_icon = if compact { 12.0 * s } else { 16.0 * s };
        let gap_hint = 7.0 * s;
        let gap_button = if compact { 16.0 * s } else { 22.0 * s };
        let button_h = if compact { 40.0 * s } else { 44.0 * s };
        let content_h = icon_size
            + gap_icon
            + title_h
            + gap_hint
            + hint_h
            + gap_button
            + button_h;
        let start_y = rect.y + ((rect.h - content_h) * 0.5).max(10.0 * s);
        let mut cy = start_y;
        let accent = self.colors.accent;

        // Soft glowing display tile with a monitor glyph drawn from primitives.
        let icon_x = rect.x + (rect.w - icon_size) * 0.5;
        self.rounded(
            icon_x - 8.0 * s,
            cy - 8.0 * s,
            icon_size + 16.0 * s,
            icon_size + 16.0 * s,
            (icon_size + 16.0 * s) * 0.36,
            col(accent, 0.06),
        );
        self.rounded(
            icon_x,
            cy,
            icon_size,
            icon_size,
            icon_size * 0.32,
            col(accent, 0.14),
        );
        let screen_w = icon_size * 0.56;
        let screen_h = icon_size * 0.36;
        let screen_x = icon_x + (icon_size - screen_w) * 0.5;
        let screen_y = cy + icon_size * 0.25;
        self.bordered(
            screen_x,
            screen_y,
            screen_w,
            screen_h,
            4.0 * s,
            col(accent, 0.16),
            (1.6 * s).max(1.0),
            col(accent, 0.88),
        );
        let stand_w = (2.0 * s).max(2.0);
        self.quad(
            icon_x + (icon_size - stand_w) * 0.5,
            screen_y + screen_h,
            stand_w,
            icon_size * 0.14,
            col(accent, 0.82),
        );
        let base_w = icon_size * 0.32;
        self.rounded(
            icon_x + (icon_size - base_w) * 0.5,
            screen_y + screen_h + icon_size * 0.14,
            base_w,
            (2.4 * s).max(2.0),
            1.5 * s,
            col(accent, 0.82),
        );
        cy += icon_size + gap_icon;

        let title = if self.measure_w(title_text, FontFamily::Ui, title_size) <= max_w {
            title_text.to_string()
        } else {
            self.wrap_text(title_text, FontFamily::Ui, title_size, max_w)
                .into_iter()
                .next()
                .unwrap_or_default()
        };
        self.text_aligned(
            Rect::new(rect.center_x() - max_w * 0.5, cy, max_w, title_h),
            &title,
            title_size,
            col(self.colors.fg, 0.97),
            FontFamily::Ui,
            true,
            Align::Center,
            clip,
        );
        cy += title_h + gap_hint;

        for line in hint_lines.iter().take(shown_hint_lines) {
            self.text_aligned(
                Rect::new(rect.center_x() - max_w * 0.5, cy, max_w, line_h),
                line,
                hint_size,
                col(self.colors.fg, 0.55),
                FontFamily::Ui,
                false,
                Align::Center,
                clip,
            );
            cy += line_h;
        }
        cy += gap_button;

        let button_w = max_w.min(220.0 * s);
        let button_x = rect.center_x() - button_w * 0.5;
        let button = Rect::new(button_x, cy, button_w, button_h);
        let hover = self.hovered(&button);
        self.rounded(
            button.x,
            button.y,
            button.w,
            button.h,
            button.h * 0.5,
            col(accent, if hover { 0.26 } else { 0.16 }),
        );
        let label = self.elide(
            button_text,
            FontFamily::Ui,
            13.0 * s,
            (button.w - 28.0 * s).max(10.0),
        );
        self.text_aligned(
            button,
            &label,
            13.0 * s,
            col(accent, 1.0),
            FontFamily::Ui,
            true,
            Align::Center,
            clip,
        );
        self.register(button, action, None);
    }
}
