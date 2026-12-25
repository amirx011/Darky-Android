use super::*;

impl<'a> FrameBuilder<'a> {
    pub(crate) fn draw_selection_overlay(&mut self, selection: Selection) {
        if !self.layout.mobile
            || self.ui.settings_open
            || self.overlays.paste_confirm
            || self.overlays.clipboard_read_confirm
            || self.overlays.palette.is_some()
        {
            return;
        }
        let Some(grid) = self.ui.grid else {
            return;
        };
        if grid.cols == 0 || grid.rows == 0 {
            return;
        }
        let (start, end) = selection.normalized();
        if start.0 >= grid.rows || end.0 >= grid.rows {
            return;
        }
        let s = self.s();
        let accent = self.colors.accent;
        let ox = grid.origin_x;
        let oy = grid.origin_y;
        let cw = grid.cell_w;
        let ch = grid.cell_h;
        let start_col = start.1.min(grid.cols.saturating_sub(1)) as f32;
        let end_col = end.1.min(grid.cols.saturating_sub(1)) as f32;
        let start_cell_x = ox + start_col * cw;
        let end_cell_x = ox + (end_col + 1.0) * cw;
        let start_bottom = oy + (start.0 as f32 + 1.0) * ch;
        let end_bottom = oy + (end.0 as f32 + 1.0) * ch;
        let radius = 7.0 * s;
        let stem = 8.0 * s;
        let margin = radius + 2.0 * s;
        let clamp_x = |x: f32| {
            x.clamp(
                grid.clip.x + margin,
                (grid.clip.right() - margin).max(grid.clip.x + margin),
            )
        };
        let clamp_y = |y: f32| {
            y.clamp(
                grid.clip.y + margin,
                (grid.clip.bottom() - margin).max(grid.clip.y + margin),
            )
        };
        let start_knob = (clamp_x(start_cell_x), clamp_y(start_bottom + stem));
        let end_knob = (clamp_x(end_cell_x), clamp_y(end_bottom + stem));

        // Draw the stems first so the round handles sit on top.
        let stem_w = 2.5 * s;
        for (cell_bottom, knob) in [(start_bottom, start_knob), (end_bottom, end_knob)] {
            if knob.1 > cell_bottom + 1.0 {
                let h = knob.1 - cell_bottom + 0.5 * s;
                self.quad(
                    knob.0 - stem_w * 0.5,
                    cell_bottom - 0.5 * s,
                    stem_w,
                    h,
                    col(accent, 0.95),
                );
            }
        }
        let hit = radius + 8.0 * s;
        for (knob, kind) in [
            (start_knob, SelectionHandle::Start),
            (end_knob, SelectionHandle::End),
        ] {
            self.bordered(
                knob.0 - radius,
                knob.1 - radius,
                radius * 2.0,
                radius * 2.0,
                radius,
                col(accent, 1.0),
                1.5 * s,
                col(self.colors.bg, 0.9),
            );
            self.register(
                Rect::new(knob.0 - hit, knob.1 - hit, hit * 2.0, hit * 2.0),
                HitAction::SelectionHandle(kind),
                None,
            );
        }

        let msg = self.msg();
        let block_active = selection.mode == SelectionMode::Block;
        let block_label = if block_active { "Block \u{2713}" } else { "Block" };
        let mut items: Vec<(String, HitAction, bool)> = vec![
            (msg.copy_action.to_string(), HitAction::CopySelection, true),
            (msg.paste_action.to_string(), HitAction::PasteClipboard, false),
            (msg.select_all.to_string(), HitAction::SelectAll, false),
            (block_label.to_string(), HitAction::SelectionBlockToggle, block_active),
        ];
        for (label, action) in self.overlays.selection_extras {
            items.push((label.clone(), action.clone(), false));
        }
        if self.layout.rtl {
            items.reverse();
        }
        let font = 12.0 * s;
        let pad_x = 14.0 * s;
        let gap = 4.0 * s;
        let btn_h = 32.0 * s;
        let container_pad = 4.0 * s;
        let widths: Vec<f32> = items
            .iter()
            .map(|(label, _, _)| self.measure_w(label, FontFamily::Ui, font) + 2.0 * pad_x)
            .collect();
        let max_row_w = (grid.clip.w - 12.0 * s).max(120.0 * s) - 2.0 * container_pad;
        let mut rows: Vec<Vec<usize>> = Vec::new();
        let mut row: Vec<usize> = Vec::new();
        let mut row_w = 0.0;
        for (index, width) in widths.iter().copied().enumerate() {
            let next_w = if row.is_empty() {
                width
            } else {
                row_w + gap + width
            };
            if !row.is_empty() && next_w > max_row_w {
                rows.push(std::mem::take(&mut row));
                row_w = width;
            } else {
                row_w = next_w;
            }
            row.push(index);
        }
        if !row.is_empty() {
            rows.push(row);
        }
        let row_widths: Vec<f32> = rows
            .iter()
            .map(|row| {
                row.iter().map(|&index| widths[index]).sum::<f32>()
                    + gap * row.len().saturating_sub(1) as f32
            })
            .collect();
        let tb_w = row_widths.iter().copied().fold(0.0_f32, f32::max) + 2.0 * container_pad;
        let row_count = rows.len().max(1);
        let tb_h = btn_h * row_count as f32
            + gap * row_count.saturating_sub(1) as f32
            + 2.0 * container_pad;
        let min_y = grid.clip.y + 4.0 * s;
        let max_y = (grid.clip.bottom() - tb_h - 4.0 * s).max(min_y);
        let sel_top = oy + start.0 as f32 * ch;
        let sel_bottom = oy + (end.0 as f32 + 1.0) * ch;
        let above = sel_top - tb_h - 12.0 * s;
        let below = sel_bottom + 14.0 * s;
        let ty = if above >= min_y {
            above.min(max_y).max(min_y)
        } else if below <= max_y {
            below.max(min_y)
        } else {
            below.clamp(min_y, max_y)
        };
        let cx = if start.0 == end.0 {
            (start_cell_x + end_cell_x) * 0.5
        } else {
            grid.clip.center_x()
        };
        let tx = (cx - tb_w * 0.5).clamp(
            grid.clip.x + 6.0 * s,
            (grid.clip.right() - tb_w - 6.0 * s).max(grid.clip.x + 6.0 * s),
        );
        self.bordered(
            tx,
            ty,
            tb_w,
            tb_h,
            11.0 * s,
            col(self.colors.panel_bg, 0.98),
            1.0 * s,
            self.colors.control_border,
        );
        let inner_w = tb_w - 2.0 * container_pad;
        let mut by = ty + container_pad;
        for (row_index, row) in rows.iter().enumerate() {
            let mut bx = tx + container_pad + (inner_w - row_widths[row_index]).max(0.0) * 0.5;
            for &index in row {
                let (label, action, emphasized) = &items[index];
                let label = label.as_str();
                let emphasized = *emphasized;
                let rect = Rect::new(bx, by, widths[index], btn_h);
                let hovered = self.hovered(&rect);
                let fill = if emphasized {
                    if hovered {
                        col(accent, 0.30)
                    } else {
                        col(accent, 0.20)
                    }
                } else if hovered {
                    self.colors.control_bg_hover
                } else {
                    self.colors.control_bg
                };
                self.rounded(rect.x, rect.y, rect.w, rect.h, 8.0 * s, fill);
                let text_color = if emphasized {
                    col(accent, 1.0)
                } else {
                    col(self.colors.fg, 0.95)
                };
                let tw = self.measure_w(label, FontFamily::Ui, font);
                let line_h = font * 1.35;
                self.text(
                    rect.x + (rect.w - tw) * 0.5,
                    rect.y + (rect.h - line_h) * 0.5,
                    font,
                    text_color,
                    FontFamily::Ui,
                    label,
                    emphasized,
                    None,
                );
                self.register(rect, action.clone(), None);
                bx += widths[index] + gap;
            }
            by += btn_h + gap;
        }
    }

