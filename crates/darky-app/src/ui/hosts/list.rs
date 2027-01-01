use super::*;

impl<'a> FrameBuilder<'a> {
    pub(crate) fn draw_hosts_list(
        &mut self,
        overlay: &HostsOverlay,
        body: Rect,
        inner_x: f32,
        inner_w: f32,
        panel: Rect,
    ) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let msg = self.msg();
        let align = if rtl { Align::End } else { Align::Start };
        let fg = col(self.colors.fg, 1.0);
        let muted = self.colors.muted;
        let accent = col(self.colors.accent, 1.0);
        let bclip = clip_tuple(body);
        let row_h = crate::HOSTS_ROW_HEIGHT * s;
        let group_h = 26.0 * s;
        let editor_open = overlay.editor.is_some();

        if overlay.rows.is_empty() {
            let has_query = !overlay.query.trim().is_empty();
            let (title, desc) = if has_query {
                (msg.hosts_empty_search, "")
            } else {
                (
                    msg.hosts_empty_title,
                    match overlay.tab {
                        HostsTab::Ssh => msg.hosts_empty_ssh,
                        HostsTab::Rdp => msg.hosts_empty_rdp,
                    },
                )
            };
            let icon = 52.0 * s;
            let title_h = 22.0 * s;
            let desc_size = 12.0 * s;
            let desc_line_h = desc_size * 1.4;
            let desc_w = (inner_w - 28.0 * s).max(60.0);
            let desc_lines = if desc.is_empty() {
                Vec::new()
            } else {
                self.wrap_text(desc, FontFamily::Ui, desc_size, desc_w)
            };
            let desc_h = if desc_lines.is_empty() {
                0.0
            } else {
                8.0 * s + desc_lines.len() as f32 * desc_line_h
            };
            let content_h = icon + 14.0 * s + title_h + desc_h;
            let cy = body.y + ((body.h - content_h) * 0.5).max(16.0 * s);
            let icon_rect = Rect::new(inner_x + (inner_w - icon) * 0.5, cy, icon, icon);
            self.rounded(
                icon_rect.x,
                icon_rect.y,
                icon_rect.w,
                icon_rect.h,
                16.0 * s,
                self.colors.accent_bg,
            );
            self.text_aligned(
                icon_rect,
                "+",
                26.0 * s,
                accent,
                FontFamily::Ui,
                false,
                Align::Center,
                bclip,
            );
            let title_y = icon_rect.bottom() + 14.0 * s;
            let title_shown = self.elide(title, FontFamily::Ui, 16.0 * s, inner_w);
            self.text_aligned(
                Rect::new(inner_x, title_y, inner_w, title_h),
                &title_shown,
                16.0 * s,
                fg,
                FontFamily::Ui,
                true,
                Align::Center,
                bclip,
            );
            let mut dy = title_y + title_h + 8.0 * s;
            for line in &desc_lines {
                self.text_aligned(
                    Rect::new(inner_x, dy, inner_w, desc_line_h),
                    line,
                    desc_size,
                    muted,
                    FontFamily::Ui,
                    false,
                    Align::Center,
                    bclip,
                );
                dy += desc_line_h;
            }
            if !editor_open {
                self.ui.hosts_visible_rows = 0;
                self.ui.max_hosts_scroll = 0.0;
                self.ui.hosts_scroll = 0.0;
            }
            return;
        }

        let first_saved = overlay.rows.iter().position(|row| !row.config);
        let first_config = overlay.rows.iter().position(|row| row.config);
        let mut content_h = 0.0;
        if first_saved.is_some() && first_config.is_some() {
            content_h += group_h;
        }
        if first_config.is_some() {
            content_h += group_h;
        }
        content_h += overlay.rows.len() as f32 * row_h;
        let max_scroll = (content_h - body.h).max(0.0);
        if !editor_open {
            self.ui.max_hosts_scroll = max_scroll;
            self.ui.hosts_scroll = self.ui.hosts_scroll.clamp(0.0, max_scroll);
            self.ui.hosts_visible_rows = (body.h / row_h).floor().max(1.0) as usize;
        }
        let scroll = if editor_open { 0.0 } else { self.ui.hosts_scroll };

        let mut y = body.y - scroll;
        let mut last_config: Option<bool> = None;
        for (index, row) in overlay.rows.iter().enumerate() {
            if last_config != Some(row.config) {
                let both = first_saved.is_some() && first_config.is_some();
                let header = if row.config {
                    Some(msg.hosts_group_config)
                } else if both {
                    Some(msg.hosts_group_saved)
                } else {
                    None
                };
                if let Some(label) = header {
                    let hy = y + 4.0 * s;
                    if hy + group_h > body.y && hy < body.bottom() {
                        self.text_aligned(
                            Rect::new(inner_x + 2.0 * s, hy, inner_w - 4.0 * s, 17.0 * s),
                            label,
                            11.0 * s,
                            muted,
                            FontFamily::Ui,
                            true,
                            align,
                            bclip,
                        );
                    }
                    y += group_h;
                }
                last_config = Some(row.config);
            }
            let card = Rect::new(inner_x, y + 4.0 * s, inner_w, row_h - 8.0 * s);
            if card.bottom() > body.y && card.y < body.bottom() {
                self.draw_host_row(index, row, card, body);
            }
            y += row_h;
        }

