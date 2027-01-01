use super::*;

impl<'a> FrameBuilder<'a> {
    pub(super) fn settings_toggle_row_height(&mut self, label: &str, row_w: f32, s: f32) -> f32 {
        let font = 12.5 * s;
        let switch_w = 40.0 * s;
        let pad = 12.0 * s;
        let gap = 12.0 * s;
        let label_w = (row_w - pad * 2.0 - switch_w - gap).max(10.0);
        let lines = self.wrap_text(label, FontFamily::Ui, font, label_w);
        let line_h = font * 1.35;
        (lines.len().max(1) as f32 * line_h + 20.0 * s).max(42.0 * s)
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
        let font = 12.5 * s;
        let line_h = font * 1.35;
        let switch_w = 40.0 * s;
        let switch_h = 22.0 * s;
        let pad = 12.0 * s;
        let gap = 12.0 * s;
        let label_w = (w - pad * 2.0 - switch_w - gap).max(10.0);
        let lines = self.wrap_text(label, FontFamily::Ui, font, label_w);
        let h = (lines.len().max(1) as f32 * line_h + 20.0 * s).max(42.0 * s);
        let rect = Rect::new(x, y, w, h);
        let hover = self.hovered(&rect);
        if hover {
            self.rounded(
                rect.x + 3.0 * s,
                rect.y + 2.0 * s,
                (rect.w - 6.0 * s).max(1.0),
                (rect.h - 4.0 * s).max(1.0),
                9.0 * s,
                self.colors.control_bg_hover,
            );
        }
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
            col(self.colors.accent, 0.95)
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
                col(self.colors.fg, 0.93),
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

    pub(super) fn settings_choice_row_height(
        &mut self,
        label: &str,
        value: &str,
        row_w: f32,
        s: f32,
    ) -> f32 {
        let font = 12.5 * s;
        let value_size = 11.5 * s;
        let pad = 12.0 * s;
        let gap = 10.0 * s;
        let value_w = (self.measure_w(value, FontFamily::Ui, value_size) + 18.0 * s).max(44.0 * s);
        let label_w = (row_w - pad * 2.0 - value_w - gap).max(10.0);
        let lines = self.wrap_text(label, FontFamily::Ui, font, label_w);
        let line_h = font * 1.35;
        (lines.len().max(1) as f32 * line_h + 20.0 * s).max(42.0 * s)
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
        let font = 12.5 * s;
        let line_h = font * 1.35;
        let value_size = 11.5 * s;
        let pad = 12.0 * s;
        let gap = 10.0 * s;
        let value_w = (self.measure_w(value, FontFamily::Ui, value_size) + 18.0 * s).max(44.0 * s);
        let label_w = (w - pad * 2.0 - value_w - gap).max(10.0);
        let lines = self.wrap_text(label, FontFamily::Ui, font, label_w);
        let h = (lines.len().max(1) as f32 * line_h + 20.0 * s).max(42.0 * s);
        let rect = Rect::new(x, y, w, h);
        let hover = self.hovered(&rect);
        if hover {
            self.rounded(
                rect.x + 3.0 * s,
                rect.y + 2.0 * s,
                (rect.w - 6.0 * s).max(1.0),
                (rect.h - 4.0 * s).max(1.0),
                9.0 * s,
                self.colors.control_bg_hover,
            );
        }
        let pill_h = 26.0 * s;
        let pill_x = if rtl {
            rect.x + pad
        } else {
            rect.right() - pad - value_w
        };
        let pill_y = rect.y + (rect.h - pill_h) * 0.5;
        self.rounded(
            pill_x,
            pill_y,
            value_w,
            pill_h,
            pill_h * 0.5,
            self.colors.accent_bg,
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
                col(self.colors.fg, 0.93),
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
}
