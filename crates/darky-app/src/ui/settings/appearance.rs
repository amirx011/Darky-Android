use super::*;

impl<'a> FrameBuilder<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_settings_appearance(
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
        let small_size = 12.0 * s;
        let seg_h = 36.0 * s;
        let select_h = 44.0 * s;
        let group_gap = 16.0 * s;
        let group_pad = 12.0 * s;
        let group_inner_w = (inner_w - group_pad * 2.0).max(10.0);

        self.draw_terminal_preview_card(y, inner_x, inner_w, clip);

        // ── Appearance mode ──────────────────────────
        *y += self.settings_group_label(
            inner_x,
            *y,
            inner_w,
            rtl,
            msg.appearance_mode,
            clip,
        );
        let hint_h = self.settings_hint_height(msg.mode_hint, small_size, group_inner_w);
        let group_h = group_pad + seg_h + 8.0 * s + hint_h + group_pad;
        let group = self.settings_group(inner_x, *y, inner_w, group_h);
        let gx = group.x + group_pad;
        let gw = (group.w - group_pad * 2.0).max(10.0);
        let tx = if rtl { gx + gw } else { gx };
        let mut cy = group.y + group_pad;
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
        self.segmented(gx, cy, gw, seg_h, rtl, &mode_options, clip);
        cy += seg_h + 8.0 * s;
        self.draw_settings_hint(tx, cy, gw, rtl, msg.mode_hint, small_size, clip);
        *y += group_h + group_gap;

        // ── Color theme ──────────────────────────────
        *y += self.settings_group_label(inner_x, *y, inner_w, rtl, msg.color_theme, clip);
        let group = self.settings_group(inner_x, *y, inner_w, select_h);
        let btn_rect = Rect::new(group.x, group.y, group.w, select_h);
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
        *y += select_h + group_gap;

        // ── Starship theme ───────────────────────────
        *y += self.settings_group_label(inner_x, *y, inner_w, rtl, msg.starship, clip);
        let notice = self.ui.settings_notice.clone();
        let starship_hint_h =
            self.settings_hint_height(msg.starship_hint, small_size, group_inner_w);
        let notice_h = if let Some((text, _)) = &notice {
            6.0 * s + self.settings_hint_height(text, small_size, group_inner_w)
        } else {
            0.0
        };
        let group_h = select_h
            + if starship_hint_h > 0.0 {
                8.0 * s + starship_hint_h
            } else {
                0.0
            }
            + notice_h
            + group_pad;
        let group = self.settings_group(inner_x, *y, inner_w, group_h);
        let starship_btn = Rect::new(group.x, group.y, group.w, select_h);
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
        let gx = group.x + group_pad;
        let gw = (group.w - group_pad * 2.0).max(10.0);
        let tx = if rtl { gx + gw } else { gx };
        let mut cy = group.y + select_h + 8.0 * s;
        cy += self.draw_settings_hint(
            tx,
            cy,
            gw,
            rtl,
            msg.starship_hint,
            small_size,
            clip,
        );
        if let Some((text, is_error)) = notice {
            cy += 6.0 * s;
            let color = if is_error {
                [0.95, 0.5, 0.5, 1.0]
            } else {
                col(self.colors.accent, 1.0)
            };
            let lines = self.wrap_text(&text, FontFamily::Ui, small_size, gw);
            let line_h = small_size * 1.35;
            for line in lines {
                let lw = self.measure_w(&line, FontFamily::Ui, small_size);
                let nx = if rtl { tx - lw } else { tx };
                self.text(
                    nx,
                    cy,
                    small_size,
                    color,
                    FontFamily::Ui,
                    &line,
                    false,
                    Some(clip.tuple()),
                );
                cy += line_h;
            }
        }
        *y += group_h + group_gap;

        self.draw_settings_reset(y, inner_x, inner_w, clip);
    }
}
