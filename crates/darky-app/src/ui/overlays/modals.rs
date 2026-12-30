use super::*;

impl<'a> FrameBuilder<'a> {
    pub(crate) fn draw_paste_modal(&mut self) {
        let msg = self.msg();
        self.draw_confirm_modal(
            msg.paste_title,
            msg.paste_line1,
            msg.paste_line2,
            msg.paste_confirm,
            msg.paste_cancel,
            HitAction::PasteConfirm,
            HitAction::PasteCancel,
        );
    }

    pub(crate) fn draw_clipboard_read_modal(&mut self) {
        let msg = self.msg();
        self.draw_confirm_modal(
            msg.clipboard_read_title,
            msg.clipboard_read_line1,
            msg.clipboard_read_line2,
            msg.clipboard_read_confirm,
            msg.clipboard_read_cancel,
            HitAction::ClipboardReadConfirm,
            HitAction::ClipboardReadCancel,
        );
    }

    pub(crate) fn draw_android_storage_modal(&mut self) {
        let msg = self.msg();
        self.draw_confirm_modal(
            msg.android_storage_title,
            msg.android_storage_line1,
            msg.android_storage_line2,
            msg.android_storage_grant,
            msg.android_storage_continue,
            HitAction::AndroidStorageGrant,
            HitAction::AndroidStorageContinue,
        );
    }

    pub(crate) fn draw_zmodem_confirm_modal(&mut self, confirm: ZmodemConfirmOverlay) {
        let msg = self.msg();
        let (line1, line_template) = match confirm.kind {
            crate::zmodem::ZmodemKind::Download => (
                msg.zmodem_confirm_download,
                msg.zmodem_confirm_destination_download,
            ),
            crate::zmodem::ZmodemKind::Upload => (
                msg.zmodem_confirm_upload,
                msg.zmodem_confirm_destination_upload,
            ),
        };
        let line2 = crate::i18n::fmt_arg(line_template, confirm.destination);
        self.draw_confirm_modal(
            msg.zmodem_confirm_title,
            line1,
            &line2,
            msg.zmodem_confirm_allow,
            msg.zmodem_confirm_cancel,
            HitAction::ZmodemConfirm,
            HitAction::ZmodemCancel,
        );
    }

    pub(crate) fn draw_rdp_tofu_modal(&mut self, tofu: TofuConfirmOverlay) {
        let msg = self.msg();
        let endpoint = format!("{}:{}", tofu.host, tofu.port);
        let (line1, line2, confirm_label) = match tofu.expected.as_deref() {
            Some(expected) => (
                crate::i18n::fmt_args(msg.rdp_tofu_mismatch, &[&endpoint, expected]),
                crate::i18n::fmt_arg(msg.rdp_tofu_fingerprint, &tofu.fingerprint),
                msg.rdp_tofu_replace,
            ),
            None => (
                crate::i18n::fmt_arg(msg.rdp_tofu_unknown, &endpoint),
                crate::i18n::fmt_arg(msg.rdp_tofu_fingerprint, &tofu.fingerprint),
                msg.rdp_tofu_trust,
            ),
        };
        self.draw_confirm_modal(
            msg.rdp_tofu_title,
            &line1,
            &line2,
            confirm_label,
            msg.rdp_tofu_reject,
            HitAction::RdpTofuAccept,
            HitAction::RdpTofuReject,
        );
    }

