use super::*;

impl<'a> FrameBuilder<'a> {
    pub(crate) fn draw_hosts_editor(&mut self, overlay: &HostsOverlay) {
        let Some(editor) = overlay.editor.clone() else {
            return;
        };
        let preedit = self.ui.preedit.clone();
        let s = self.s();
        let rtl = self.layout.rtl;
        let msg = self.msg();
        let align = if rtl { Align::End } else { Align::Start };
        let fg = col(self.colors.fg, 1.0);
        let muted = self.colors.muted;
        let accent = col(self.colors.accent, 1.0);
        let danger = col([235, 105, 105], 1.0);

        let limit = self.bottom_chrome_limit().max(120.0 * s);
        let area = Rect::new(0.0, 0.0, self.layout.width, limit);
        self.quad_clip = None;
        self.quad(area.x, area.y, area.w, area.h, [0.0, 0.0, 0.0, 0.55]);
        self.register(area, HitAction::HostsEditorCancel, None);

        let margin = 12.0 * s;
        let w = (560.0 * s).min((area.w - 2.0 * margin).max(120.0));
        let max_h = (area.h - 2.0 * margin).max(120.0);
        let footer_h = 56.0 * s;
        let header_h = 50.0 * s;
        let field_row_h = 64.0 * s;
        let toggle_row_h = 46.0 * s;
        let fields_h: f32 = editor.fields.len() as f32 * field_row_h;
        let toggles_h: f32 = editor.toggles.len() as f32 * toggle_row_h;
        let note_h = if editor.note.is_empty() { 0.0 } else { 22.0 * s };
        let error_h = if editor.error.is_some() { 22.0 * s } else { 0.0 };
        let content_h = 10.0 * s + fields_h + toggles_h + note_h + error_h + 10.0 * s;
        let card_h = (header_h + content_h + footer_h).min(max_h);
        let x = area.x + (area.w - w) * 0.5;
        let y = (area.y + (area.h - card_h) * 0.5).max(area.y + 4.0 * s);

        let card_bg = col(self.colors.panel_bg, 1.0);
        let card_border = self.colors.control_border;
        self.rounded(x, y, w, card_h, 16.0 * s, card_bg);
        self.bordered(x, y, w, card_h, 16.0 * s, card_bg, 1.0 * s, card_border);

        let pad = 16.0 * s;
        let inner_x = x + pad;
        let inner_w = (w - 2.0 * pad).max(10.0);

        let header = Rect::new(x, y, w, header_h);
        let hclip = clip_tuple(header);
        let title_w = (inner_w - 52.0 * s).max(10.0);
        let title_shown = self.elide(&editor.title, FontFamily::Ui, 15.5 * s, title_w);
        self.text_aligned(
            Rect::new(inner_x, y + 11.0 * s, title_w, 26.0 * s),
            &title_shown,
            15.5 * s,
            fg,
            FontFamily::Ui,
            true,
            align,
            hclip,
        );
        let close_size = 42.0 * s;
        let close = Rect::new(
            if rtl { inner_x } else { inner_x + inner_w - close_size },
            y + (header_h - close_size) * 0.5,
            close_size,
            close_size,
        );
        if self.hovered(&close) {
            self.rounded(close.x, close.y, close.w, close.h, 10.0 * s, self.colors.control_bg_hover);
        }
        self.text_aligned(close, "×", 21.0 * s, muted, FontFamily::Ui, false, Align::Center, hclip);
        self.register(close, HitAction::HostsEditorCancel, Some(header));

        let body = Rect::new(
            x + 1.0 * s,
            y + header_h,
            w - 2.0 * s,
            (card_h - header_h - footer_h).max(1.0),
        );
        let body_clip = clip_tuple(body);
        let max_scroll = (content_h - body.h).max(0.0);
        let mut scroll = self.ui.hosts_scroll.clamp(0.0, max_scroll);

        if self.ui.hosts_editor_reveal {
            self.ui.hosts_editor_reveal = false;
            let target = if let Some(fi) = editor.fields.iter().position(|f| f.field == editor.focus) {
                Some((10.0 * s + fi as f32 * field_row_h, 60.0 * s))
            } else {
                editor.toggles.iter().position(|t| t.field == editor.focus).map(|ti| {
                    (
                        10.0 * s + fields_h + ti as f32 * toggle_row_h,
                        42.0 * s,
                    )
                })
            };
            if let Some((top, h)) = target {
                let reveal_margin = 10.0 * s;
                if top < scroll + reveal_margin {
                    scroll = top - reveal_margin;
                } else if top + h > scroll + body.h - reveal_margin {
                    scroll = top + h - body.h + reveal_margin;
                }
                scroll = scroll.clamp(0.0, max_scroll);
            }
        }
        self.ui.hosts_scroll = scroll;
        self.ui.max_hosts_scroll = max_scroll;

        self.quad_clip = Some(body);
        let mut cy = body.y + 10.0 * s - scroll;
        let label_h = 15.0 * s;
        let input_h = 42.0 * s;
        for field in &editor.fields {
            let row_top = cy;
            if row_top + 60.0 * s > body.y && row_top < body.bottom() {
                self.text_aligned(
                    Rect::new(inner_x, row_top, inner_w, label_h),
                    &field.label,
                    11.0 * s,
                    muted,
                    FontFamily::Ui,
                    true,
                    align,
                    body_clip,
                );
                let input = Rect::new(inner_x, row_top + 17.0 * s, inner_w, input_h);
                let focused = editor.focus == field.field;
                let input_bg = self.colors.control_bg;
                if focused {
                    self.bordered(
                        input.x,
                        input.y,
                        input.w,
                        input.h,
                        10.0 * s,
                        input_bg,
                        1.6 * s,
                        accent,
                    );
                } else {
                    self.rounded(input.x, input.y, input.w, input.h, 10.0 * s, input_bg);
                }
                let text_rect = Rect::new(
                    input.x + 11.0 * s,
                    input.y,
                    (input.w - 22.0 * s).max(10.0),
                    input.h,
                );
                if focused {
                    self.draw_input_tail(
                        text_rect,
                        &field.value,
                        &field.placeholder,
                        &preedit,
                        13.0 * s,
                        fg,
                        muted,
                        FontFamily::Ui,
                        align,
                        body_clip,
                    );
                } else if field.value.is_empty() {
                    let shown =
                        self.elide(&field.placeholder, FontFamily::Ui, 13.0 * s, text_rect.w);
                    self.text_aligned(
                        text_rect,
                        &shown,
                        13.0 * s,
                        muted,
                        FontFamily::Ui,
                        false,
                        align,
                        body_clip,
                    );
                } else {
                    let shown = self.elide(&field.value, FontFamily::Ui, 13.0 * s, text_rect.w);
                    self.text_aligned(
                        text_rect,
                        &shown,
                        13.0 * s,
                        fg,
                        FontFamily::Ui,
                        false,
                        align,
                        body_clip,
                    );
                }
                self.register(input, HitAction::HostsEditorField(field.field), Some(body));
            }
            cy += field_row_h;
        }

        for toggle in &editor.toggles {
            let row = Rect::new(inner_x, cy + 1.0 * s, inner_w, 42.0 * s);
            if row.bottom() > body.y && row.y < body.bottom() {
                let row_bg = if self.hovered(&row) {
                    self.colors.control_bg_hover
                } else {
                    self.colors.control_bg
                };
                self.rounded(row.x, row.y, row.w, row.h, 10.0 * s, row_bg);
                let sw = 42.0 * s;
                let sh = 24.0 * s;
                let sx = if rtl {
                    inner_x + 10.0 * s
                } else {
                    inner_x + inner_w - sw - 10.0 * s
                };
                let sy = row.y + (row.h - sh) * 0.5;
                let label_w = (inner_w - sw - 32.0 * s).max(10.0);
                let lx = if rtl {
                    inner_x + inner_w - label_w - 10.0 * s
                } else {
                    inner_x + 12.0 * s
                };
                let shown = self.elide(&toggle.label, FontFamily::Ui, 12.5 * s, label_w);
                self.text_aligned(
                    Rect::new(lx, row.y, label_w, row.h),
                    &shown,
                    12.5 * s,
                    fg,
                    FontFamily::Ui,
                    false,
                    align,
                    body_clip,
                );
                let off = self.colors.track;
                self.rounded(sx, sy, sw, sh, sh * 0.5, if toggle.checked { accent } else { off });
                let knob = sh - 6.0 * s;
                let kx = if toggle.checked {
                    if rtl { sx + 3.0 * s } else { sx + sw - knob - 3.0 * s }
                } else if rtl {
                    sx + sw - knob - 3.0 * s
                } else {
                    sx + 3.0 * s
                };
                self.rounded(kx, sy + 3.0 * s, knob, knob, knob * 0.5, fg);
                self.register(row, HitAction::HostsEditorToggle(toggle.field), Some(body));
            }
            cy += toggle_row_h;
        }

        if !editor.note.is_empty() {
            if cy + 22.0 * s > body.y && cy < body.bottom() {
                let shown = self.elide(&editor.note, FontFamily::Ui, 11.5 * s, inner_w);
                self.text_aligned(
                    Rect::new(inner_x, cy + 1.0 * s, inner_w, 19.0 * s),
                    &shown,
                    11.5 * s,
                    muted,
                    FontFamily::Ui,
                    false,
                    align,
                    body_clip,
                );
            }
            cy += note_h;
        }
        if let Some(error) = editor.error.as_ref() {
            if cy + 22.0 * s > body.y && cy < body.bottom() {
                let shown = self.elide(error, FontFamily::Ui, 12.0 * s, inner_w);
                self.text_aligned(
                    Rect::new(inner_x, cy + 1.0 * s, inner_w, 19.0 * s),
                    &shown,
                    12.0 * s,
                    danger,
                    FontFamily::Ui,
                    true,
                    align,
                    body_clip,
                );
            }
        }
        self.quad_clip = None;

        let footer = Rect::new(x, y + card_h - footer_h, w, footer_h);
        let btn_y = footer.y + (footer_h - 42.0 * s) * 0.5;
        let btn_h = 42.0 * s;
        let gap = 8.0 * s;
        let mut save_w = 96.0 * s;
        let mut cancel_w = 80.0 * s;
        let mut delete_w = 80.0 * s;
        let total = save_w + cancel_w + if editor.editing { delete_w + gap } else { 0.0 } + gap;
        if total > inner_w {
            let k = (inner_w / total).max(0.4);
            save_w *= k;
            cancel_w *= k;
            delete_w *= k;
        }
        let save = Rect::new(
            if rtl { inner_x } else { inner_x + inner_w - save_w },
            btn_y,
            save_w,
            btn_h,
        );
        self.draw_editor_button(save, msg.hosts_save, accent, true, HitAction::HostsEditorSave, footer);
        let cancel = Rect::new(
            if rtl { save.right() + gap } else { save.x - gap - cancel_w },
            btn_y,
            cancel_w,
            btn_h,
        );
        self.draw_editor_button(cancel, msg.hosts_cancel, fg, false, HitAction::HostsEditorCancel, footer);
        if editor.editing {
            let delete = Rect::new(
                if rtl {
                    cancel.right() + gap
                } else {
                    cancel.x - gap - delete_w
                },
                btn_y,
                delete_w,
                btn_h,
            );
            self.draw_editor_button(delete, msg.hosts_delete, danger, false, HitAction::HostsEditorDelete, footer);
        }
    }

    fn draw_editor_button(
        &mut self,
        rect: Rect,
        label: &str,
        color: [f32; 4],
        filled: bool,
        action: HitAction,
        clip_rect: Rect,
    ) {
        let s = self.s();
        let hover = self.hovered(&rect);
        let bg = if filled {
            if hover {
                self.colors.control_bg_hover
            } else {
                self.colors.accent_bg
            }
        } else if hover {
            self.colors.control_bg_hover
        } else {
            self.colors.control_bg
        };
        self.rounded(rect.x, rect.y, rect.w, rect.h, 10.0 * s, bg);
        let shown = self.elide(label, FontFamily::Ui, 12.0 * s, (rect.w - 10.0 * s).max(10.0));
        self.text_aligned(
            rect,
            &shown,
            12.0 * s,
            color,
            FontFamily::Ui,
            filled,
            Align::Center,
            clip_tuple(clip_rect),
        );
        self.register(rect, action, Some(clip_rect));
    }
}
