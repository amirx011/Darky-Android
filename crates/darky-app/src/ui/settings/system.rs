use super::*;

impl<'a> FrameBuilder<'a> {
    /// Flat action row used inside grouped Settings lists instead of stacked
    /// heavy pill cards.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    #[allow(clippy::too_many_arguments)]
    fn draw_settings_action_row(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        action: HitAction,
        clip: Rect,
        danger: bool,
        highlight: bool,
    ) {
        let s = self.s();
        let rtl = self.layout.rtl;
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
        let danger_color = if self.colors.light {
            col([185, 28, 28], 1.0)
        } else {
            col([252, 165, 165], 1.0)
        };
        let color = if danger {
            danger_color
        } else if highlight {
            col(self.colors.accent, 1.0)
        } else {
            col(self.colors.fg, 0.93)
        };
        let chev_w = 18.0 * s;
        let pad_x = 12.0 * s;
        let label_w = (w - pad_x * 2.0 - chev_w).max(10.0);
        let shown = self.elide(label, FontFamily::Ui, 12.8 * s, label_w);
        self.text_aligned(
            Rect::new(
                if rtl { x + pad_x + chev_w } else { x + pad_x },
                rect.y,
                label_w,
                rect.h,
            ),
            &shown,
            12.8 * s,
            color,
            FontFamily::Ui,
            highlight || danger,
            if rtl { Align::End } else { Align::Start },
            Some(clip.tuple()),
        );
        let chev = if rtl { "‹" } else { "›" };
        self.text_aligned(
            Rect::new(
                if rtl { x + pad_x } else { x + w - pad_x - chev_w },
                rect.y,
                chev_w,
                rect.h,
            ),
            chev,
            15.0 * s,
            if danger {
                danger_color
            } else {
                col(self.colors.fg, 0.35)
            },
            FontFamily::Ui,
            false,
            Align::Center,
            Some(clip.tuple()),
        );
        self.register(rect, action, Some(clip));
    }

    pub(crate) fn draw_settings_system(
        &mut self,
        y: &mut f32,
        inner_x: f32,
        inner_w: f32,
        clip: Rect,
    ) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let msg = self.msg();
        let small_size = 12.0 * s;
        let gap = 16.0 * s;
        let pad = 12.0 * s;
        let accent = self.colors.accent;

        // ── Local display ────────────────────────────
        {
            let inner = (inner_w - pad * 2.0).max(10.0);
            let display_running = crate::display::is_running();
            let auto_h =
                self.settings_toggle_row_height(msg.local_display_auto_start, inner_w, s);
            let display_hint_h =
                self.settings_hint_height(msg.local_display_hint, small_size, inner);
            let status_h = small_size * 1.35;
            let action_h = 42.0 * s;
            let body_h = 2.0 * s
                + auto_h
                + 6.0 * s
                + display_hint_h
                + 10.0 * s
                + status_h
                + 10.0 * s
                + action_h
                + 12.0 * s;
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
                let tx = if rtl {
                    card.x + card.w - pad
                } else {
                    card.x + pad
                };
                let mut cy = body_y + 2.0 * s;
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
                    inner,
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
                let sw = self.measure_w(status, FontFamily::Ui, small_size);
                let sx = if rtl { tx - sw } else { tx };
                self.text(
                    sx,
                    cy,
                    small_size,
                    status_color,
                    FontFamily::Ui,
                    status,
                    true,
                    Some(clip.tuple()),
                );
                cy += status_h + 10.0 * s;
                self.settings_action_button(
                    Rect::new(card.x + pad, cy, inner, action_h),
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

        // ── Android rootfs & storage essentials ───────
        #[cfg(target_os = "android")]
        {
            let row_h = 42.0 * s;
            let divider_h = 1.0 * s;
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
            let actions: Vec<(String, HitAction, bool)> = vec![
                (usage_label, HitAction::AndroidRootfsUsage, false),
                (backup_label.to_string(), HitAction::AndroidBackupRootfs, false),
                (restore_label.to_string(), HitAction::AndroidRestoreRootfs, false),
                (
                    msg.android_grant_storage.to_string(),
                    HitAction::AndroidGrantStorage,
                    false,
                ),
                (reset_label.to_string(), HitAction::AndroidResetRootfs, true),
            ];
            let inner = (inner_w - pad * 2.0).max(10.0);
            let storage_status = self.ui.android_storage_status(msg);
            let status_h = if let Some(status) = storage_status {
                self.settings_hint_height(status, small_size, inner) + 8.0 * s
            } else {
                0.0
            };
            let body_h = 2.0 * s
                + status_h
                + actions.len() as f32 * row_h
                + actions.len().saturating_sub(1) as f32 * divider_h
                + 4.0 * s;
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
                let tx = if rtl {
                    card.x + card.w - pad
                } else {
                    card.x + pad
                };
                let mut cy = body_y + 2.0 * s;
                if let Some(status) = storage_status {
                    cy += self.draw_settings_hint(
                        tx,
                        cy,
                        inner,
                        rtl,
                        status,
                        small_size,
                        clip,
                    );
                    cy += 8.0 * s;
                }
                let last = actions.len().saturating_sub(1);
                for (index, (label, action, danger)) in actions.into_iter().enumerate() {
                    let highlight = matches!(action, HitAction::AndroidRootfsUsage);
                    self.draw_settings_action_row(
                        card.x, cy, card.w, row_h, &label, action, clip, danger, highlight,
                    );
                    cy += row_h;
                    if index < last {
                        self.settings_divider(
                            card.x + pad,
                            cy,
                            (card.w - pad * 2.0).max(0.0),
                        );
                        cy += divider_h;
                    }
                }
            }
            *y += card_h + gap;
        }

        // ── Android background & maintenance ──────────
        #[cfg(target_os = "android")]
        {
            let row_h = 42.0 * s;
            let divider_h = 1.0 * s;
            let inner = (inner_w - pad * 2.0).max(10.0);
            let guide_hint_h =
                self.settings_hint_height(msg.android_guide_hint, small_size, inner);
            let boot_label = if self.ui.android_boot_enabled {
                msg.android_boot_disable
            } else {
                msg.android_boot_enable
            };
            let body_h = 2.0 * s
                + row_h
                + 4.0 * s
                + guide_hint_h
                + 8.0 * s
                + 3.0 * row_h
                + 3.0 * divider_h
                + 4.0 * s;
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
                let tx = if rtl {
                    card.x + card.w - pad
                } else {
                    card.x + pad
                };
                let mut cy = body_y + 2.0 * s;
                self.draw_settings_action_row(
                    card.x,
                    cy,
                    card.w,
                    row_h,
                    msg.android_guide_open,
                    HitAction::AndroidGuide,
                    clip,
                    false,
                    true,
                );
                cy += row_h + 4.0 * s;
                cy += self.draw_settings_hint(
                    tx,
                    cy,
                    inner,
                    rtl,
                    msg.android_guide_hint,
                    small_size,
                    clip,
                );
                cy += 8.0 * s;
                let rows = [
                    (
                        boot_label,
                        HitAction::AndroidBootToggle,
                        false,
                        false,
                    ),
                    (
                        msg.android_diagnostics,
                        HitAction::AndroidDiagnostics,
                        false,
                        false,
                    ),
                    (
                        msg.android_ignore_battery,
                        HitAction::AndroidIgnoreBattery,
                        false,
                        false,
                    ),
                ];
                let last = rows.len().saturating_sub(1);
                for (index, (label, action, danger, highlight)) in rows.into_iter().enumerate() {
                    self.draw_settings_action_row(
                        card.x, cy, card.w, row_h, label, action, clip, danger, highlight,
                    );
                    cy += row_h;
                    if index < last {
                        self.settings_divider(
                            card.x + pad,
                            cy,
                            (card.w - pad * 2.0).max(0.0),
                        );
                        cy += divider_h;
                    }
                }
            }
            *y += card_h + gap;
        }