    pub(crate) fn draw_rdp_credential_modal(&mut self, prompt: CredentialOverlay) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let align = if rtl { Align::End } else { Align::Start };
        let msg = self.msg();
        let endpoint = format!("{}:{}", prompt.host, prompt.port);
        let host_line = crate::i18n::fmt_arg(msg.rdp_credentials_host, &endpoint);
        let full = Rect::new(0.0, 0.0, self.layout.width, self.layout.height);
        self.quad(full.x, full.y, full.w, full.h, [0.0, 0.0, 0.0, 0.45]);
        self.register(full, HitAction::Noop, None);
        let safe = self.modal_safe_rect();
        let margin = 14.0 * s;
        let w = (380.0 * s)
            .min((safe.w - 2.0 * margin).max(140.0 * s))
            .max(1.0);
        let pad = 16.0 * s;
        let content_w = (w - 2.0 * pad).max(1.0);
        let title_size = 15.0 * s;
        let host_size = 11.5 * s;
        let label_size = 11.0 * s;
        let font = 13.0 * s;
        let title_line_h = title_size * 1.35;
        let host_line_h = host_size * 1.35;
        let label_h = label_size * 1.35;
        let mut label_gap = 4.0 * s;
        let mut field_h = 34.0 * s;
        let mut field_gap = 10.0 * s;
        let btn_h = 34.0 * s;
        let btn_gap = 10.0 * s;
        let btn_row_gap = 14.0 * s;
        let header_h = title_line_h + 4.0 * s + host_line_h + 12.0 * s;
        let max_h = (safe.h - 16.0 * s).max(1.0);
        let base_fields_h = 3.0 * (label_h + label_gap + field_h) + 2.0 * field_gap;
        let available_fields_h = (max_h - (pad * 2.0 + header_h + btn_row_gap + btn_h)).max(1.0);
        if base_fields_h > available_fields_h {
            let labels_h = 3.0 * label_h;
            let flexible_h = 3.0 * (label_gap + field_h) + 2.0 * field_gap;
            let scale = if flexible_h > 0.0 {
                ((available_fields_h - labels_h).max(0.0) / flexible_h).clamp(0.25, 1.0)
            } else {
                1.0
            };
            field_h = (field_h * scale).max(10.0 * s);
            label_gap = (label_gap * scale).max(1.0 * s);
            field_gap = (field_gap * scale).max(2.0 * s);
        }
        let fields_block_h = 3.0 * (label_h + label_gap + field_h) + 2.0 * field_gap;
        let content_h = header_h + fields_block_h;
        let min_h = (pad * 2.0
            + header_h
            + label_h
            + label_gap
            + field_h
            + btn_row_gap
            + btn_h)
            .min(max_h);
        let h = (pad * 2.0 + content_h + btn_row_gap + btn_h)
            .min(max_h)
            .max(min_h);
        let x = safe.x + ((safe.w - w).max(0.0) * 0.5);
        let y = safe.y + ((safe.h - h).max(0.0) * 0.5);
        self.bordered(
            x,
            y,
            w,
            h,
            12.0 * s,
            col(self.colors.panel_bg, 0.99),
            1.0 * s,
            self.colors.control_border,
        );
        self.register(Rect::new(x, y, w, h), HitAction::Noop, None);
        let btn_y = y + h - pad - btn_h;
        let mut cy = y + pad;
        let title = msg.rdp_credentials_title;
        self.text_aligned(
            Rect::new(x + pad, cy, content_w, title_line_h),
            title,
            title_size,
            col(self.colors.fg, 0.98),
            FontFamily::Ui,
            true,
            align,
            None,
        );
        cy += title_line_h + 4.0 * s;
        self.text_aligned(
            Rect::new(x + pad, cy, content_w, host_line_h),
            &host_line,
            host_size,
            self.colors.muted,
            FontFamily::Ui,
            false,
            align,
            None,
        );
        cy += host_line_h + 12.0 * s;

