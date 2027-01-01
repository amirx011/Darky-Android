use super::*;

mod editor;
mod list;

pub(super) fn clip_tuple(r: Rect) -> Option<(f32, f32, f32, f32)> {
    Some((r.x, r.y, r.right(), r.bottom()))
}

impl<'a> FrameBuilder<'a> {
    pub(crate) fn draw_hosts(&mut self, panel: Rect) {
        let Some(overlay) = self.overlays.hosts.clone() else {
            return;
        };
        let s = self.s();
        let rtl = self.layout.rtl;
        let msg = self.msg();
        let align = if rtl { Align::End } else { Align::Start };
        let panel_alpha = if self.layout.mobile {
            1.0
        } else if self.colors.light {
            0.98
        } else {
            0.97
        };
        self.quad_clip = None;
        self.quad(panel.x, panel.y, panel.w, panel.h, col(self.colors.panel_bg, panel_alpha));
        self.ui.panel_rect = None;
        self.ui.hosts_panel_rect = Some(panel);

        let pad = 16.0 * s;
        let inner_x = panel.x + pad;
        let inner_w = (panel.w - 2.0 * pad).max(10.0);
        let fg = col(self.colors.fg, 1.0);
        let muted = self.colors.muted;
        let accent = col(self.colors.accent, 1.0);

        let header_h = 54.0 * s;
        let header_clip = Rect::new(panel.x, panel.y, panel.w, header_h);
        let hclip = clip_tuple(header_clip);
        let close_size = 44.0 * s;
        let close = Rect::new(
            if rtl { inner_x } else { inner_x + inner_w - close_size },
            panel.y + (header_h - close_size) * 0.5,
            close_size,
            close_size,
        );
        if self.hovered(&close) {
            self.rounded(close.x, close.y, close.w, close.h, 11.0 * s, self.colors.control_bg_hover);
        }
        self.text_aligned(close, "×", 21.0 * s, muted, FontFamily::Ui, false, Align::Center, hclip);
        self.register(close, HitAction::HostsClose, Some(header_clip));
        let title_w = (inner_w - close_size - 10.0 * s).max(10.0);
        let title_x = if rtl { inner_x + close_size + 10.0 * s } else { inner_x };
        let title_align = if rtl { Align::End } else { Align::Start };
        self.text_aligned(
            Rect::new(title_x, panel.y + 6.0 * s, title_w, 24.0 * s),
            msg.hosts_title,
            16.5 * s,
            fg,
            FontFamily::Ui,
            true,
            title_align,
            hclip,
        );
        self.text_aligned(
            Rect::new(title_x, panel.y + 30.0 * s, title_w, 17.0 * s),
            msg.hosts_subtitle,
            11.5 * s,
            muted,
            FontFamily::Ui,
            false,
            title_align,
            hclip,
        );

        let row_y = panel.y + header_h + 2.0 * s;
        let control_h = 42.0 * s;
        let add_w = 116.0 * s;
        let gap = 8.0 * s;
        let search_w = (inner_w - add_w - gap).max(60.0);
        let search_rect = Rect::new(inner_x, row_y, search_w, control_h);
        let panel_clip = clip_tuple(panel);
        let preedit = self.ui.preedit.clone();
        if overlay.search_focus {
            self.bordered(
                search_rect.x,
                search_rect.y,
                search_rect.w,
                search_rect.h,
                11.0 * s,
                self.colors.control_bg,
                1.5 * s,
                accent,
            );
        } else {
            self.rounded(
                search_rect.x,
                search_rect.y,
                search_rect.w,
                search_rect.h,
                11.0 * s,
                self.colors.control_bg,
            );
        }
        self.register(search_rect, HitAction::HostsSearchFocus, Some(panel));
        let clear_size = if overlay.query.is_empty() { 0.0 } else { 30.0 * s };
        let input_rect = Rect::new(
            search_rect.x + 12.0 * s,
            search_rect.y,
            (search_rect.w - 24.0 * s - clear_size).max(10.0),
            control_h,
        );
        if overlay.search_focus {
            self.draw_input_tail(
                input_rect,
                &overlay.query,
                msg.hosts_search_placeholder,
                &preedit,
                12.5 * s,
                fg,
                muted,
                FontFamily::Ui,
                align,
                panel_clip,
            );
        } else if overlay.query.is_empty() {
            self.text_aligned(
                input_rect,
                msg.hosts_search_placeholder,
                12.5 * s,
                muted,
                FontFamily::Ui,
                false,
                align,
                panel_clip,
            );
        } else {
            let shown = self.elide(&overlay.query, FontFamily::Ui, 12.5 * s, input_rect.w);
            self.text_aligned(
                input_rect,
                &shown,
                12.5 * s,
                fg,
                FontFamily::Ui,
                false,
                align,
                panel_clip,
            );
        }
        if !overlay.query.is_empty() {
            let clear_x = if rtl {
                search_rect.x + 6.0 * s
            } else {
                search_rect.right() - clear_size - 6.0 * s
            };
            let clear = Rect::new(clear_x, search_rect.y + (control_h - clear_size) * 0.5, clear_size, clear_size);
            if self.hovered(&clear) {
                self.rounded(clear.x, clear.y, clear.w, clear.h, 9.0 * s, self.colors.accent_bg);
            }
            self.text_aligned(clear, "×", 16.0 * s, muted, FontFamily::Ui, false, Align::Center, panel_clip);
            self.register(clear, HitAction::HostsSearchClear, Some(panel));
        }

        let add_rect = Rect::new(inner_x + inner_w - add_w, row_y, add_w, control_h);
        let add_bg = if self.hovered(&add_rect) {
            col(self.colors.accent, 0.26)
        } else {
            self.colors.accent_bg
        };
        self.rounded(add_rect.x, add_rect.y, add_rect.w, add_rect.h, 11.0 * s, add_bg);
        let add_label = self.elide(
            match overlay.tab {
                HostsTab::Ssh => msg.hosts_add_ssh,
                HostsTab::Rdp => msg.hosts_add_rdp,
            },
            FontFamily::Ui,
            12.0 * s,
            (add_rect.w - 14.0 * s).max(10.0),
        );
        self.text_aligned(add_rect, &add_label, 12.0 * s, accent, FontFamily::Ui, true, Align::Center, panel_clip);
        self.register(add_rect, HitAction::HostsAdd, Some(panel));

        let tabs = [
            (HostsTab::Ssh, msg.hosts_tab_ssh),
            (HostsTab::Rdp, msg.hosts_tab_rdp),
        ];
        let tabs_y = row_y + control_h + 10.0 * s;
        let tabs_h = 36.0 * s;
        self.rounded(inner_x, tabs_y, inner_w, tabs_h, 10.0 * s, col(self.colors.fg, 0.045));
        let tab_w = inner_w * 0.5;
        for (i, (tab, label)) in tabs.iter().enumerate() {
            let tx = inner_x + i as f32 * tab_w;
            let active = *tab == overlay.tab;
            if active {
                self.rounded(
                    tx + 3.0 * s,
                    tabs_y + 3.0 * s,
                    tab_w - 6.0 * s,
                    tabs_h - 6.0 * s,
                    8.0 * s,
                    self.colors.accent_bg,
                );
            }
            let rect = Rect::new(tx, tabs_y, tab_w, tabs_h);
            self.text_aligned(
                rect,
                label,
                12.5 * s,
                if active { accent } else { muted },
                FontFamily::Ui,
                active,
                Align::Center,
                panel_clip,
            );
            self.register(rect, HitAction::HostsTab(*tab), Some(panel));
        }

        let mut body_y = tabs_y + tabs_h + 8.0 * s;
        if let Some((notice, is_error)) = overlay.notice.as_ref() {
            let h = 24.0 * s;
            let color = if *is_error {
                col([235, 110, 110], 1.0)
            } else {
                accent
            };
            self.text_aligned(
                Rect::new(inner_x, body_y, inner_w, h),
                notice,
                12.0 * s,
                color,
                FontFamily::Ui,
                false,
                align,
                panel_clip,
            );
            body_y += h + 2.0 * s;
        }

        let body = Rect::new(inner_x, body_y, inner_w, (panel.bottom() - body_y - 10.0 * s).max(1.0));
        self.quad_clip = Some(body);
        self.draw_hosts_list(&overlay, body, inner_x, inner_w, panel);
        self.quad_clip = None;
    }

    pub(crate) fn draw_hosts_editor_overlay(&mut self) {
        let Some(overlay) = self.overlays.hosts.clone() else {
            return;
        };
        if overlay.editor.is_some() {
            self.draw_hosts_editor(&overlay);
        }
    }
}
