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
            let msg = self.msg();
            let s = self.s();
            let title_size = (15.0 * s).max(11.0);
            let hint_size = (12.0 * s).max(10.0);
            let title_h = title_size * 1.35;
            let hint_h = hint_size * 1.35;
            let gap = 6.0 * s;
            let total = title_h + gap + hint_h;
            let top = rect.y + (rect.h - total) * 0.5;
            let clip = Some(rect.tuple());
            let (title_text, hint_text, action) = if display.rdp {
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
                (title_text, hint_text, HitAction::RdpPaneReconnect)
            } else {
                (
                    msg.display_stopped_title,
                    msg.display_stopped_hint,
                    HitAction::LocalDisplayStartStop,
                )
            };
            let title = self.elide(title_text, FontFamily::Ui, title_size, rect.w - 24.0 * s);
            let tw = self.measure_w(&title, FontFamily::Ui, title_size);
            self.text(
                rect.x + (rect.w - tw) * 0.5,
                top,
                title_size,
                col(self.colors.fg, 0.95),
                FontFamily::Ui,
                &title,
                true,
                clip,
            );
            let hint = self.elide(hint_text, FontFamily::Ui, hint_size, rect.w - 24.0 * s);
            let hw = self.measure_w(&hint, FontFamily::Ui, hint_size);
            self.text(
                rect.x + (rect.w - hw) * 0.5,
                top + title_h + gap,
                hint_size,
                col(self.colors.accent, 0.95),
                FontFamily::Ui,
                &hint,
                false,
                clip,
            );
            self.register(rect, action, None);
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
}
