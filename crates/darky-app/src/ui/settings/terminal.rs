use super::*;

impl<'a> FrameBuilder<'a> {
    /// Compact live terminal sample that follows the active theme and
    /// typography while the user edits settings.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_terminal_preview_card(
        &mut self,
        y: &mut f32,
        inner_x: f32,
        inner_w: f32,
        clip: Rect,
    ) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let msg = self.msg();
        let title_size = 13.5 * s;
        let title_h = 18.0 * s;
        let gap_below_title = 8.0 * s;
        let preview_h = 90.0 * s;
        let card_h = 14.0 * s * 2.0 + title_h + gap_below_title + preview_h;
        let (card, _outer) = self.settings_card(inner_x, *y, inner_w, card_h);
        let tx = if rtl { card.x + card.w } else { card.x };
        self.card_heading(tx, card.y, rtl, msg.terminal_preview, title_size, clip);
        let panel = Rect::new(
            card.x,
            card.y + title_h + gap_below_title,
            card.w,
            preview_h,
        );
        let bg = hex_to_rgb(&self.theme.background);
        let fg = hex_to_rgb(&self.theme.foreground);
        let accent = hex_to_rgb(&self.theme.accent);
        let muted = self.colors.muted;
        self.rounded(panel.x, panel.y, panel.w, panel.h, 12.0 * s, col(bg, 1.0));
        let sample_font = (self.config.font_size * 0.8 * s).clamp(9.5 * s, 14.0 * s);
        let line_h = (sample_font * self.config.line_height.max(1.0)).max(sample_font * 1.2);
        let pad_x = 12.0 * s;
        let content_w = (panel.w - pad_x * 2.0).max(10.0);
        let lines: [(&str, [f32; 4]); 4] = [
            ("darky@phone:~$ ls", col(accent, 1.0)),
            ("Desktop  Documents  Downloads", col(fg, 0.95)),
            ("darky@phone:~$ git status", col(accent, 1.0)),
            ("On branch main — working tree clean", muted),
        ];
        let block_h = line_h * lines.len() as f32;
        let mut ly = panel.y + ((panel.h - block_h) * 0.5).max(8.0 * s);
        for (index, (line, color)) in lines.iter().enumerate() {
            if ly + line_h > panel.bottom() - 4.0 * s {
                break;
            }
            let shown = self.elide(line, FontFamily::Mono, sample_font, content_w);
            let lx = if rtl {
                panel.right() - pad_x - self.measure_w(&shown, FontFamily::Mono, sample_font)
            } else {
                panel.x + pad_x
            };
            self.text(
                lx,
                ly,
                sample_font,
                *color,
                FontFamily::Mono,
                &shown,
                false,
                Some(panel.tuple()),
            );
            if index == 3 {
                let cursor_w = (sample_font * 0.55).max(4.0 * s);
                let cx = if rtl {
                    lx - cursor_w - 3.0 * s
                } else {
                    lx + self.measure_w(&shown, FontFamily::Mono, sample_font) + 3.0 * s
                };
                self.quad(
                    cx,
                    ly + 1.0 * s,
                    cursor_w,
                    line_h - 2.0 * s,
                    col(accent, 0.85),
                );
            }
            ly += line_h;
        }
        *y += card_h + 14.0 * s;
    }

    pub(crate) fn draw_settings_terminal(
        &mut self,
        y: &mut f32,
        inner_x: f32,
        inner_w: f32,
        clip: Rect,
    ) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let lang = self.lang;
        let msg = self.msg();
        let small_size = 12.0 * s;
        let slider_h = 50.0 * s;
        let gap = 16.0 * s;
        let body_pad = 14.0 * s;

        // ── Typography ───────────────────────────────
        {
            let expanded =
                self.ui.settings_sections_open[SettingsSection::Typography.index()];
            let body_h = slider_h * 3.0 + 4.0 * s;
            let summary = format!(
                "{} · {} · {}",
                fmt_px(lang, self.config.font_size),
                fmt_ratio(lang, self.config.line_height),
                fmt_px(lang, self.config.padding)
            );
            let (card, body_y, card_h) = self.settings_section_card(
                inner_x,
                *y,
                inner_w,
                msg.typography,
                &summary,
                expanded,
                HitAction::SettingsSectionToggle(SettingsSection::Typography),
                body_h,
                clip,
            );
            if expanded {
                let sx = card.x + body_pad;
                let sw = (card.w - body_pad * 2.0).max(10.0);
                let tx = if rtl { sx + sw } else { sx };
                let mut cy = body_y + 2.0 * s;
                self.slider(
                    &mut cy,
                    sx,
                    sw,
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
                    sx,
                    sw,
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
                    sx,
                    sw,
                    tx,
                    rtl,
                    msg.padding,
                    &fmt_px(lang, self.config.padding),
                    SliderKind::Padding,
                    self.config.padding,
                    clip,
                    card,
                );
            }
            *y += card_h + gap;
        }

        // ── Shell (Android guest) ────────────────────
        #[cfg(target_os = "android")]
        {
            let pad = 12.0 * s;
            let group_inner_w = (inner_w - pad * 2.0).max(10.0);
            let hint_h = self.settings_hint_height(msg.shell_hint, small_size, group_inner_w);
            let select_h = 36.0 * s;
            let shell_notice = if self.ui.shell_installing {
                Some((msg.shell_installing.to_string(), false))
            } else {
                self.ui.shell_notice.clone()
            };
            let notice_h = if let Some((text, _)) = &shell_notice {
                8.0 * s + self.settings_hint_height(text, small_size, group_inner_w)
            } else {
                0.0
            };
            let group_h = pad + select_h + 8.0 * s + hint_h + notice_h + pad;
            *y += self.settings_group_label(inner_x, *y, inner_w, rtl, msg.shell, clip);
            let group = self.settings_group(inner_x, *y, inner_w, group_h);
            let gx = group.x + pad;
            let gw = (group.w - pad * 2.0).max(10.0);
            let tx = if rtl { gx + gw } else { gx };
            let mut cy = group.y + pad;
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
            self.segmented(gx, cy, gw, select_h, rtl, &shell_options, clip);
            cy += select_h + 8.0 * s;
            let drawn = self.draw_settings_hint(
                tx,
                cy,
                gw,
                rtl,
                msg.shell_hint,
                small_size,
                clip,
            );
            cy += drawn;
            if let Some((text, is_error)) = shell_notice {
                cy += 8.0 * s;
                let color = if is_error {
                    [0.95, 0.5, 0.5, 1.0]
                } else {
                    col(hex_to_rgb(&self.theme.accent), 1.0)
                };
                let lines = self.wrap_text(&text, FontFamily::Ui, small_size, gw);
                let line_h = small_size * 1.35;
                for line in &lines {
                    let lw = self.measure_w(line, FontFamily::Ui, small_size);
                    let nx = if rtl { tx - lw } else { tx };
                    self.text(
                        nx,
                        cy,
                        small_size,
                        color,
                        FontFamily::Ui,
                        line,
                        false,
                        Some(clip.tuple()),
                    );
                    cy += line_h;
                }
            }
            *y += group_h + gap;
        }

        // ── Terminal behavior ────────────────────────
        {
            let card_w = inner_w;
            let divider_h = 1.0 * s;
            let label_size = 12.5 * s;
            let label_h = label_size * 1.35;
            let seg_h = 36.0 * s;
            let cursor_style = self.config.cursor_style.clone();
            let cursor_blink = self.config.cursor_blink;
            let close_on_exit = self.config.close_on_exit;
            let confirm_paste = self.config.confirm_paste;
            let allow_osc52 = self.config.allow_osc52;
            let rdp_clipboard = self.config.rdp_clipboard_enabled;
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
            let rdp_clipboard_h =
                self.settings_toggle_row_height(msg.rdp_clipboard, card_w, s);
            let policy_h =
                self.settings_choice_row_height(msg.osc52_read_policy, policy_value, card_w, s);
            let restore_h = self.settings_toggle_row_height(msg.restore_session, card_w, s);
            let restore_hint_h =
                self.settings_hint_height(msg.restore_session_hint, small_size, card_w - 24.0 * s);
            let rows_h = blink_h
                + close_h
                + confirm_h
                + allow_h
                + rdp_clipboard_h
                + policy_h
                + restore_h
                + 6.0 * divider_h;
            let body_h = 4.0 * s
                + label_h
                + 4.0 * s
                + seg_h
                + 10.0 * s
                + rows_h
                + 8.0 * s
                + restore_hint_h
                + 10.0 * s;
            let expanded =
                self.ui.settings_sections_open[SettingsSection::TerminalBehavior.index()];
            let cursor_summary = match cursor_style.as_str() {
                "bar" => msg.cursor_bar,
                "underline" => msg.cursor_underline,
                _ => msg.cursor_block,
            };
            let (card, body_y, card_h) = self.settings_section_card(
                inner_x,
                *y,
                inner_w,
                msg.terminal_section,
                cursor_summary,
                expanded,
                HitAction::SettingsSectionToggle(SettingsSection::TerminalBehavior),
                body_h,
                clip,
            );
            if expanded {
                let gx = card.x + 12.0 * s;
                let gw = (card.w - 24.0 * s).max(10.0);
                let tx = if rtl { gx + gw } else { gx };
                let mut cy = body_y + 4.0 * s;
                let cursor_label_w =
                    self.measure_w(msg.cursor_style, FontFamily::Ui, label_size);
                let cursor_label_x = if rtl { tx - cursor_label_w } else { tx };
                self.text(
                    cursor_label_x,
                    cy,
                    label_size,
                    col(self.colors.fg, 0.92),
                    FontFamily::Ui,
                    msg.cursor_style,
                    false,
                    Some(clip.tuple()),
                );
                cy += label_h + 4.0 * s;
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
                self.segmented(gx, cy, gw, seg_h, rtl, &cursor_options, clip);
                cy += seg_h + 10.0 * s;

                let draw_divider = |fb: &mut Self, cy: &mut f32| {
                    fb.settings_divider(
                        card.x + 12.0 * s,
                        *cy,
                        (card.w - 24.0 * s).max(0.0),
                    );
                    *cy += divider_h;
                };
                cy += self.draw_settings_toggle_row(
                    card.x,
                    cy,
                    card.w,
                    msg.cursor_blink,
                    cursor_blink,
                    HitAction::CursorBlinkToggle,
                    clip,
                );
                draw_divider(self, &mut cy);
                cy += self.draw_settings_toggle_row(
                    card.x,
                    cy,
                    card.w,
                    msg.close_on_exit,
                    close_on_exit,
                    HitAction::CloseOnExitToggle,
                    clip,
                );
                draw_divider(self, &mut cy);
                cy += self.draw_settings_toggle_row(
                    card.x,
                    cy,
                    card.w,
                    msg.confirm_paste,
                    confirm_paste,
                    HitAction::ConfirmPasteToggle,
                    clip,
                );
                draw_divider(self, &mut cy);
                cy += self.draw_settings_toggle_row(
                    card.x,
                    cy,
                    card.w,
                    msg.allow_osc52,
                    allow_osc52,
                    HitAction::AllowOsc52Toggle,
                    clip,
                );
                draw_divider(self, &mut cy);
                cy += self.draw_settings_toggle_row(
                    card.x,
                    cy,
                    card.w,
                    msg.rdp_clipboard,
                    rdp_clipboard,
                    HitAction::RdpClipboardToggle,
                    clip,
                );
                draw_divider(self, &mut cy);
                cy += self.draw_settings_choice_row(
                    card.x,
                    cy,
                    card.w,
                    msg.osc52_read_policy,
                    policy_value,
                    HitAction::Osc52ReadPolicyToggle,
                    clip,
                );
                draw_divider(self, &mut cy);
                cy += self.draw_settings_toggle_row(
                    card.x,
                    cy,
                    card.w,
                    msg.restore_session,
                    restore_session,
                    HitAction::RestoreSessionToggle,
                    clip,
                );
                cy += 8.0 * s;
                let _ = self.draw_settings_hint(
                    tx,
                    cy,
                    gw,
                    rtl,
                    msg.restore_session_hint,
                    small_size,
                    clip,
                );
            }
            *y += card_h + gap;
        }
    }
}
