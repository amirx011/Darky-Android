use super::*;

impl<'a> FrameBuilder<'a> {
    pub(crate) fn draw_list_overlay(&mut self) {
        let Some(list) = self.overlays.list.as_ref() else {
            return;
        };
        let s = self.s();
        let rtl = self.layout.rtl;
        let align = if rtl { Align::End } else { Align::Start };
        let query = list.query.clone();
        let title = list.title.clone();
        let placeholder = list.placeholder.clone();
        let selected = list.selected;
        let items: Vec<(String, String)> = list
            .items
            .iter()
            .map(|item| (item.label.clone(), item.sub.clone()))
            .collect();
        let backdrop_h = self.bottom_chrome_limit();
        let area = Rect::new(0.0, 0.0, self.layout.width, backdrop_h);
        self.quad(area.x, area.y, area.w, area.h, [0.0, 0.0, 0.0, 0.35]);
        self.register(area, HitAction::OverlayClose, None);
        let avail = self.overlay_area();
        let w = (560.0 * s).min(avail.w);
        let row_h = LIST_OVERLAY_ROW_HEIGHT * s;
        let extra_h = 82.0 * s + 26.0 * s;
        let max_rows = (((avail.h - extra_h) / row_h).floor() as i32).clamp(1, 8) as usize;
        let visible_rows = items.len().clamp(1, max_rows);
        let max_scroll = items.len().saturating_sub(visible_rows);
        let scroll = self.ui.list_scroll.min(max_scroll);
        self.ui.list_scroll = scroll;
        self.ui.list_visible = visible_rows;
        let h = extra_h + visible_rows as f32 * row_h;
        let x = ((self.layout.width - w) * 0.5).clamp(avail.x, (avail.right() - w).max(avail.x));
        let preferred_y = (self.layout.height * 0.14).max(24.0 * s);
        let y = preferred_y.clamp(avail.y, (avail.bottom() - h).max(avail.y));
        self.bordered(
            x,
            y,
            w,
            h,
            12.0 * s,
            col(self.colors.panel_bg, 0.98),
            1.0 * s,
            self.colors.control_border,
        );
        self.register(Rect::new(x, y, w, h), HitAction::Noop, None);
        let pad = 16.0 * s;
        let font = 13.0 * s;
        let clip = Some((x + pad, y, x + w - pad, y + h));
        self.text_aligned(
            Rect::new(x + pad, y + 10.0 * s, w - 2.0 * pad, 14.0 * s * 1.35),
            &title,
            14.0 * s,
            col(self.colors.fg, 0.98),
            FontFamily::Ui,
            true,
            align,
            clip,
        );
        let preedit = self.ui.preedit.clone();
        self.draw_input_tail(
            Rect::new(x + pad, y + 34.0 * s, w - 2.0 * pad, font * 1.35),
            &query,
            &placeholder,
            &preedit,
            font,
            col(self.colors.fg, 0.98),
            self.colors.muted,
            FontFamily::Ui,
            align,
            clip,
        );
        let divider_y = y + 62.0 * s;
        self.quad(
            x + pad,
            divider_y,
            w - 2.0 * pad,
            1.0 * s,
            self.colors.border,
        );
        if items.is_empty() {
            self.text_aligned(
                Rect::new(x + pad, divider_y + 12.0 * s, w - 2.0 * pad, font * 1.35),
                self.msg().palette_empty,
                font,
                self.colors.muted,
                FontFamily::Ui,
                false,
                align,
                clip,
            );
            return;
        }
        let first = scroll;
        let visible = items.len().saturating_sub(first).min(visible_rows);
        for row in 0..visible {
            let index = first + row;
            let (label, sub) = &items[index];
            let ry = divider_y + 6.0 * s + row as f32 * row_h;
            let rect = Rect::new(x + 8.0 * s, ry, w - 16.0 * s, row_h);
            if index == selected {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    7.0 * s,
                    self.colors.accent_bg,
                );
            }
            let label_y = ry + 4.0 * s;
            let row_clip = Some((x + pad, ry, x + w - pad, ry + row_h));
            self.text_aligned(
                Rect::new(rect.x + 10.0 * s, label_y, rect.w - 20.0 * s, font * 1.35),
                label,
                font,
                col(self.colors.fg, 0.97),
                FontFamily::Ui,
                false,
                align,
                row_clip,
            );
            if !sub.is_empty() {
                let sub_size = 11.0 * s;
                self.text_aligned(
                    Rect::new(
                        rect.x + 10.0 * s,
                        label_y + 16.0 * s,
                        rect.w - 20.0 * s,
                        sub_size * 1.35,
                    ),
                    sub,
                    sub_size,
                    self.colors.muted,
                    FontFamily::Mono,
                    false,
                    align,
                    row_clip,
                );
            }
            self.register(rect, HitAction::OverlayItem(index), None);
        }
        if items.len() > visible_rows {
            let status = format!(
                "{} / {}   {}",
                selected + 1,
                items.len(),
                self.msg().palette_hint
            );
            self.text_aligned(
                Rect::new(x + pad, y + h - 20.0 * s, w - 2.0 * pad, 11.0 * s * 1.35),
                &status,
                11.0 * s,
                self.colors.muted,
                FontFamily::Ui,
                false,
                align,
                clip,
            );
        }
    }

    pub(crate) fn draw_toast(&mut self) {
        let Some((text, is_error)) = self.ui.toast.clone() else {
            return;
        };
        let s = self.s();
        let font = 12.5 * s;
        let max_w = (self.layout.width - 32.0 * s).max(80.0);
        let shown = self.elide(&text, FontFamily::Ui, font, max_w);
        let tw = self.measure_w(&shown, FontFamily::Ui, font);
        let pad_x = 16.0 * s;
        let h = 36.0 * s;
        let w = (tw + 2.0 * pad_x)
            .min(self.layout.width - 16.0 * s)
            .max(48.0 * s);
        let x = (self.layout.width - w) * 0.5;
        let bottom_limit = self.bottom_chrome_limit();
        let y = (bottom_limit - h - 14.0 * s).max(self.layout.insets.top + 8.0 * s);
        let border = if is_error {
            [0.95, 0.45, 0.45, 0.85]
        } else {
            self.colors.control_border
        };
        self.bordered(
            x,
            y,
            w,
            h,
            10.0 * s,
            col(self.colors.panel_bg, 0.98),
            1.0 * s,
            border,
        );
        let color = if is_error {
            [1.0, 0.68, 0.68, 1.0]
        } else {
            col(self.colors.fg, 0.96)
        };
        let line_h = font * 1.35;
        self.text(
            x + (w - tw) * 0.5,
            y + (h - line_h) * 0.5,
            font,
            color,
            FontFamily::Ui,
            &shown,
            false,
            Some((x + 8.0 * s, y, x + w - 8.0 * s, y + h)),
        );
    }

    pub(crate) fn draw_search_bar(&mut self) {
        let Some(search) = self.overlays.search.as_ref() else {
            return;
        };
        let s = self.s();
        let query = search.query.clone();
        let (case_sensitive, regex, whole_word, count, current) = (
            search.case_sensitive,
            search.regex,
            search.whole_word,
            search.count,
            search.current,
        );
        let area = self.layout.term;
        let w = (430.0 * s).min((area.w - 24.0 * s).max(120.0));
        let h = 40.0 * s;
        let rtl = self.layout.rtl;
        let x = if rtl {
            area.x + 12.0 * s
        } else {
            area.right() - w - 12.0 * s
        };
        let y = area.y + 10.0 * s;
        let bar = Rect::new(x, y, w, h);
        self.bordered(
            x,
            y,
            w,
            h,
            9.0 * s,
            col(self.colors.panel_bg, 0.97),
            1.0 * s,
            self.colors.control_border,
        );
        self.register(bar, HitAction::SearchBar, None);
        let counter = if query.is_empty() {
            String::new()
        } else if count == 0 {
            "0/0".to_string()
        } else {
            format!("{}/{}", current + 1, count)
        };
        let pad = 12.0 * s;
        let font = 13.0 * s;
        let small = font * 0.88;
        let text_color = col(self.colors.fg, 0.96);
        let msg = self.msg();
        let preedit = self.ui.preedit.clone();

        // Reserve the trailing edge (right in LTR, left in RTL) for the
        // toggles and match counter so the query never draws underneath them.
        let counter_w = if counter.is_empty() {
            0.0
        } else {
            self.measure_w(&counter, FontFamily::Ui, small)
        };
        let btn_h = (h - 4.0 * s).max(28.0 * s);
        let btn_pad = 8.0 * s;
        let min_btn_w = 36.0 * s;
        let btn_w = |measured: f32| (measured + btn_pad * 2.0).max(min_btn_w);
        let case_w = btn_w(self.measure_w("Aa", FontFamily::Ui, small));
        let regex_w = btn_w(self.measure_w(".*", FontFamily::Ui, small));
        let word_w = btn_w(self.measure_w("W", FontFamily::Ui, small));
        let nav_w = btn_w(
            self.measure_w("↑", FontFamily::Ui, small)
                .max(self.measure_w("↓", FontFamily::Ui, small)),
        );
        let close_w = btn_w(self.measure_w("×", FontFamily::Ui, small));
        let mut edge = if rtl { x + pad } else { x + w - pad };
        let mut place = |width: f32, gap: f32| -> Rect {
            if rtl {
                let rect = Rect::new(edge, y + 2.0 * s, width, btn_h);
                edge += width + gap;
                rect
            } else {
                let rect = Rect::new(edge - width, y + 2.0 * s, width, btn_h);
                edge -= width + gap;
                rect
            }
        };
        let close_rect = place(close_w, 3.0 * s);
        let next_rect = place(nav_w, 3.0 * s);
        let prev_rect = place(nav_w, 6.0 * s);
        if counter_w > 0.0 {
            let counter_rect = place(counter_w, 6.0 * s);
            self.text_aligned(
                Rect::new(
                    counter_rect.x,
                    counter_rect.y + (counter_rect.h - small * 1.35) * 0.5,
                    counter_rect.w,
                    small * 1.35,
                ),
                &counter,
                small,
                self.colors.muted,
                FontFamily::Ui,
                false,
                if rtl { Align::Start } else { Align::End },
                Some(bar.tuple()),
            );
        }
        let regex_rect = place(regex_w, 3.0 * s);
        let word_rect = place(word_w, 3.0 * s);
        let case_rect = place(case_w, 6.0 * s);
        let (input_left, input_right) = if rtl {
            (edge, x + w - pad)
        } else {
            (x + pad, edge)
        };
        let input_left = input_left.min(input_right);
        let input_clip = Some((input_left, y, input_right.max(input_left), y + h));
        self.draw_input_tail(
            Rect::new(input_left, y, (input_right - input_left).max(1.0), h),
            &query,
            msg.search_placeholder,
            &preedit,
            font,
            text_color,
            self.colors.muted,
            FontFamily::Ui,
            if rtl { Align::End } else { Align::Start },
            input_clip,
        );
        for (rect, label, active, action) in [
            (case_rect, "Aa", case_sensitive, HitAction::SearchCase),
            (regex_rect, ".*", regex, HitAction::SearchRegex),
            (word_rect, "W", whole_word, HitAction::SearchWholeWord),
            (prev_rect, "↑", false, HitAction::SearchPrev),
            (next_rect, "↓", false, HitAction::SearchNext),
            (close_rect, "×", false, HitAction::SearchClose),
        ] {
            if active || self.hovered(&rect) {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    5.0 * s,
                    if active {
                        self.colors.accent_bg
                    } else {
                        self.colors.control_bg_hover
                    },
                );
            }
            self.text(
                rect.x + btn_pad,
                y + (h - small * 1.35) * 0.5,
                small,
                if active {
                    col(self.colors.accent, 1.0)
                } else {
                    self.colors.muted
                },
                FontFamily::Ui,
                label,
                active,
                Some(bar.tuple()),
            );
            self.register(rect, action, Some(bar));
        }
    }

    pub(crate) fn draw_palette(&mut self) {
        let Some(palette) = self.overlays.palette.as_ref() else {
            return;
        };
        let s = self.s();
        let rtl = self.layout.rtl;
        let align = if rtl { Align::End } else { Align::Start };
        let query = palette.query.clone();
        let items = palette.items.clone();
        let selected = palette.selected;
        let rename = palette.rename;
        let backdrop_h = self.bottom_chrome_limit();
        let area = Rect::new(0.0, 0.0, self.layout.width, backdrop_h);
        self.quad(area.x, area.y, area.w, area.h, [0.0, 0.0, 0.0, 0.35]);
        self.register(area, HitAction::PaletteClose, None);
        let avail = self.overlay_area();
        let w = (560.0 * s).min(avail.w);
        let row_h = PALETTE_ROW_HEIGHT * s;
        let header_h = 52.0 * s;
        let base_pad = 10.0 * s;
        let footer_extra = 20.0 * s;
        let fit_plain =
            (((avail.h - header_h - base_pad) / row_h).floor() as i32).clamp(1, 8) as usize;
        let visible_rows = if items.len() <= fit_plain {
            items.len().clamp(1, 8)
        } else {
            let fit_footer = (((avail.h - header_h - base_pad - footer_extra) / row_h).floor()
                as i32)
                .clamp(1, 8) as usize;
            items.len().min(fit_footer)
        };
        let has_footer = items.len() > visible_rows;
        let max_scroll = items.len().saturating_sub(visible_rows);
        let scroll = self.ui.palette_scroll.min(max_scroll);
        self.ui.palette_scroll = scroll;
        self.ui.palette_visible = visible_rows;
        let h = header_h
            + visible_rows as f32 * row_h
            + base_pad
            + if has_footer { footer_extra } else { 0.0 };
        let x = ((self.layout.width - w) * 0.5).clamp(avail.x, (avail.right() - w).max(avail.x));
        let preferred_y = (self.layout.height * 0.18).max(24.0 * s);
        let y = preferred_y.clamp(avail.y, (avail.bottom() - h).max(avail.y));
        self.bordered(
            x,
            y,
            w,
            h,
            12.0 * s,
            col(self.colors.panel_bg, 0.98),
            1.0 * s,
            self.colors.control_border,
        );
        self.register(Rect::new(x, y, w, h), HitAction::Noop, None);
        let pad = 16.0 * s;
        let font = 14.0 * s;
        let msg = self.msg();
        let placeholder = if rename {
            msg.rename_tab_placeholder
        } else {
            msg.palette_placeholder
        };
        let preedit = self.ui.preedit.clone();
        let clip = Some((x + pad, y, x + w - pad, y + h));
        let palette_close = Rect::new(
            if rtl { x + pad } else { x + w - pad - 28.0 * s },
            y + 8.0 * s,
            28.0 * s,
            28.0 * s,
        );
        let query_left = if rtl {
            palette_close.right() + 8.0 * s
        } else {
            x + pad
        };
        let query_right = if rtl {
            x + w - pad
        } else {
            palette_close.x - 8.0 * s
        };
        let query_clip = Some((query_left, y, query_right.max(query_left), y + h));
        self.draw_input_tail(
            Rect::new(
                query_left,
                y + 10.0 * s,
                (query_right - query_left).max(1.0),
                font * 1.35,
            ),
            &query,
            placeholder,
            &preedit,
            font,
            col(self.colors.fg, 0.98),
            self.colors.muted,
            FontFamily::Ui,
            align,
            query_clip,
        );
        let palette_close_hover = self.hovered(&palette_close);
        if palette_close_hover {
            self.rounded(
                palette_close.x,
                palette_close.y,
                palette_close.w,
                palette_close.h,
                6.0 * s,
                col(self.colors.accent, 0.2),
            );
        }
        self.text_aligned(
            palette_close,
            "×",
            15.0 * s,
            col(self.colors.fg, 0.9),
            FontFamily::Ui,
            false,
            Align::Center,
            None,
        );
        self.register(palette_close, HitAction::PaletteClose, None);
        let divider_y = y + 50.0 * s;
        self.quad(
            x + pad,
            divider_y,
            w - 2.0 * pad,
            1.0 * self.s(),
            self.colors.border,
        );
        if items.is_empty() {
            if rename {
                return;
            }
            self.text_aligned(
                Rect::new(
                    x + pad,
                    divider_y + 10.0 * s,
                    w - 2.0 * pad,
                    13.0 * s * 1.35,
                ),
                msg.palette_empty,
                13.0 * s,
                self.colors.muted,
                FontFamily::Ui,
                false,
                align,
                clip,
            );
            return;
        }
        let first = scroll;
        let visible = items.len().saturating_sub(first).min(visible_rows);
        for row in 0..visible {
            let index = first + row;
            let label = items[index].label.clone();
            let group_label = items[index].group_label.clone();
            let new_group = index == 0 || items[index - 1].group_label != group_label;
            let ry = divider_y + 6.0 * s + row as f32 * row_h;
            let rect = Rect::new(x + 8.0 * s, ry, w - 16.0 * s, row_h);
            if index == selected {
                self.rounded(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    7.0 * s,
                    self.colors.accent_bg,
                );
            }
            if new_group && !group_label.is_empty() && index != 0 && row == 0 {
                self.quad(
                    x + pad,
                    ry,
                    w - 2.0 * pad,
                    1.0 * s,
                    self.colors.border,
                );
            }
            let row_clip = Some((x + pad, ry, x + w - pad, ry + row_h));
            let group_w = if group_label.is_empty() {
                0.0
            } else {
                self.measure_w(&group_label, FontFamily::Ui, 10.0 * s)
            };
            if !group_label.is_empty() {
                let gx = if rtl {
                    x + pad
                } else {
                    x + w - pad - group_w
                };
                self.text_aligned(
                    Rect::new(gx, ry, group_w, row_h),
                    &group_label,
                    10.0 * s,
                    self.colors.muted,
                    FontFamily::Ui,
                    false,
                    if rtl { Align::Start } else { Align::End },
                    row_clip,
                );
            }
            let label_left = if rtl { x + w - pad - group_w - 8.0 * s } else { rect.x + 10.0 * s };
            let label_w = (rect.w - 20.0 * s - group_w - 8.0 * s).max(10.0);
            self.text_aligned(
                Rect::new(
                    if rtl { label_left - label_w } else { label_left },
                    ry + (row_h - 13.0 * s * 1.35) * 0.5,
                    label_w,
                    13.0 * s * 1.35,
                ),
                &label,
                13.0 * s,
                col(self.colors.fg, 0.97),
                FontFamily::Ui,
                index == selected,
                align,
                row_clip,
            );
            self.register(rect, HitAction::PaletteItem(index), None);
        }
        if has_footer {
            let status = format!(
                "{} / {}   {}",
                selected + 1,
                items.len(),
                self.msg().palette_hint
            );
            self.text_aligned(
                Rect::new(x + pad, y + h - 20.0 * s, w - 2.0 * pad, 11.0 * s * 1.35),
                &status,
                11.0 * s,
                self.colors.muted,
                FontFamily::Ui,
                false,
                align,
                clip,
            );
        }
    }
}