        let preedit = self.ui.preedit.clone();
        let masked_preedit = "•".repeat(preedit.chars().count());
        let password = "•".repeat(prompt.password_len);
        let username_preedit = if prompt.focus == RdpCredentialField::Username {
            preedit.as_str()
        } else {
            ""
        };
        let domain_preedit = if prompt.focus == RdpCredentialField::Domain {
            preedit.as_str()
        } else {
            ""
        };
        let password_preedit = if prompt.focus == RdpCredentialField::Password {
            masked_preedit.as_str()
        } else {
            ""
        };
        let fields = [
            (
                RdpCredentialField::Username,
                msg.rdp_username,
                msg.rdp_username_placeholder,
                prompt.username.as_str(),
                username_preedit,
            ),
            (
                RdpCredentialField::Domain,
                msg.rdp_domain,
                msg.rdp_domain_placeholder,
                prompt.domain.as_str(),
                domain_preedit,
            ),
            (
                RdpCredentialField::Password,
                msg.rdp_password,
                msg.rdp_password_placeholder,
                password.as_str(),
                password_preedit,
            ),
        ];
        // Keep form fields below the button row even when a small screen or an
        // open IME shrinks the modal; the buttons must always stay pressable.
        let fields_clip = Rect::new(
            x,
            y,
            w,
            (btn_y - 2.0 * s - y).max(0.0),
        );
        let prev_clip = self.quad_clip.replace(fields_clip);
        for (kind, label, placeholder, value, field_preedit) in fields {
            self.text_aligned(
                Rect::new(x + pad, cy, content_w, label_h),
                label,
                label_size,
                self.colors.muted,
                FontFamily::Ui,
                false,
                align,
                Some(fields_clip.tuple()),
            );
            cy += label_h + label_gap;
            let rect = Rect::new(x + pad, cy, content_w, field_h);
            let focused = kind == prompt.focus;
            let border = if focused {
                col(self.colors.accent, 0.85)
            } else {
                self.colors.control_border
            };
            self.bordered(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                8.0 * s,
                self.colors.control_bg,
                if focused { 1.5 * s } else { 1.0 * s },
                border,
            );
            self.register(
                rect,
                HitAction::RdpCredentialField(kind),
                Some(fields_clip),
            );
            let input_rect = Rect::new(
                rect.x + 10.0 * s,
                rect.y,
                (rect.w - 20.0 * s).max(1.0),
                rect.h,
            );
            let field_clip = rect
                .intersect(&fields_clip)
                .map(|clipped| clipped.tuple());
            self.draw_input_tail(
                input_rect,
                value,
                placeholder,
                field_preedit,
                font,
                col(self.colors.fg, 0.98),
                self.colors.muted,
                FontFamily::Ui,
                align,
                field_clip,
            );
            cy += field_h + field_gap;
        }
        self.quad_clip = prev_clip;