    pub(crate) fn draw_hints_overlay(&mut self) {
        let Some(hints) = self.overlays.hints.as_ref() else {
            return;
        };
        let Some(grid) = self.ui.grid else {
            return;
        };
        if grid.cols == 0 || grid.rows == 0 {
            return;
        }
        let badges = hints.badges.clone();
        let filter = hints.filter.clone();
        let picked = hints.picked;
        self.register(
            Rect::new(grid.clip.x, grid.clip.y, grid.clip.w, grid.clip.h),
            HitAction::HintClose,
            None,
        );
        let s = self.s();
        let c = self.colors;
        let badge_h = 16.0 * s;
        let font = 10.5 * s;
        let clip = grid.clip;
        for (index, badge) in badges.iter().enumerate() {
            if badge.row >= grid.rows || badge.col >= grid.cols {
                continue;
            }
            let matches_filter = filter.is_empty() || badge.label.starts_with(filter.as_str());
            if !matches_filter {
                continue;
            }
            let bx = grid.origin_x + badge.col as f32 * grid.cell_w;
            let by = (grid.origin_y + badge.row as f32 * grid.cell_h - badge_h * 0.35)
                .max(clip.y + 1.0 * s);
            let bw = (self.measure_w(&badge.label, FontFamily::Mono, font) + 10.0 * s).max(18.0 * s);
            let rect = Rect::new(bx, by, bw, badge_h);
            let selected = picked == Some(index);
            let (fill, border, fg) = if selected {
                (col(c.accent, 1.0), col(c.bg, 1.0), col(c.bg, 1.0))
            } else {
                (
                    [0.98, 0.84, 0.25, 0.96],
                    [0.12, 0.10, 0.04, 0.95],
                    [0.08, 0.07, 0.03, 1.0],
                )
            };
            self.bordered(
                rect.x, rect.y, rect.w, rect.h, 4.5 * s, fill, 1.0 * s, border,
            );
            let tw = self.measure_w(&badge.label, FontFamily::Mono, font);
            let line_h = font * 1.35;
            self.text(
                rect.x + (rect.w - tw) * 0.5,
                rect.y + (rect.h - line_h) * 0.5,
                font,
                fg,
                FontFamily::Mono,
                &badge.label,
                true,
                Some(clip.tuple()),
            );
            self.register(
                Rect::new(bx, by, bw.max(22.0 * s), badge_h.max(24.0 * s)),
                HitAction::HintPick(index),
                None,
            );
        }
        if let Some(index) = picked {
            let Some(badge) = badges.get(index) else {
                return;
            };
            let labels = [
                ("Open", HitAction::HintOpen(index), true),
                ("Copy", HitAction::HintCopy(index), false),
                ("Paste", HitAction::HintPaste(index), false),
                ("Close", HitAction::HintClose, false),
            ];
            let font = 12.0 * s;
            let pad_x = 12.0 * s;
            let gap = 4.0 * s;
            let btn_h = 30.0 * s;
            let container_pad = 4.0 * s;
            let widths: Vec<f32> = labels
                .iter()
                .map(|(label, _, _)| self.measure_w(label, FontFamily::Ui, font) + 2.0 * pad_x)
                .collect();
            let tb_w = widths.iter().sum::<f32>()
                + gap * (labels.len().saturating_sub(1)) as f32
                + 2.0 * container_pad;
            let tb_h = btn_h + 2.0 * container_pad;
            let cx = grid.origin_x + (badge.col as f32 + 0.5) * grid.cell_w;
            let cy = grid.origin_y + badge.row as f32 * grid.cell_h;
            let tx = (cx - tb_w * 0.5).clamp(
                clip.x + 6.0 * s,
                (clip.right() - tb_w - 6.0 * s).max(clip.x + 6.0 * s),
            );
            let ty = if cy - tb_h - 22.0 * s >= clip.y + 4.0 * s {
                cy - tb_h - 22.0 * s
            } else {
                (cy + grid.cell_h + 20.0 * s)
                    .min((clip.bottom() - tb_h - 4.0 * s).max(clip.y + 4.0 * s))
            };
            self.bordered(
                tx,
                ty,
                tb_w,
                tb_h,
                11.0 * s,
                col(self.colors.panel_bg, 0.98),
                1.0 * s,
                self.colors.control_border,
            );
            let mut bx = tx + container_pad;
            for (i, (label, action, emphasized)) in labels.into_iter().enumerate() {
                let rect = Rect::new(bx, ty + container_pad, widths[i], btn_h);
                let hovered = self.hovered(&rect);
                let fill = if emphasized {
                    col(c.accent, if hovered { 0.30 } else { 0.20 })
                } else if hovered {
                    c.control_bg_hover
                } else {
                    c.control_bg
                };
                self.rounded(rect.x, rect.y, rect.w, rect.h, 8.0 * s, fill);
                let tw = self.measure_w(label, FontFamily::Ui, font);
                let line_h = font * 1.35;
                self.text(
                    rect.x + (rect.w - tw) * 0.5,
                    rect.y + (rect.h - line_h) * 0.5,
                    font,
                    if emphasized {
                        col(c.accent, 1.0)
                    } else {
                        col(c.fg, 0.95)
                    },
                    FontFamily::Ui,
                    label,
                    emphasized,
                    None,
                );
                self.register(rect, action, None);
                bx += widths[i] + gap;
            }
        }
    }

