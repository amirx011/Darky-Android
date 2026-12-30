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
                col(self.colors.accent, 1.0)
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

        self.draw_terminal_preview_card(y, inner_x, inner_w, clip);

        self.draw_settings_reset(y, inner_x, inner_w, clip);
    }
}