        // ── Android remote control ────────────────────
        #[cfg(target_os = "android")]
        {
            let row_h = 42.0 * s;
            let divider_h = 1.0 * s;
            let inner = (inner_w - pad * 2.0).max(10.0);
            let rc_enabled = self.ui.android_rc_enabled;
            let token = self.ui.android_rc_token.clone();
            let rc_hint_h = self.settings_hint_height(msg.android_rc_hint, small_size, inner);
            let token_hint_h =
                self.settings_hint_height(msg.android_rc_token_hint, small_size, inner);
            let token_box_h = 42.0 * s;
            let body_h = if rc_enabled {
                2.0 * s
                    + rc_hint_h
                    + 8.0 * s
                    + token_hint_h
                    + 8.0 * s
                    + token_box_h
                    + 10.0 * s
                    + 3.0 * row_h
                    + 2.0 * divider_h
                    + 4.0 * s
            } else {
                2.0 * s + rc_hint_h + 8.0 * s + row_h + 4.0 * s
            };
            let expanded = self.ui.settings_sections_open
                [SettingsSection::AndroidRemoteControl.index()];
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
                let tx = if rtl {
                    card.x + card.w - pad
                } else {
                    card.x + pad
                };
                let mut cy = body_y + 2.0 * s;
                cy += self.draw_settings_hint(
                    tx,
                    cy,
                    inner,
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
                        inner,
                        rtl,
                        msg.android_rc_token_hint,
                        small_size,
                        clip,
                    );
                    cy += 8.0 * s;
                    let token_rect = Rect::new(card.x + pad, cy, inner, token_box_h);
                    self.rounded(
                        token_rect.x,
                        token_rect.y,
                        token_rect.w,
                        token_rect.h,
                        10.0 * s,
                        col(self.colors.bg, 0.45),
                    );
                    let (token_text, token_color) = if token.is_empty() {
                        (msg.android_rc_disabled.to_string(), self.colors.muted)
                    } else {
                        (token, col(self.colors.fg, 0.98))
                    };
                    let shown = self.elide(
                        &token_text,
                        FontFamily::Mono,
                        12.0 * s,
                        (token_rect.w - 24.0 * s).max(10.0),
                    );
                    self.text_aligned(
                        token_rect,
                        &shown,
                        12.0 * s,
                        token_color,
                        FontFamily::Mono,
                        false,
                        Align::Center,
                        Some(clip.tuple()),
                    );
                    cy += token_box_h + 10.0 * s;
                    let rows = [
                        (msg.android_rc_copy, HitAction::AndroidRcCopy, false),
                        (
                            msg.android_rc_regenerate,
                            HitAction::AndroidRcRegenerate,
                            false,
                        ),
                        (msg.android_rc_disable, HitAction::AndroidRcDisable, true),
                    ];
                    let last = rows.len().saturating_sub(1);
                    for (index, (label, action, danger)) in rows.into_iter().enumerate() {
                        self.draw_settings_action_row(
                            card.x, cy, card.w, row_h, label, action, clip, danger, false,
                        );
                        cy += row_h;
                        if index < last {
                            self.settings_divider(
                                card.x + pad,
                                cy,
                                (card.w - pad * 2.0).max(0.0),
                            );
                            cy += divider_h;
                        }
                    }
                } else {
                    self.draw_settings_action_row(
                        card.x,
                        cy,
                        card.w,
                        row_h,
                        msg.android_rc_enable,
                        HitAction::AndroidRcEnable,
                        clip,
                        false,
                        true,
                    );
                }
            }
            *y += card_h + gap;
        }
    }
}
