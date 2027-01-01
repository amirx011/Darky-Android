use super::*;

impl<'a> FrameBuilder<'a> {
    /// Android-only bottom navigation dock: Terminal, Display, Hosts,
    /// Settings. Mirrors Material 3 navigation-bar states with Darky's own
    /// primitives, label text and accent pill.
    pub(crate) fn draw_dock(&mut self) {
        let s = self.s();
        let bar = self.layout.dock;
        if bar.h <= 0.0 {
            return;
        }
        let c = self.colors;
        let bg = mix_rgb(
            c.bg,
            [255, 255, 255],
            if c.light { 0.45 } else { 0.08 },
        );
        self.quad(bar.x, bar.y, bar.w, bar.h, col(bg, 1.0));

        let rtl = self.layout.rtl;
        let msg = self.msg();
        let destinations = [
            (DockDestination::Terminal, msg.tab_terminal),
            (DockDestination::Display, msg.dock_display),
            (DockDestination::Hosts, msg.dock_hosts),
            (DockDestination::Settings, msg.settings_title),
        ];
        let slot_w = bar.w / destinations.len() as f32;
        let pill_h = 29.0 * s;
        let pill_y = bar.y + 4.0 * s;
        let label_h = 18.0 * s;
        let label_y = bar.y + 33.0 * s;
        let font = 11.5 * s;
        for (index, (dest, label)) in destinations.iter().enumerate() {
            let x = if rtl {
                bar.right() - (index as f32 + 1.0) * slot_w
            } else {
                bar.x + index as f32 * slot_w
            };
            let rect = Rect::new(x, bar.y, slot_w, bar.h);
            let active = self.overlays.dock_active == *dest;
            let hovered = self.hovered(&rect);
            let cx = rect.center_x();
            let pill_w = (56.0 * s).min((slot_w - 10.0 * s).max(24.0));
            if active {
                self.bordered(
                    cx - pill_w * 0.5,
                    pill_y,
                    pill_w,
                    pill_h,
                    pill_h * 0.5,
                    self.colors.accent_bg,
                    1.0 * s,
                    col(self.colors.accent, 0.32),
                );
            } else if hovered {
                self.rounded(
                    cx - pill_w * 0.5,
                    pill_y,
                    pill_w,
                    pill_h,
                    pill_h * 0.5,
                    self.colors.control_bg_hover,
                );
            }
            let icon_color = if active {
                col(self.colors.accent, 1.0)
            } else if hovered {
                col(self.colors.fg, 1.0)
            } else {
                col(self.colors.fg, 0.62)
            };
            self.draw_dock_icon(*dest, cx, pill_y + pill_h * 0.5, icon_color, s * 1.15);

            let shown = self.elide(label, FontFamily::Ui, font, (slot_w - 6.0 * s).max(10.0));
            self.text_aligned(
                Rect::new(x, label_y, slot_w, label_h),
                &shown,
                font,
                if active {
                    col(self.colors.accent, 1.0)
                } else {
                    col(self.colors.fg, 0.76)
                },
                FontFamily::Ui,
                active,
                Align::Center,
                Some(bar.tuple()),
            );
            self.register(rect, HitAction::Dock(*dest), Some(bar));
        }
    }

    fn draw_dock_icon(
        &mut self,
        dest: DockDestination,
        cx: f32,
        cy: f32,
        color: [f32; 4],
        s: f32,
    ) {
        match dest {
            DockDestination::Terminal => {
                // Prompt chevron and cursor underscore.
                self.line(
                    cx - 6.0 * s,
                    cy - 3.5 * s,
                    cx - 1.5 * s,
                    cy,
                    1.6 * s,
                    color,
                );
                self.line(
                    cx - 1.5 * s,
                    cy,
                    cx - 6.0 * s,
                    cy + 3.5 * s,
                    1.6 * s,
                    color,
                );
                self.rounded(
                    cx + 1.0 * s,
                    cy + 2.3 * s,
                    6.0 * s,
                    1.6 * s,
                    0.8 * s,
                    color,
                );
            }
            DockDestination::Display => {
                // Monitor outline with stand.
                self.bordered(
                    cx - 8.0 * s,
                    cy - 6.0 * s,
                    16.0 * s,
                    11.0 * s,
                    2.0 * s,
                    [0.0, 0.0, 0.0, 0.0],
                    1.5 * s,
                    color,
                );
                self.rounded(
                    cx - 2.0 * s,
                    cy + 5.0 * s,
                    4.0 * s,
                    1.6 * s,
                    0.8 * s,
                    color,
                );
                self.rounded(
                    cx - 5.0 * s,
                    cy + 6.5 * s,
                    10.0 * s,
                    1.6 * s,
                    0.8 * s,
                    color,
                );
            }
            DockDestination::Hosts => {
                // Stacked server racks with status LEDs.
                for dy in [-6.0f32, 1.0] {
                    let top = cy + dy * s;
                    self.bordered(
                        cx - 8.0 * s,
                        top,
                        16.0 * s,
                        5.0 * s,
                        1.5 * s,
                        [0.0, 0.0, 0.0, 0.0],
                        1.4 * s,
                        color,
                    );
                    self.rounded(
                        cx + 3.4 * s,
                        top + 1.6 * s,
                        1.8 * s,
                        1.8 * s,
                        0.9 * s,
                        color,
                    );
                }
            }
            DockDestination::Settings => {
                // Sliders icon matching the toolbar settings button.
                let line_w = 14.0 * s;
                let knobs = [2.6f32, -1.8, 1.2];
                for (i, k) in knobs.iter().enumerate() {
                    let ly = cy - 4.2 * s + i as f32 * 4.2 * s;
                    self.rounded(
                        cx - line_w * 0.5,
                        ly - 0.8 * s,
                        line_w,
                        1.6 * s,
                        0.8 * s,
                        color,
                    );
                    let kx = cx + *k * s;
                    self.rounded(
                        kx - 1.8 * s,
                        ly - 1.8 * s,
                        3.6 * s,
                        3.6 * s,
                        1.8 * s,
                        color,
                    );
                }
            }
        }
    }
}