        if max_scroll > 0.0 && !editor_open && body.h > 20.0 * s {
            let track = Rect::new(
                if rtl { panel.x + 6.0 * s } else { panel.right() - 10.0 * s },
                body.y,
                4.0 * s,
                body.h,
            );
            self.rounded(
                track.x,
                track.y,
                track.w,
                track.h,
                2.0 * s,
                col(self.colors.fg, 0.07),
            );
            let thumb_h = (body.h * (body.h / content_h).min(1.0)).max(24.0 * s);
            let thumb_y = body.y + (body.h - thumb_h) * (scroll / max_scroll).clamp(0.0, 1.0);
            self.rounded(
                track.x,
                thumb_y,
                track.w,
                thumb_h,
                2.0 * s,
                col(self.colors.accent, 0.8),
            );
        }
    }

    fn draw_host_row(&mut self, index: usize, row: &HostRowView, card: Rect, body: Rect) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let msg = self.msg();
        let fg = col(self.colors.fg, 1.0);
        let muted = self.colors.muted;
        let accent = col(self.colors.accent, 1.0);
        let danger = col([235, 105, 105], 1.0);
        let align = if rtl { Align::End } else { Align::Start };
        let bclip = clip_tuple(body);
        let card_bg = if self.hovered(&card) {
            self.colors.control_bg_hover
        } else {
            self.colors.control_bg
        };
        self.rounded(card.x, card.y, card.w, card.h, 14.0 * s, card_bg);

        let pad = 12.0 * s;
        let inner_x = card.x + pad;
        let inner_w = (card.w - 2.0 * pad).max(10.0);

        let badge_font = 9.5 * s;
        let badge_ws: Vec<f32> = row
            .badges
            .iter()
            .map(|b| self.measure_w(b, FontFamily::Ui, badge_font) + 11.0 * s)
            .collect();
        let badge_gap = 4.0 * s;
        let badges_total: f32 =
            badge_ws.iter().sum::<f32>() + badge_gap * row.badges.len().saturating_sub(1) as f32;
        let badges_total = badges_total.min(inner_w * 0.45);
        let mut badge_cursor = if rtl { inner_x } else { inner_x + inner_w - badges_total };
        for (badge, bw) in row.badges.iter().zip(badge_ws.iter()) {
            let bw = bw.min((inner_x + inner_w - badge_cursor).max(0.0));
            if bw < 14.0 * s {
                break;
            }
            let br = Rect::new(badge_cursor, card.y + 9.0 * s, bw, 18.0 * s);
            self.rounded(br.x, br.y, br.w, br.h, 6.0 * s, self.colors.accent_bg);
            let shown = self.elide(badge, FontFamily::Ui, badge_font, (bw - 6.0 * s).max(4.0));
            self.text_aligned(br, &shown, badge_font, accent, FontFamily::Ui, true, Align::Center, bclip);
            badge_cursor += bw + badge_gap;
        }

        let line1_w = (inner_w - badges_total - 8.0 * s).max(30.0);
        let line1_x = if rtl { inner_x + inner_w - line1_w } else { inner_x };
        let name = self.elide(&row.name, FontFamily::Ui, 14.0 * s, line1_w);
        self.text_aligned(
            Rect::new(line1_x, card.y + 7.0 * s, line1_w, 20.0 * s),
            &name,
            14.0 * s,
            fg,
            FontFamily::Ui,
            true,
            align,
            bclip,
        );

        let sub = if row.detail.trim().is_empty() {
            row.sub.clone()
        } else {
            format!("{} · {}", row.sub, row.detail)
        };
        let sub_shown = self.elide(&sub, FontFamily::Mono, 11.5 * s, inner_w);
        self.text_aligned(
            Rect::new(inner_x, card.y + 29.0 * s, inner_w, 16.0 * s),
            &sub_shown,
            11.5 * s,
            muted,
            FontFamily::Mono,
            false,
            align,
            bclip,
        );

        let btn_h = 38.0 * s;
        let btn_y = card.bottom() - 10.0 * s - btn_h;
        let btn_font = 12.0 * s;
        let connect_w = (self.measure_w(msg.hosts_connect, FontFamily::Ui, btn_font) + 26.0 * s)
            .max(82.0 * s);
        let connect_x = if rtl {
            inner_x + inner_w - connect_w
        } else {
            inner_x
        };
        let connect_rect = Rect::new(connect_x, btn_y, connect_w, btn_h);
        self.draw_host_button(
            connect_rect,
            msg.hosts_connect,
            accent,
            true,
            HitAction::HostsConnect(index),
            body,
        );
        if !row.config {
            let edit_label = msg.hosts_edit;
            let delete_label = if row.confirm_delete {
                msg.hosts_delete_confirm
            } else {
                msg.hosts_delete
            };
            let edit_w = self.measure_w(edit_label, FontFamily::Ui, btn_font) + 22.0 * s;
            let del_w = self.measure_w(delete_label, FontFamily::Ui, btn_font) + 22.0 * s;
            let gap = 4.0 * s;
            if rtl {
                let dr = Rect::new(inner_x, btn_y, del_w, btn_h);
                let er = Rect::new(dr.right() + gap, btn_y, edit_w, btn_h);
                self.draw_host_button(er, edit_label, muted, false, HitAction::HostsEdit(index), body);
                self.draw_host_button(dr, delete_label, danger, false, HitAction::HostsDelete(index), body);
            } else {
                let dr = Rect::new(inner_x + inner_w - del_w, btn_y, del_w, btn_h);
                let er = Rect::new(dr.x - gap - edit_w, btn_y, edit_w, btn_h);
                self.draw_host_button(er, edit_label, muted, false, HitAction::HostsEdit(index), body);
                self.draw_host_button(dr, delete_label, danger, false, HitAction::HostsDelete(index), body);
            }
        }
    }

    fn draw_host_button(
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
                col(self.colors.accent, 0.26)
            } else {
                self.colors.accent_bg
            }
        } else if hover {
            self.colors.control_bg_hover
        } else {
            [0.0, 0.0, 0.0, 0.0]
        };
        self.rounded(rect.x, rect.y, rect.w, rect.h, 9.0 * s, bg);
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
