use super::*;

impl<'a> FrameBuilder<'a> {
    #[cfg(target_os = "android")]
    pub(crate) fn draw_guest_setup_modal(
        &mut self,
        full: Rect,
        setup: crate::android::GuestSetupView,
    ) {
        let s = self.s();
        let c = self.colors;
        let msg = self.msg();
        let rtl = self.layout.rtl;
        self.quad_clip = None;
        self.quad(full.x, full.y, full.w, full.h, [0.0, 0.0, 0.0, 0.72]);
        self.register(full, HitAction::Noop, None);

        let safe = self.modal_safe_rect();
        let pad = 20.0 * s;
        let card_w = (430.0 * s).min((safe.w - 24.0 * s).max(180.0));
        let content_w = (card_w - 2.0 * pad).max(60.0);
        let body_size = 11.0 * s;
        let line_h = body_size * 1.4;
        let failed = setup.error.is_some();
        let title = if failed {
            msg.android_setup_failed
        } else {
            msg.android_setup_title
        };
        let error_lines = setup
            .error
            .as_deref()
            .map(|err| self.wrap_text(err, FontFamily::Ui, body_size, content_w))
            .unwrap_or_default();
        let hint_lines = if failed {
            Vec::new()
        } else {
            self.wrap_text(msg.android_setup_hint, FontFamily::Ui, body_size, content_w)
        };
        let text_h = line_h * (error_lines.len().max(hint_lines.len()) as f32);
        let bar_h = 12.0 * s;
        let btn_h = 34.0 * s;
        let max_card_h = (safe.h - 24.0 * s).max(1.0);
        let card_h = (pad
            + 24.0 * s
            + line_h
            + 10.0 * s
            + text_h
            + 16.0 * s
            + if failed { btn_h + 12.0 * s } else { bar_h }
            + pad)
            .min(max_card_h);
        let card = Rect::new(
            safe.x + (safe.w - card_w).max(0.0) * 0.5,
            safe.y + (safe.h - card_h).max(0.0) * 0.5,
            card_w,
            card_h,
        );
        let card_bg = mix_rgb(c.panel_bg, [0, 0, 0], 0.12);
        self.bordered(
            card.x,
            card.y,
            card.w,
            card.h,
            14.0 * s,
            col(card_bg, 1.0),
            1.0 * s,
            col(c.fg, 0.14),
        );
        self.register(card, HitAction::Noop, None);

        let x = card.x + pad;
        let clip = Some((
            card.x + 4.0 * s,
            card.y,
            card.right() - 4.0 * s,
            card.bottom() - 4.0 * s,
        ));
        let align = if rtl { Align::End } else { Align::Start };
        let mut y = card.y + pad;
        self.text_aligned(
            Rect::new(x, y, content_w, 22.0 * s),
            title,
            15.0 * s,
            if failed {
                col(c.accent, 1.0)
            } else {
                col(c.fg, 1.0)
            },
            FontFamily::Ui,
            true,
            align,
            clip,
        );
        y += 24.0 * s;
        let status = if failed {
            String::new()
        } else {
            format!(
                "{}  {}%",
                msg.android_setup_progress,
                (setup.progress * 100.0).round() as i32
            )
        };
        if !status.is_empty() {
            self.text_aligned(
                Rect::new(x, y, content_w, line_h),
                &status,
                body_size,
                col(c.fg, 0.86),
                FontFamily::Ui,
                false,
                align,
                clip,
            );
            y += line_h + 10.0 * s;
        } else {
            y += 6.0 * s;
        }
        if failed {
            let button_y = card.bottom() - pad - btn_h;
            let error_clip = (
                card.x + 4.0 * s,
                y,
                card.right() - 4.0 * s,
                (button_y - 8.0 * s).max(y),
            );
            for line in &error_lines {
                if y + line_h > error_clip.3 + 0.5 {
                    break;
                }
                self.text_aligned(
                    Rect::new(x, y, content_w, line_h),
                    line,
                    body_size,
                    col(c.fg, 0.78),
                    FontFamily::Ui,
                    false,
                    align,
                    Some(error_clip),
                );
                y += line_h;
            }
            let show_cancel_restore = setup.restore_pending;
            let button_gap = 8.0 * s;
            let button_w = if show_cancel_restore {
                ((content_w - button_gap) * 0.5).min(180.0 * s)
            } else {
                content_w.min(180.0 * s)
            };
            let button_x = if rtl { x + content_w - button_w } else { x };
            let btn = Rect::new(button_x, button_y, button_w, btn_h);
            self.draw_dialog_button(
                btn,
                msg.android_setup_retry,
                true,
                HitAction::GuestSetupRetry,
            );
            if show_cancel_restore {
                let cancel_x = if rtl {
                    button_x - button_gap - button_w
                } else {
                    button_x + button_w + button_gap
                };
                let cancel_btn = Rect::new(cancel_x, button_y, button_w, btn_h);
                self.draw_dialog_button(
                    cancel_btn,
                    msg.android_setup_cancel_restore,
                    false,
                    HitAction::GuestSetupCancelRestore,
                );
            }
        } else {
            let bar_y = card.bottom() - pad - bar_h;
            let hint_clip = (
                card.x + 4.0 * s,
                y,
                card.right() - 4.0 * s,
                (bar_y - 8.0 * s).max(y),
            );
            for line in &hint_lines {
                if y + line_h > hint_clip.3 + 0.5 {
                    break;
                }
                self.text_aligned(
                    Rect::new(x, y, content_w, line_h),
                    line,
                    body_size,
                    col(c.fg, 0.72),
                    FontFamily::Ui,
                    false,
                    align,
                    Some(hint_clip),
                );
                y += line_h;
            }
            let bar = Rect::new(x, bar_y, content_w, bar_h);
            self.bordered(
                bar.x,
                bar.y,
                bar.w,
                bar.h,
                bar_h * 0.5,
                col(c.fg, 0.10),
                1.0 * s,
                col(c.fg, 0.16),
            );
            let frac = setup.progress.clamp(0.0, 1.0);
            if frac > 0.0 {
                let fill_w = (bar.w * frac).max(bar.h);
                let fill = if rtl {
                    Rect::new(bar.right() - fill_w, bar.y, fill_w, bar.h)
                } else {
                    Rect::new(bar.x, bar.y, fill_w, bar.h)
                };
                self.quad(fill.x, fill.y, fill.w, fill.h, col(c.accent, 0.85));
            }
        }
    }