        let btn_w = ((w - 2.0 * pad - btn_gap) * 0.5).max(1.0);
        let (connect_x, cancel_x) = if rtl {
            (x + pad + btn_w + btn_gap, x + pad)
        } else {
            (x + pad, x + pad + btn_w + btn_gap)
        };
        self.draw_dialog_button(
            Rect::new(connect_x, btn_y, btn_w, btn_h),
            msg.rdp_connect,
            true,
            HitAction::RdpCredentialConnect,
        );
        self.draw_dialog_button(
            Rect::new(cancel_x, btn_y, btn_w, btn_h),
            msg.rdp_cancel,
            false,
            HitAction::RdpCredentialCancel,
        );
    }

    /// Shared confirmation modal used by unsafe-paste and clipboard-read
    /// prompts. Sizes to wrapped content, stays within the viewport, mirrors
    /// for RTL, and elides button labels that do not fit.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_confirm_modal(
        &mut self,
        title: &str,
        line1: &str,
        line2: &str,
        confirm_label: &str,
        cancel_label: &str,
        confirm_action: HitAction,
        cancel_action: HitAction,
    ) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let full = Rect::new(0.0, 0.0, self.layout.width, self.layout.height);
        self.quad(full.x, full.y, full.w, full.h, [0.0, 0.0, 0.0, 0.45]);
        self.register(full, HitAction::Noop, None);
        let safe = self.modal_safe_rect();
        let margin = 14.0 * s;
        let w = (430.0 * s)
            .min((safe.w - 2.0 * margin).max(120.0 * s))
            .max(1.0);
        let pad = 18.0 * s;
        let content_w = (w - 2.0 * pad).max(1.0);
        let title_size = 15.0 * s;
        let body_size = 12.5 * s;
        let title_line_h = title_size * 1.35;
        let body_line_h = body_size * 1.35;
        let title_lines = self.wrap_text(title, FontFamily::Ui, title_size, content_w);
        let line1_lines = self.wrap_text(line1, FontFamily::Ui, body_size, content_w);
        let line2_lines = self.wrap_text(line2, FontFamily::Ui, body_size, content_w);
        let title_h = title_lines.len() as f32 * title_line_h;
        let body_h = (line1_lines.len() + line2_lines.len()) as f32 * body_line_h
            + if !line1_lines.is_empty() && !line2_lines.is_empty() {
                3.0 * s
            } else {
                0.0
            };
        let btn_h = 34.0 * s;
        let btn_gap = 10.0 * s;
        let btn_row_gap = 14.0 * s;
        let content_h = title_h + 10.0 * s + body_h;
        let max_h = (safe.h - 16.0 * s).max(1.0);
        let min_h = (pad * 2.0 + title_line_h + 10.0 * s + btn_row_gap + btn_h).min(max_h);
        let h = (pad + content_h + btn_row_gap + btn_h + pad)
            .min(max_h)
            .max(min_h);
        let x = safe.x + ((safe.w - w).max(0.0) * 0.5);
        let y = safe.y + ((safe.h - h).max(0.0) * 0.5);
        self.bordered(
            x,
            y,
            w,
            h,
            12.0 * s,
            col(self.colors.panel_bg, 0.99),
            1.0 * s,
            self.colors.control_border,
        );
        let btn_y = y + h - pad - btn_h;
        let text_clip = Some((
            x + pad,
            y + pad,
            x + w - pad,
            (btn_y - 8.0 * s).max(y + pad),
        ));
        let align = if rtl { Align::End } else { Align::Start };
        let mut ty = y + pad;
        for line in &title_lines {
            self.text_aligned(
                Rect::new(x + pad, ty, content_w, title_line_h),
                line,
                title_size,
                col(self.colors.fg, 0.98),
                FontFamily::Ui,
                true,
                align,
                text_clip,
            );
            ty += title_line_h;
        }
        ty += 10.0 * s;
        for line in &line1_lines {
            self.text_aligned(
                Rect::new(x + pad, ty, content_w, body_line_h),
                line,
                body_size,
                self.colors.muted,
                FontFamily::Ui,
                false,
                align,
                text_clip,
            );
            ty += body_line_h;
        }
        if !line1_lines.is_empty() && !line2_lines.is_empty() {
            ty += 3.0 * s;
        }
        for line in &line2_lines {
            self.text_aligned(
                Rect::new(x + pad, ty, content_w, body_line_h),
                line,
                body_size,
                self.colors.muted,
                FontFamily::Ui,
                false,
                align,
                text_clip,
            );
            ty += body_line_h;
        }

        let btn_w = ((w - 2.0 * pad - btn_gap) * 0.5).max(1.0);
        let (confirm_x, cancel_x) = if rtl {
            (x + pad + btn_w + btn_gap, x + pad)
        } else {
            (x + pad, x + pad + btn_w + btn_gap)
        };
        let confirm_rect = Rect::new(confirm_x, btn_y, btn_w, btn_h);
        let cancel_rect = Rect::new(cancel_x, btn_y, btn_w, btn_h);
        // Reuse the shared dialog button styling so the primary confirm
        // action carries an accent fill/border at rest instead of relying on
        // hover, which touchscreens never deliver.
        self.draw_dialog_button(confirm_rect, confirm_label, true, confirm_action);
        self.draw_dialog_button(cancel_rect, cancel_label, false, cancel_action);
    }
}