    /// Safe area for centered overlays (palette, list): keeps clear of the
    /// top bar, Android keybar and IME insets.
    pub(crate) fn overlay_area(&self) -> Rect {
        let s = self.s();
        let margin = if self.layout.mobile {
            8.0 * s
        } else {
            16.0 * s
        };
        let term = self.layout.term;
        Rect::new(
            term.x + margin,
            term.y + margin,
            (term.w - margin * 2.0).max(1.0),
            (term.h - margin * 2.0).max(1.0),
        )
    }

    pub(crate) fn draw_list_overlay(&mut self) {
        let Some(list) = self.overlays.list.as_ref() else {
            return;
        };
        let s = self.s();
        let query = list.query.clone();
        let title = list.title.clone();
        let placeholder = list.placeholder.clone();
        let selected = list.selected;
        let items: Vec<(String, String)> = list
            .items
            .iter()
            .map(|item| (item.label.clone(), item.sub.clone()))
            .collect();
        let backdrop_h = if self.layout.mobile && self.layout.keybar.h > 0.0 {
            self.layout.keybar.y.max(0.0)
        } else {
            self.layout.height
        };
        let area = Rect::new(0.0, 0.0, self.layout.width, backdrop_h);
        self.quad(area.x, area.y, area.w, area.h, [0.0, 0.0, 0.0, 0.35]);
        self.register(area, HitAction::OverlayClose, None);
        let avail = self.overlay_area();
        let w = (560.0 * s).min(avail.w);
        let row_h = 40.0 * s;
        let extra_h = 82.0 * s + 26.0 * s;
        let max_rows = (((avail.h - extra_h) / row_h).floor() as i32).clamp(1, 8) as usize;
        let visible_rows = items.len().clamp(1, max_rows);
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
        self.text(
            x + pad,
            y + 10.0 * s,
            14.0 * s,
            col(self.colors.fg, 0.98),
            FontFamily::Ui,
            &title,
            true,
            clip,
        );
        let shown = if query.is_empty() {
            placeholder.as_str()
        } else {
            query.as_str()
        };
        self.text(
            x + pad,
            y + 34.0 * s,
            font,
            if query.is_empty() {
                self.colors.muted
            } else {
                col(self.colors.fg, 0.98)
            },
            FontFamily::Ui,
            shown,
            false,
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
            self.text(
                x + pad,
                divider_y + 12.0 * s,
                font,
                self.colors.muted,
                FontFamily::Ui,
                self.msg().palette_empty,
                false,
                clip,
            );
            return;
        }
        let first = if selected >= visible_rows {
            selected + 1 - visible_rows
        } else {
            0
        };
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
            self.text(
                rect.x + 10.0 * s,
                label_y,
                font,
                col(self.colors.fg, 0.97),
                FontFamily::Ui,
                label,
                false,
                Some((x + pad, ry, x + w - pad, ry + row_h)),
            );
            if !sub.is_empty() {
                self.text(
                    rect.x + 10.0 * s,
                    label_y + 16.0 * s,
                    11.0 * s,
                    self.colors.muted,
                    FontFamily::Mono,
                    sub,
                    false,
                    Some((x + pad, ry, x + w - pad, ry + row_h)),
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
            self.text(
                x + pad,
                y + h - 20.0 * s,
                11.0 * s,
                self.colors.muted,
                FontFamily::Ui,
                &status,
                false,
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
        let bottom_limit = if self.layout.mobile {
            self.layout.keybar.y
        } else {
            self.layout.height
        };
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
        let x = area.right() - w - 12.0 * s;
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
        let shown = if query.is_empty() {
            msg.search_placeholder.to_string()
        } else {
            query.clone()
        };
        let color = if query.is_empty() {
            self.colors.muted
        } else {
            text_color
        };

        // Reserve the right side for the case/regex toggles and match counter
        // so the query text never draws underneath them.
        let counter_w = if counter.is_empty() {
            0.0
        } else {
            self.measure_w(&counter, FontFamily::Ui, small)
        };
        let btn_h = (h - 8.0 * s).max(12.0 * s);
        let btn_pad = 5.0 * s;
        let case_w = self.measure_w("Aa", FontFamily::Ui, small) + btn_pad * 2.0;
        let regex_w = self.measure_w(".*", FontFamily::Ui, small) + btn_pad * 2.0;
        let word_w = self.measure_w("W", FontFamily::Ui, small) + btn_pad * 2.0;
        let nav_w = self.measure_w("↑", FontFamily::Ui, small).max(self.measure_w("↓", FontFamily::Ui, small)) + btn_pad * 2.0;
        let close_w = self.measure_w("×", FontFamily::Ui, small) + btn_pad * 2.0;
        let mut right = x + w - pad;
        let close_rect = Rect::new(right - close_w, y + 4.0 * s, close_w, btn_h);
        right = close_rect.x - 3.0 * s;
        let next_rect = Rect::new(right - nav_w, y + 4.0 * s, nav_w, btn_h);
        right = next_rect.x - 3.0 * s;
        let prev_rect = Rect::new(right - nav_w, y + 4.0 * s, nav_w, btn_h);
        right = prev_rect.x - 6.0 * s;
        if counter_w > 0.0 {
            right -= counter_w;
            self.text(
                right,
                y + (h - small * 1.35) * 0.5,
                small,
                self.colors.muted,
                FontFamily::Ui,
                &counter,
                false,
                Some(bar.tuple()),
            );
            right -= 6.0 * s;
        }
        let regex_rect = Rect::new(right - regex_w, y + 4.0 * s, regex_w, btn_h);
        let word_rect = Rect::new(regex_rect.x - 3.0 * s - word_w, y + 4.0 * s, word_w, btn_h);
        let case_rect = Rect::new(word_rect.x - 3.0 * s - case_w, y + 4.0 * s, case_w, btn_h);
        let input_right = (case_rect.x - 6.0 * s).max(x + pad);
        let input_clip = Some((x + pad, y, input_right, y + h));
        self.text(
            x + pad,
            y + (h - font * 1.35) * 0.5,
            font,
            color,
            FontFamily::Ui,
            &shown,
            false,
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
        let query = palette.query.clone();
        let items = palette.items.clone();
        let selected = palette.selected;
        let rename = palette.rename;
        let backdrop_h = if self.layout.mobile && self.layout.keybar.h > 0.0 {
            self.layout.keybar.y.max(0.0)
        } else {
            self.layout.height
        };
        let area = Rect::new(0.0, 0.0, self.layout.width, backdrop_h);
        self.quad(area.x, area.y, area.w, area.h, [0.0, 0.0, 0.0, 0.35]);
        let avail = self.overlay_area();
        let w = (560.0 * s).min(avail.w);
        let row_h = 32.0 * s;
        let header_h = 52.0 * s;
        let base_pad = 10.0 * s;
        let footer_extra = 20.0 * s;
        let fit_plain = (((avail.h - header_h - base_pad) / row_h).floor() as i32)
            .clamp(1, 8) as usize;
        let visible_rows = if items.len() <= fit_plain {
            items.len().clamp(1, 8)
        } else {
            let fit_footer = (((avail.h - header_h - base_pad - footer_extra) / row_h)
                .floor() as i32)
                .clamp(1, 8) as usize;
            items.len().min(fit_footer)
        };
        let has_footer = items.len() > visible_rows;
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
        let shown = if query.is_empty() {
            if rename {
                msg.rename_tab_placeholder.to_string()
            } else {
                msg.palette_placeholder.to_string()
            }
        } else {
            query.clone()
        };
        let clip = Some((x + pad, y, x + w - pad, y + h));
        self.text(
            x + pad,
            y + 10.0 * s,
            font,
            if query.is_empty() {
                self.colors.muted
            } else {
                col(self.colors.fg, 0.98)
            },
            FontFamily::Ui,
            &shown,
            false,
            clip,
        );
        let palette_close = Rect::new(
            x + w - pad - 28.0 * s,
            y + 8.0 * s,
            28.0 * s,
            28.0 * s,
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
            self.text(
                x + pad,
                divider_y + 10.0 * s,
                13.0 * s,
                self.colors.muted,
                FontFamily::Ui,
                msg.palette_empty,
                false,
                clip,
            );
            return;
        }
        let first = if selected >= visible_rows {
            selected + 1 - visible_rows
        } else {
            0
        };
        let visible = items.len().saturating_sub(first).min(visible_rows);
        for row in 0..visible {
            let index = first + row;
            let label = items[index].clone();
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
            let text_y = ry + (row_h - 13.0 * s * 1.35) * 0.5;
            self.text(
                rect.x + 10.0 * s,
                text_y,
                13.0 * s,
                col(self.colors.fg, 0.97),
                FontFamily::Ui,
                &label,
                false,
                Some((x + pad, ry, x + w - pad, ry + row_h)),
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
            self.text(
                x + pad,
                y + h - 20.0 * s,
                11.0 * s,
                self.colors.muted,
                FontFamily::Ui,
                &status,
                false,
                clip,
            );
        }
    }

    pub(crate) fn draw_paste_modal(&mut self) {
        let s = self.s();
        let area = Rect::new(0.0, 0.0, self.layout.width, self.layout.height);
        self.quad(area.x, area.y, area.w, area.h, [0.0, 0.0, 0.0, 0.45]);
        let w = (430.0 * s).min((self.layout.width - 28.0 * s).max(200.0));
        let h = 176.0 * s;
        let x = (self.layout.width - w) * 0.5;
        let y = (self.layout.height - h) * 0.5;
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
        let pad = 18.0 * s;
        let clip = Some((x + pad, y, x + w - pad, y + h));
        let msg = self.msg();
        self.text(
            x + pad,
            y + 16.0 * s,
            15.0 * s,
            col(self.colors.fg, 0.98),
            FontFamily::Ui,
            msg.paste_title,
            true,
            clip,
        );
        self.text(
            x + pad,
            y + 44.0 * s,
            12.5 * s,
            self.colors.muted,
            FontFamily::Ui,
            msg.paste_line1,
            false,
            clip,
        );
        self.text(
            x + pad,
            y + 62.0 * s,
            12.5 * s,
            self.colors.muted,
            FontFamily::Ui,
            msg.paste_line2,
            false,
            clip,
        );
        let btn_w = (w - 2.0 * pad - 10.0 * s) * 0.5;
        let btn_h = 34.0 * s;
        let btn_y = y + h - btn_h - 16.0 * s;
        let paste_rect = Rect::new(x + pad, btn_y, btn_w, btn_h);
        let cancel_rect = Rect::new(x + pad + btn_w + 10.0 * s, btn_y, btn_w, btn_h);
        let hover_paste = self.hovered(&paste_rect);
        self.rounded(
            paste_rect.x,
            paste_rect.y,
            paste_rect.w,
            paste_rect.h,
            8.0 * s,
            if hover_paste {
                self.colors.accent_bg
            } else {
                self.colors.control_bg
            },
        );
        self.text(
            paste_rect.x + 14.0 * s,
            paste_rect.y + (btn_h - 13.0 * s * 1.35) * 0.5,
            13.0 * s,
            col(self.colors.fg, 0.98),
            FontFamily::Ui,
            msg.paste_confirm,
            false,
            clip,
        );
        self.register(paste_rect, HitAction::PasteConfirm, None);
        let hover_cancel = self.hovered(&cancel_rect);
        self.rounded(
            cancel_rect.x,
            cancel_rect.y,
            cancel_rect.w,
            cancel_rect.h,
            8.0 * s,
            if hover_cancel {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            },
        );
        self.text(
            cancel_rect.x + 14.0 * s,
            cancel_rect.y + (btn_h - 13.0 * s * 1.35) * 0.5,
            13.0 * s,
            col(self.colors.fg, 0.96),
            FontFamily::Ui,
            msg.paste_cancel,
            false,
            clip,
        );
        self.register(cancel_rect, HitAction::PasteCancel, None);
    }

    pub(crate) fn draw_clipboard_read_modal(&mut self) {
        let s = self.s();
        let area = Rect::new(0.0, 0.0, self.layout.width, self.layout.height);
        self.quad(area.x, area.y, area.w, area.h, [0.0, 0.0, 0.0, 0.45]);
        let w = (430.0 * s).min((self.layout.width - 28.0 * s).max(200.0));
        let h = 176.0 * s;
        let x = (self.layout.width - w) * 0.5;
        let y = (self.layout.height - h) * 0.5;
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
        let pad = 18.0 * s;
        let clip = Some((x + pad, y, x + w - pad, y + h));
        let msg = self.msg();
        self.text(
            x + pad,
            y + 16.0 * s,
            15.0 * s,
            col(self.colors.fg, 0.98),
            FontFamily::Ui,
            msg.clipboard_read_title,
            true,
            clip,
        );
        self.text(
            x + pad,
            y + 44.0 * s,
            12.5 * s,
            self.colors.muted,
            FontFamily::Ui,
            msg.clipboard_read_line1,
            false,
            clip,
        );
        self.text(
            x + pad,
            y + 62.0 * s,
            12.5 * s,
            self.colors.muted,
            FontFamily::Ui,
            msg.clipboard_read_line2,
            false,
            clip,
        );
        let btn_w = (w - 2.0 * pad - 10.0 * s) * 0.5;
        let btn_h = 34.0 * s;
        let btn_y = y + h - btn_h - 16.0 * s;
        let confirm_rect = Rect::new(x + pad, btn_y, btn_w, btn_h);
        let cancel_rect = Rect::new(x + pad + btn_w + 10.0 * s, btn_y, btn_w, btn_h);
        let hover_confirm = self.hovered(&confirm_rect);
        self.rounded(
            confirm_rect.x,
            confirm_rect.y,
            confirm_rect.w,
            confirm_rect.h,
            8.0 * s,
            if hover_confirm {
                self.colors.accent_bg
            } else {
                self.colors.control_bg
            },
        );
        self.text(
            confirm_rect.x + 12.0 * s,
            confirm_rect.y + (btn_h - 13.0 * s * 1.35) * 0.5,
            12.5 * s,
            col(self.colors.fg, 0.98),
            FontFamily::Ui,
            msg.clipboard_read_confirm,
            false,
            clip,
        );
        self.register(confirm_rect, HitAction::ClipboardReadConfirm, None);
        let hover_cancel = self.hovered(&cancel_rect);
        self.rounded(
            cancel_rect.x,
            cancel_rect.y,
            cancel_rect.w,
            cancel_rect.h,
            8.0 * s,
            if hover_cancel {
                self.colors.control_bg_hover
            } else {
                self.colors.control_bg
            },
        );
        self.text(
            cancel_rect.x + 12.0 * s,
            cancel_rect.y + (btn_h - 13.0 * s * 1.35) * 0.5,
            12.5 * s,
            col(self.colors.fg, 0.96),
            FontFamily::Ui,
            msg.clipboard_read_cancel,
            false,
            clip,
        );
        self.register(cancel_rect, HitAction::ClipboardReadCancel, None);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SearchMatch {
    pub abs_row: u64,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy)]
pub struct PaneView<'a> {
    pub tab_id: usize,
    pub term: &'a Terminal,
    pub rect: Rect,
    pub selection: Option<Selection>,
    pub focused: bool,
    pub broadcast: bool,
    pub flow_paused: bool,
    pub bell_flash: bool,
}

#[derive(Clone, Debug)]
pub struct SplitHandleUi {
    pub path: Vec<bool>,
    pub columns: bool,
    pub area: Rect,
    pub rect: Rect,
}

pub struct SearchOverlay {
    pub query: String,
    pub case_sensitive: bool,
    pub regex: bool,
    pub whole_word: bool,
    pub count: usize,
    pub current: usize,
}

pub struct PaletteOverlay {
    pub query: String,
    pub items: Vec<String>,
    pub selected: usize,
    pub rename: bool,
}

#[derive(Clone, Debug)]
pub struct HintBadge {
    pub label: String,
    pub row: usize,
    pub col: usize,
}

pub struct HintsOverlay {
    pub badges: Vec<HintBadge>,
    pub filter: String,
    pub picked: Option<usize>,
}

pub struct ListOverlayItem {
    pub label: String,
    pub sub: String,
}

pub struct ListOverlay {
    pub title: String,
    pub query: String,
    pub placeholder: String,
    pub items: Vec<ListOverlayItem>,
    pub selected: usize,
}

pub struct FrameOverlays<'a> {
    pub search: Option<SearchOverlay>,
    pub palette: Option<PaletteOverlay>,
    pub paste_confirm: bool,
    pub clipboard_read_confirm: bool,
    pub search_matches: &'a [SearchMatch],
    pub search_current: Option<usize>,
    pub split_handles: &'a [SplitHandleUi],
    /// Visible selection of the focused pane, relative to the viewport.
    pub selection: Option<Selection>,
    pub selection_extras: &'a [(String, HitAction)],
    pub hints: Option<HintsOverlay>,
    pub list: Option<ListOverlay>,
    pub broadcast: bool,
    pub zoomed: bool,
}
