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
        let title_size = 11.5 * s;
        let title_h = 16.0 * s;
        let pad_y = 12.0 * s;
        let gap = 12.0 * s;
        let preview_h = 96.0 * s;
        let card_h = pad_y * 2.0 + title_h + 10.0 * s + preview_h;
        let (card, _outer) = self.settings_card(inner_x, *y, inner_w, card_h);
        let tx = if rtl { card.x + card.w } else { card.x };
        self.card_heading(tx, card.y, rtl, msg.terminal_preview, title_size, clip);
        let panel = Rect::new(card.x, card.y + title_h + 10.0 * s, card.w, preview_h);
        let bg = hex_to_rgb(&self.theme.background);
        let fg = hex_to_rgb(&self.theme.foreground);
        let accent = hex_to_rgb(&self.theme.accent);
        let muted = self.colors.muted;
        self.bordered(
            panel.x,
            panel.y,
            panel.w,
            panel.h,
            8.0 * s,
            col(bg, 1.0),
            1.0 * s,
            self.colors.control_border,
        );
        let sample_font = (self.config.font_size * 0.8 * s).clamp(9.0 * s, 14.0 * s);
        let line_h = (sample_font * self.config.line_height.max(1.0)).max(sample_font * 1.15);
        let pad_x = 12.0 * s;
        let content_w = (panel.w - pad_x * 2.0).max(10.0);
        let lines: [(&str, [f32; 4]); 4] = [
            ("darky@phone:~$ ls", col(accent, 1.0)),
            ("Desktop  Documents  Downloads", col(fg, 0.95)),
            ("darky@phone:~$ git status", col(accent, 1.0)),
            ("On branch main — working tree clean", muted),
        ];
        let mut ly = panel.y + 9.0 * s;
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
                    lx - cursor_w - 2.0 * s
                } else {
                    lx + self.measure_w(&shown, FontFamily::Mono, sample_font) + 2.0 * s
                };
                self.quad(cx, ly + 1.0 * s, cursor_w, line_h - 2.0 * s, col(accent, 0.85));
            }
            ly += line_h;
        }
        *y += card_h + gap;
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
        let small_size = 9.5 * s;
        let slider_h = 42.0 * s;
        let gap = 12.0 * s;
        let accent = self.colors.accent;

        self.draw_terminal_preview_card(y, inner_x, inner_w, clip);

        // ── Typography ───────────────────────────────
        {
            let expanded =
                self.ui.settings_sections_open[SettingsSection::Typography.index()];
            let body_h = slider_h * 3.0;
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
                let tx = if rtl { card.x + card.w } else { card.x };
                let mut cy = body_y;
                self.slider(
                    &mut cy,
                    card.x,
                    card.w,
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
                    card.x,
                    card.w,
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
                    card.x,
                    card.w,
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

        // ── Terminal behavior ────────────────────────
        {
            let card_w = (inner_w - 24.0 * s).max(10.0);
            let row_gap = 8.0 * s;
            let label_size = 10.5 * s;
            let label_h = label_size * 1.35;
            let seg_h = 34.0 * s;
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
                self.settings_hint_height(msg.restore_session_hint, small_size, card_w);
            let body_h = label_h
                + 6.0 * s
                + seg_h
                + 12.0 * s
                + blink_h
                + row_gap
                + close_h
                + row_gap
                + confirm_h
                + row_gap
                + allow_h
                + row_gap
                + rdp_clipboard_h
                + row_gap
                + policy_h
                + row_gap
                + restore_h
                + 6.0 * s
                + restore_hint_h;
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
                let tx = if rtl { card.x + card.w } else { card.x };
                let mut cy = body_y;
                let cursor_label_w = self.measure_w(msg.cursor_style, FontFamily::Ui, label_size);
                let cursor_label_x = if rtl { tx - cursor_label_w } else { tx };
                self.text(
                    cursor_label_x,
                    cy,
                    label_size,
                    col(self.colors.fg, 0.9),
                    FontFamily::Ui,
                    msg.cursor_style,
                    false,
                    Some(clip.tuple()),
                );
                cy += label_h + 6.0 * s;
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
                self.segmented(card.x, cy, card.w, seg_h, rtl, &cursor_options, clip);
                cy += seg_h + 12.0 * s;

                cy += self.draw_settings_toggle_row(
                    card.x,
                    cy,
                    card.w,
                    msg.cursor_blink,
                    cursor_blink,
                    HitAction::CursorBlinkToggle,
                    clip,
                ) + row_gap;
                cy += self.draw_settings_toggle_row(
                    card.x,
                    cy,
                    card.w,
                    msg.close_on_exit,
                    close_on_exit,
                    HitAction::CloseOnExitToggle,
                    clip,
                ) + row_gap;
                cy += self.draw_settings_toggle_row(
                    card.x,
                    cy,
                    card.w,
                    msg.confirm_paste,
                    confirm_paste,
                    HitAction::ConfirmPasteToggle,
                    clip,
                ) + row_gap;
                cy += self.draw_settings_toggle_row(
                    card.x,
                    cy,
                    card.w,
                    msg.allow_osc52,
                    allow_osc52,
                    HitAction::AllowOsc52Toggle,
                    clip,
                ) + row_gap;
                cy += self.draw_settings_toggle_row(
                    card.x,
                    cy,
                    card.w,
                    msg.rdp_clipboard,
                    rdp_clipboard,
                    HitAction::RdpClipboardToggle,
                    clip,
                ) + row_gap;
                cy += self.draw_settings_choice_row(
                    card.x,
                    cy,
                    card.w,
                    msg.osc52_read_policy,
                    policy_value,
                    HitAction::Osc52ReadPolicyToggle,
                    clip,
                ) + row_gap;
                cy += self.draw_settings_toggle_row(
                    card.x,
                    cy,
                    card.w,
                    msg.restore_session,
                    restore_session,
                    HitAction::RestoreSessionToggle,
                    clip,
                );
                cy += 6.0 * s;
                let _ = self.draw_settings_hint(
                    tx,
                    cy,
                    card.w,
                    rtl,
                    msg.restore_session_hint,
                    small_size,
                    clip,
                );
            }
            *y += card_h + gap;
        }

        // ── Local display ────────────────────────────
        {
            let card_w = (inner_w - 24.0 * s).max(10.0);
            let display_running = crate::display::is_running();
            let auto_h =
                self.settings_toggle_row_height(msg.local_display_auto_start, card_w, s);
            let display_hint_h =
                self.settings_hint_height(msg.local_display_hint, small_size, card_w);
            let status_h = small_size * 1.35;
            let action_h = 40.0 * s;
            let body_h = auto_h
                + 6.0 * s
                + display_hint_h
                + 10.0 * s
                + status_h
                + 8.0 * s
                + action_h;
            let expanded =
                self.ui.settings_sections_open[SettingsSection::LocalDisplay.index()];
            let summary = if display_running {
                msg.local_display_running
            } else {
                msg.local_display_stopped
            };
            let (card, body_y, card_h) = self.settings_section_card(
                inner_x,
                *y,
                inner_w,
                msg.local_display,
                summary,
                expanded,
                HitAction::SettingsSectionToggle(SettingsSection::LocalDisplay),
                body_h,
                clip,
            );
            if expanded {
                let tx = if rtl { card.x + card.w } else { card.x };
                let mut cy = body_y;
                cy += self.draw_settings_toggle_row(
                    card.x,
                    cy,
                    card.w,
                    msg.local_display_auto_start,
                    self.config.local_display_auto_start,
                    HitAction::LocalDisplayAutoStartToggle,
                    clip,
                ) + 6.0 * s;
                cy += self.draw_settings_hint(
                    tx,
                    cy,
                    card.w,
                    rtl,
                    msg.local_display_hint,
                    small_size,
                    clip,
                ) + 10.0 * s;
                let status = if display_running {
                    msg.local_display_running
                } else {
                    msg.local_display_stopped
                };
                let status_color = if display_running {
                    col(accent, 1.0)
                } else {
                    self.colors.muted
                };
                self.text(
                    tx,
                    cy,
                    small_size,
                    status_color,
                    FontFamily::Ui,
                    status,
                    true,
                    Some(clip.tuple()),
                );
                cy += status_h + 8.0 * s;
                self.settings_action_button(
                    Rect::new(card.x, cy, card.w, action_h),
                    if display_running {
                        msg.local_display_stop
                    } else {
                        msg.local_display_start
                    },
                    HitAction::LocalDisplayStartStop,
                    clip,
                );
            }
            *y += card_h + gap;
        }

        // ── Shell (Android guest) ────────────────────
        #[cfg(target_os = "android")]
        {
            let title_size = 11.5 * s;
            let title_h = 16.0 * s;
            let hint_h = small_size * 1.35;
            let select_h = 40.0 * s;
            let pad_y = 12.0 * s;
            let shell_notice = if self.ui.shell_installing {
                Some((msg.shell_installing.to_string(), false))
            } else {
                self.ui.shell_notice.clone()
            };
            let notice_h = if shell_notice.is_some() {
                6.0 * s + hint_h
            } else {
                0.0
            };
            let card_h = pad_y * 2.0 + title_h + 10.0 * s + select_h + 8.0 * s + hint_h + notice_h;
            let (card, _outer) = self.settings_card(inner_x, *y, inner_w, card_h);
            let tx = if rtl { card.x + card.w } else { card.x };
            let mut cy = card.y;
            self.card_heading(tx, cy, rtl, msg.shell, title_size, clip);
            cy += title_h + 10.0 * s;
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
            self.segmented(card.x, cy, card.w, select_h, rtl, &shell_options, clip);
            cy += select_h + 8.0 * s;
            self.card_hint(tx, cy, card.w, rtl, msg.shell_hint, small_size, clip);
            cy += hint_h;
            if let Some((text, is_error)) = shell_notice {
                cy += 6.0 * s;
                let color = if is_error {
                    [0.95, 0.5, 0.5, 1.0]
                } else {
                    col(accent, 1.0)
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
        }

        // ── Android rootfs & storage essentials ───────
        #[cfg(target_os = "android")]
        {
            let reset_label = if self.ui.android_reset_confirm {
                msg.android_reset_rootfs_confirm
            } else {
                msg.android_reset_rootfs
            };
            let backup_label = if self.ui.android_backup_running {
                msg.android_backup_running
            } else {
                msg.android_backup_rootfs
            };
            let restore_label = if self.ui.android_restore_confirm {
                msg.android_restore_rootfs_confirm
            } else {
                msg.android_restore_rootfs
            };
            let usage_label = match self.ui.android_rootfs_usage {
                Some(bytes) => format!(
                    "{}  ·  {}",
                    msg.android_rootfs_usage,
                    crate::rootfs_util::format_storage_size(bytes)
                ),
                None => msg.android_rootfs_usage.to_string(),
            };
            let actions: Vec<(String, HitAction)> = vec![
                (usage_label, HitAction::AndroidRootfsUsage),
                (backup_label.to_string(), HitAction::AndroidBackupRootfs),
                (restore_label.to_string(), HitAction::AndroidRestoreRootfs),
                (
                    msg.android_grant_storage.to_string(),
                    HitAction::AndroidGrantStorage,
                ),
                (reset_label.to_string(), HitAction::AndroidResetRootfs),
            ];
            let btn_h = 34.0 * s;
            let btn_gap = 6.0 * s;
            let card_w = (inner_w - 24.0 * s).max(10.0);
            let status_h = if self.ui.android_storage_limited {
                self.settings_hint_height(msg.android_storage_limited_status, small_size, card_w)
                    + 8.0 * s
            } else {
                0.0
            };
            let body_h = status_h
                + actions.len() as f32 * btn_h
                + actions.len().saturating_sub(1) as f32 * btn_gap;
            let expanded =
                self.ui.settings_sections_open[SettingsSection::AndroidStorage.index()];
            let summary = match self.ui.android_rootfs_usage {
                Some(bytes) => crate::rootfs_util::format_storage_size(bytes),
                None => String::new(),
            };
            let (card, body_y, card_h) = self.settings_section_card(
                inner_x,
                *y,
                inner_w,
                msg.android_section,
                &summary,
                expanded,
                HitAction::SettingsSectionToggle(SettingsSection::AndroidStorage),
                body_h,
                clip,
            );
            if expanded {
                let tx = if rtl { card.x + card.w } else { card.x };
                let mut cy = body_y;
                if self.ui.android_storage_limited {
                    cy += self.draw_settings_hint(
                        tx,
                        cy,
                        card.w,
                        rtl,
                        msg.android_storage_limited_status,
                        small_size,
                        clip,
                    );
                    cy += 8.0 * s;
                }
                for (label, action) in actions {
                    let rect = Rect::new(card.x, cy, card.w, btn_h);
                    self.settings_action_button(rect, &label, action, clip);
                    cy += btn_h + btn_gap;
                }
            }
            *y += card_h + gap;
        }

        // ── Android background & maintenance ──────────
        #[cfg(target_os = "android")]
        {
            let card_w = (inner_w - 24.0 * s).max(10.0);
            let btn_h = 34.0 * s;
            let btn_gap = 6.0 * s;
            let guide_hint_h =
                self.settings_hint_height(msg.android_guide_hint, small_size, card_w);
            let boot_label = if self.ui.android_boot_enabled {
                msg.android_boot_disable
            } else {
                msg.android_boot_enable
            };
            let body_h = btn_h
                + 6.0 * s
                + guide_hint_h
                + 12.0 * s
                + btn_h
                + btn_gap
                + btn_h
                + btn_gap
                + btn_h;
            let expanded =
                self.ui.settings_sections_open[SettingsSection::AndroidMaintenance.index()];
            let (card, body_y, card_h) = self.settings_section_card(
                inner_x,
                *y,
                inner_w,
                msg.android_guide_title,
                "",
                expanded,
                HitAction::SettingsSectionToggle(SettingsSection::AndroidMaintenance),
                body_h,
                clip,
            );
            if expanded {
                let tx = if rtl { card.x + card.w } else { card.x };
                let mut cy = body_y;
                self.settings_action_button(
                    Rect::new(card.x, cy, card.w, btn_h),
                    msg.android_guide_open,
                    HitAction::AndroidGuide,
                    clip,
                );
                cy += btn_h + 6.0 * s;
                cy += self.draw_settings_hint(
                    tx,
                    cy,
                    card.w,
                    rtl,
                    msg.android_guide_hint,
                    small_size,
                    clip,
                );
                cy += 12.0 * s;
                self.settings_action_button(
                    Rect::new(card.x, cy, card.w, btn_h),
                    boot_label,
                    HitAction::AndroidBootToggle,
                    clip,
                );
                cy += btn_h + btn_gap;
                self.settings_action_button(
                    Rect::new(card.x, cy, card.w, btn_h),
                    msg.android_diagnostics,
                    HitAction::AndroidDiagnostics,
                    clip,
                );
                cy += btn_h + btn_gap;
                self.settings_action_button(
                    Rect::new(card.x, cy, card.w, btn_h),
                    msg.android_ignore_battery,
                    HitAction::AndroidIgnoreBattery,
                    clip,
                );
            }
            *y += card_h + gap;
        }

        // ── Android remote control ────────────────────
        #[cfg(target_os = "android")]
        {
            let card_w = (inner_w - 24.0 * s).max(10.0);
            let btn_h = 34.0 * s;
            let btn_gap = 6.0 * s;
            let rc_enabled = self.ui.android_rc_enabled;
            let token = self.ui.android_rc_token.clone();
            let rc_hint_h = self.settings_hint_height(msg.android_rc_hint, small_size, card_w);
            let token_hint_h = self.settings_hint_height(msg.android_rc_token_hint, small_size, card_w);
            let token_box_h = 38.0 * s;
            let body_h = if rc_enabled {
                rc_hint_h
                    + 8.0 * s
                    + token_hint_h
                    + 8.0 * s
                    + token_box_h
                    + 10.0 * s
                    + btn_h * 3.0
                    + btn_gap * 2.0
            } else {
                rc_hint_h + 8.0 * s + btn_h
            };
            let expanded =
                self.ui.settings_sections_open[SettingsSection::AndroidRemoteControl.index()];
            let (card, body_y, card_h) = self.settings_section_card(
                inner_x,
                *y,
                inner_w,
                msg.android_rc_section,
                "",
                expanded,
                HitAction::SettingsSectionToggle(SettingsSection::AndroidRemoteControl),
                body_h,
                clip,
            );
            if expanded {
                let tx = if rtl { card.x + card.w } else { card.x };
                let mut cy = body_y;
                cy += self.draw_settings_hint(
                    tx,
                    cy,
                    card.w,
                    rtl,
                    msg.android_rc_hint,
                    small_size,
                    clip,
                );
                cy += 8.0 * s;
                if rc_enabled {
                    cy += self.draw_settings_hint(
                        tx,
                        cy,
                        card.w,
                        rtl,
                        msg.android_rc_token_hint,
                        small_size,
                        clip,
                    );
                    cy += 8.0 * s;
                    let token_rect = Rect::new(card.x, cy, card.w, token_box_h);
                    self.bordered(
                        token_rect.x,
                        token_rect.y,
                        token_rect.w,
                        token_rect.h,
                        9.0 * s,
                        self.colors.control_bg,
                        1.0 * s,
                        self.colors.control_border,
                    );
                    let (token_text, token_color) = if token.is_empty() {
                        (msg.android_rc_disabled.to_string(), self.colors.muted)
                    } else {
                        (token, col(self.colors.fg, 0.98))
                    };
                    let shown = self.elide(
                        &token_text,
                        FontFamily::Mono,
                        10.5 * s,
                        (token_rect.w - 20.0 * s).max(10.0),
                    );
                    self.text_aligned(
                        token_rect,
                        &shown,
                        10.5 * s,
                        token_color,
                        FontFamily::Mono,
                        false,
                        Align::Center,
                        Some(clip.tuple()),
                    );
                    cy += token_box_h + 10.0 * s;
                    self.settings_action_button(
                        Rect::new(card.x, cy, card.w, btn_h),
                        msg.android_rc_copy,
                        HitAction::AndroidRcCopy,
                        clip,
                    );
                    cy += btn_h + btn_gap;
                    self.settings_action_button(
                        Rect::new(card.x, cy, card.w, btn_h),
                        msg.android_rc_regenerate,
                        HitAction::AndroidRcRegenerate,
                        clip,
                    );
                    cy += btn_h + btn_gap;
                    self.settings_action_button(
                        Rect::new(card.x, cy, card.w, btn_h),
                        msg.android_rc_disable,
                        HitAction::AndroidRcDisable,
                        clip,
                    );
                } else {
                    self.settings_action_button(
                        Rect::new(card.x, cy, card.w, btn_h),
                        msg.android_rc_enable,
                        HitAction::AndroidRcEnable,
                        clip,
                    );
                }
            }
            *y += card_h + gap;
        }
    }
}