    pub(crate) fn draw_android_help_modal(&mut self, full: Rect) {
        let s = self.s();
        let c = self.colors;
        let msg = self.msg();
        let rtl = self.layout.rtl;
        self.quad_clip = None;
        self.quad(full.x, full.y, full.w, full.h, [0.0, 0.0, 0.0, 0.46]);
        self.register(full, HitAction::Noop, None);

        let safe = self.modal_safe_rect();
        let pad = 18.0 * s;
        let card_w = (440.0 * s).min((safe.w - 24.0 * s).max(180.0));
        let content_w = (card_w - 2.0 * pad).max(60.0);
        let title_size = 15.0 * s;
        let body_size = 11.0 * s;
        let line_h = body_size * 1.35;
        let paragraph_gap = 6.0 * s;
        let btn_h = 34.0 * s;
        let btn_gap = 8.0 * s;

        let intro = self.wrap_text(
            msg.android_guide_intro,
            FontFamily::Ui,
            body_size,
            content_w,
        );
        let step1 = self.wrap_text(
            msg.android_guide_battery,
            FontFamily::Ui,
            body_size,
            content_w,
        );
        let step2 = self.wrap_text(
            msg.android_guide_phantom,
            FontFamily::Ui,
            body_size,
            content_w,
        );
        let step3 = self.wrap_text(
            msg.android_guide_notifications,
            FontFamily::Ui,
            body_size,
            content_w,
        );
        let mut content_h = 28.0 * s;
        for lines in [&intro, &step1, &step2, &step3] {
            content_h += lines.len() as f32 * line_h + paragraph_gap;
        }
        let buttons_h = btn_h * 2.0 + btn_gap;
        let card_h = (pad + content_h + buttons_h + pad).min((safe.h - 16.0 * s).max(1.0));
        let card = Rect::new(
            safe.x + (safe.w - card_w).max(0.0) * 0.5,
            safe.y + (safe.h - card_h).max(0.0) * 0.5,
            card_w,
            card_h,
        );
        let card_bg = mix_rgb(c.panel_bg, [0, 0, 0], 0.12);
        self.bordered(
            card.x,
            card.y,
            card.w,
            card.h,
            14.0 * s,
            col(card_bg, 1.0),
            1.0 * s,
            col(c.fg, 0.14),
        );
        self.register(card, HitAction::Noop, None);

        let content_x = card.x + pad;
        let content_clip = Some((
            card.x + 4.0 * s,
            card.y,
            card.right() - 4.0 * s,
            card.bottom() - pad - buttons_h,
        ));
        let align = if rtl { Align::End } else { Align::Start };
        let mut y = card.y + pad;
        self.text_aligned(
            Rect::new(content_x, y, content_w, 24.0 * s),
            msg.android_guide_title,
            title_size,
            col(c.fg, 1.0),
            FontFamily::Ui,
            true,
            align,
            content_clip,
        );
        y += 28.0 * s;
        for (lines, color) in [
            (&intro, col(c.fg, 0.82)),
            (&step1, col(c.fg, 0.96)),
            (&step2, col(c.fg, 0.96)),
            (&step3, col(c.fg, 0.96)),
        ] {
            for line in lines {
                self.text_aligned(
                    Rect::new(content_x, y, content_w, line_h),
                    line,
                    body_size,
                    color,
                    FontFamily::Ui,
                    false,
                    align,
                    content_clip,
                );
                y += line_h;
            }
            y += paragraph_gap;
        }

        let btn_w = (content_w - btn_gap) * 0.5;
        let (start_x, end_x) = if rtl {
            (content_x + btn_w + btn_gap, content_x)
        } else {
            (content_x, content_x + btn_w + btn_gap)
        };
        let row1_y = card.bottom() - pad - buttons_h;
        let row2_y = row1_y + btn_h + btn_gap;
        self.draw_dialog_button(
            Rect::new(start_x, row1_y, btn_w, btn_h),
            msg.android_guide_app_settings,
            false,
            HitAction::AndroidOpenAppSettings,
        );
        self.draw_dialog_button(
            Rect::new(end_x, row1_y, btn_w, btn_h),
            msg.android_guide_dev_options,
            false,
            HitAction::AndroidOpenDeveloperSettings,
        );
        self.draw_dialog_button(
            Rect::new(start_x, row2_y, btn_w, btn_h),
            msg.android_guide_allow_notifications,
            true,
            HitAction::AndroidAllowNotifications,
        );
        self.draw_dialog_button(
            Rect::new(end_x, row2_y, btn_w, btn_h),
            msg.android_guide_close,
            false,
            HitAction::AndroidGuideClose,
        );
    }
}
