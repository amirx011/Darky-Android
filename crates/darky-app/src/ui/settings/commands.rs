use super::*;

impl<'a> FrameBuilder<'a> {
    /// Full command catalog moved out of the main-screen palette.
    pub(crate) fn draw_settings_commands(
        &mut self,
        y: &mut f32,
        inner_x: f32,
        inner_w: f32,
        clip: Rect,
    ) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let msg = self.msg();
        let small_size = 9.5 * s;
        let hint_x = if rtl { inner_x + inner_w } else { inner_x };
        self.card_hint(
            hint_x,
            *y,
            inner_w,
            rtl,
            msg.commands_hint,
            small_size,
            clip,
        );
        *y += small_size * 1.35 + 10.0 * s;

        let row_h = 44.0 * s;
        let gap = 6.0 * s;
        for cmd in crate::App::PALETTE_COMMANDS.iter() {
            if crate::App::PALETTE_COMMON_IDS.contains(&cmd.id) {
                continue;
            }
            if cfg!(target_os = "android") && cmd.id == "font_next" {
                continue;
            }
            let label = crate::i18n::palette_label(self.lang, cmd.id).unwrap_or(cmd.label);
            let rect = Rect::new(inner_x, *y, inner_w, row_h);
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
                    col(self.colors.accent, 0.45)
                } else {
                    self.colors.control_border
                },
            );
            let shown = self.elide(
                label,
                FontFamily::Ui,
                11.5 * s,
                (rect.w - 28.0 * s).max(10.0),
            );
            self.text_aligned(
                Rect::new(
                    rect.x + 12.0 * s,
                    rect.y,
                    (rect.w - 24.0 * s).max(10.0),
                    rect.h,
                ),
                &shown,
                11.5 * s,
                col(self.colors.fg, 0.95),
                FontFamily::Ui,
                false,
                if rtl { Align::End } else { Align::Start },
                Some(clip.tuple()),
            );
            self.register(
                rect,
                HitAction::SettingsCommand(cmd.id.to_string()),
                Some(clip),
            );
            *y += row_h + gap;
        }
    }
}
