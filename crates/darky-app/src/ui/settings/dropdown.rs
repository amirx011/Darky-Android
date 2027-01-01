use super::*;

impl<'a> FrameBuilder<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_select_button(
        &mut self,
        rect: Rect,
        label: &str,
        sub: &str,
        swatches: &[String; 4],
        open: bool,
        clip: Rect,
        action: HitAction,
    ) {
        let s = self.s();
        let rtl = self.layout.rtl;
        let hovered = self.hovered(&rect);
        if open || hovered {
            self.rounded(
                rect.x + 3.0 * s,
                rect.y + 3.0 * s,
                (rect.w - 6.0 * s).max(1.0),
                (rect.h - 6.0 * s).max(1.0),
                10.0 * s,
                if open {
                    self.colors.accent_bg
                } else {
                    self.colors.control_bg_hover
                },
            );
        }

        let sw_w = 7.0 * s;
        let sw_h = 18.0 * s;
        let sw_total = sw_w * 4.0;
        let sw_x = if rtl {
            rect.right() - 12.0 * s - sw_total
        } else {
            rect.x + 12.0 * s
        };
        let sw_y = rect.y + (rect.h - sw_h) * 0.5;
        for (i, color) in swatches.iter().enumerate() {
            self.quad(sw_x + i as f32 * sw_w, sw_y, sw_w, sw_h, rgba(color, 1.0));
        }
        let chev_rect = Rect::new(
            if rtl {
                rect.x + 4.0 * s
            } else {
                rect.right() - 26.0 * s
            },
            rect.y,
            22.0 * s,
            rect.h,
        );
        let text_x = if rtl {
            chev_rect.right() + 4.0 * s
        } else {
            sw_x + sw_total + 10.0 * s
        };
        let text_right = if rtl {
            sw_x - 10.0 * s
        } else {
            chev_rect.x - 4.0 * s
        };
        let text_w = (text_right - text_x).max(0.0);
        let display = format!("{label}  ·  {sub}");
        let shown = self.elide(&display, FontFamily::Ui, 13.0 * s, text_w);
        let text_clip = Rect::new(text_x, rect.y, text_w.max(0.0), rect.h).intersect(&clip);
        self.text_aligned(
            Rect::new(text_x, rect.y, text_w, rect.h),
            &shown,
            13.0 * s,
            if open {
                col(self.colors.accent, 1.0)
            } else {
                col(self.colors.fg, 0.96)
            },
            FontFamily::Ui,
            open,
            if rtl { Align::End } else { Align::Start },
            text_clip.map(|r| r.tuple()).or(Some(clip.tuple())),
        );
        self.text_aligned(
            chev_rect,
            if open { "▴" } else { "▾" },
            11.5 * s,
            self.colors.muted,
            FontFamily::Ui,
            false,
            Align::Center,
            Some(clip.tuple()),
        );
        self.register(rect, action, Some(clip));
    }

    pub(crate) fn draw_dropdown_menu(
        &mut self,
        button: Rect,
        items: &[DropdownItem],
        selected: &str,
        body: Rect,
        is_theme: bool,
    ) {
        if items.is_empty() {
            return;
        }
        let s = self.s();
        let rtl = self.layout.rtl;
        let menu = dropdown_menu_rect(button, items.len(), body, s);
        let pad = DROPDOWN_MENU_PAD * s;
        let item_h = DROPDOWN_ITEM_HEIGHT * s;
        let visible = dropdown_visible_items(menu, items.len(), s);
        let max_scroll = items.len().saturating_sub(visible);
        if self.ui.dropdown_scroll > max_scroll {
            self.ui.dropdown_scroll = max_scroll;
        }
        let scroll = self.ui.dropdown_scroll;
        self.ui.dropdown_visible = visible;
        self.ui.dropdown_total = items.len();
        self.ui.dropdown_menu_rect = Some(menu);
        let content = Rect::new(
            menu.x + pad,
            menu.y + pad,
            (menu.w - pad * 2.0).max(1.0),
            (menu.h - pad * 2.0).max(0.0),
        );
        self.quad_clip = Some(body);
        let menu_bg = mix_rgb(self.colors.panel_bg, [0, 0, 0], 0.18);
        self.push_quad(
            Quad::rect(menu.x, menu.y, menu.w, menu.h, col(menu_bg, 1.0))
                .rounded(12.0 * s)
                .bordered(1.0 * s, self.colors.control_border),
        );
        // Swallow clicks on the menu padding so they cannot reach the
        // controls painted underneath the dropdown.
        self.register(menu, HitAction::Noop, Some(body));
        let clip_tuple = content.tuple();
        for (idx, item) in items.iter().enumerate().skip(scroll).take(visible) {
            let rect = Rect::new(
                menu.x + pad,
                menu.y + pad + (idx - scroll) as f32 * item_h,
                (menu.w - pad * 2.0).max(1.0),
                item_h,
            );
            let selected_item = item.id == selected;
            let hovered = self.hovered(&rect);
            if selected_item {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    9.0 * s,
                    self.colors.accent_bg,
                );
            } else if hovered {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    9.0 * s,
                    self.colors.control_bg_hover,
                );
            }
            let sw_w = 8.0 * s;
            let sw_h = 20.0 * s;
            let sw_total = sw_w * 4.0;
            let sw_x = if rtl {
                rect.right() - 10.0 * s - sw_total
            } else {
                rect.x + 10.0 * s
            };
            let sw_y = rect.y + (rect.h - sw_h) * 0.5;
            for (i, color) in item.swatches.iter().enumerate() {
                self.quad(sw_x + i as f32 * sw_w, sw_y, sw_w, sw_h, rgba(color, 1.0));
            }
            let check_w = 22.0 * s;
            let check_rect = Rect::new(
                if rtl {
                    rect.x + 4.0 * s
                } else {
                    rect.right() - 4.0 * s - check_w
                },
                rect.y,
                check_w,
                rect.h,
            );
            let text_x = if rtl {
                check_rect.right() + 4.0 * s
            } else {
                sw_x + sw_total + 10.0 * s
            };
            let text_right = if rtl {
                sw_x - 10.0 * s
            } else {
                check_rect.x - 4.0 * s
            };
            let text_w = (text_right - text_x).max(0.0);
            let display = format!("{}  ·  {}", item.label, item.sub);
            let shown = self.elide(&display, FontFamily::Ui, 12.5 * s, text_w);
            self.text_aligned(
                Rect::new(text_x, rect.y, text_w, rect.h),
                &shown,
                12.5 * s,
                if selected_item {
                    col(self.colors.accent, 1.0)
                } else {
                    col(self.colors.fg, 1.0)
                },
                FontFamily::Ui,
                selected_item,
                if rtl { Align::End } else { Align::Start },
                Some(clip_tuple),
            );
            if selected_item {
                self.text_aligned(
                    check_rect,
                    "✓",
                    13.0 * s,
                    col(self.colors.accent, 1.0),
                    FontFamily::Ui,
                    true,
                    Align::Center,
                    Some(clip_tuple),
                );
            }
            let action = if is_theme {
                HitAction::Theme(item.id.clone())
            } else {
                HitAction::StarshipPick(item.id.clone())
            };
            self.register(rect, action, Some(content));
        }
        if max_scroll > 0 {
            let track_w = 4.0 * s;
            let track_x = if rtl {
                menu.x + pad
            } else {
                menu.right() - pad - track_w
            };
            let track_h = content.h.max(0.0);
            if track_h > 0.0 {
                let thumb_h =
                    (track_h * visible as f32 / items.len() as f32).max((24.0 * s).min(track_h));
                let progress = scroll as f32 / max_scroll as f32;
                let thumb_y = content.y + (track_h - thumb_h) * progress;
                self.rounded(
                    track_x,
                    content.y,
                    track_w,
                    track_h,
                    track_w * 0.5,
                    [
                        self.colors.muted[0],
                        self.colors.muted[1],
                        self.colors.muted[2],
                        0.18,
                    ],
                );
                self.rounded(
                    track_x,
                    thumb_y,
                    track_w,
                    thumb_h,
                    track_w * 0.5,
                    [
                        self.colors.muted[0],
                        self.colors.muted[1],
                        self.colors.muted[2],
                        0.65,
                    ],
                );
            }
        }
        self.quad_clip = None;
    }

    pub(crate) fn draw_dialog_button(
        &mut self,
        rect: Rect,
        label: &str,
        primary: bool,
        action: HitAction,
    ) {
        let s = self.s();
        let hovered = self.hovered(&rect);
        let (bg, border, fg) = if primary {
            (
                col(self.colors.accent, if hovered { 0.30 } else { 0.18 }),
                col(self.colors.accent, 0.6),
                col(self.colors.accent, 1.0),
            )
        } else {
            (
                if hovered {
                    self.colors.control_bg_hover
                } else {
                    self.colors.control_bg
                },
                self.colors.control_border,
                col(self.colors.fg, 0.96),
            )
        };
        self.bordered(rect.x, rect.y, rect.w, rect.h, 10.0 * s, bg, 1.0 * s, border);
        let shown = self.elide(
            label,
            FontFamily::Ui,
            12.0 * s,
            (rect.w - 6.0 * s).max(10.0),
        );
        self.text_aligned(
            rect,
            &shown,
            12.0 * s,
            fg,
            FontFamily::Ui,
            primary,
            Align::Center,
            None,
        );
        self.register(rect, action, None);
    }
}
