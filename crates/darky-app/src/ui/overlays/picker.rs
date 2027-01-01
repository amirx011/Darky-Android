use super::*;

impl<'a> FrameBuilder<'a> {
    pub(crate) fn draw_selection_overlay(&mut self, overlay: SelectionOverlay) {
        let SelectionOverlay {
            selection,
            start_visible,
            end_visible,
        } = overlay;
        if !self.layout.mobile
            || self.ui.settings_open
            || self.overlays.paste_confirm
            || self.overlays.clipboard_read_confirm
            || self.overlays.zmodem_confirm.is_some()
            || self.overlays.rdp_tofu.is_some()
            || self.overlays.rdp_credential.is_some()
            || self.overlays.palette.is_some()
            || self.overlays.list.is_some()
            || self.overlays.hints.is_some()
            || self.overlays.search.is_some()
            || self.ui.tab_list_open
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
        let clamp_col = |row: usize, col: usize| {
            self.ui
                .row_maps
                .get(row)
                .map(|map| map.logical_to_visual(col.min(grid.cols.saturating_sub(1))))
                .unwrap_or(col.min(grid.cols.saturating_sub(1)))
        };
        let start_visual = clamp_col(start.0, start.1);
        let end_visual = clamp_col(end.0, end.1);
        let start_col = start_visual as f32;
        let end_col = end_visual as f32;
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

        // Draw the stems first so the round handles sit on top. Endpoints that
        // are scrolled off-screen have no handle (and no hit target), so the
        // visible overlay never presents an edge-clamped handle that would
        // overwrite the off-screen endpoint when dragged.
        let stem_w = 2.5 * s;
        for (visible, cell_bottom, knob) in [
            (start_visible, start_bottom, start_knob),
            (end_visible, end_bottom, end_knob),
        ] {
            if !visible {
                continue;
            }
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
        for (visible, knob, kind) in [
            (start_visible, start_knob, SelectionHandle::Start),
            (end_visible, end_knob, SelectionHandle::End),
        ] {
            if !visible {
                continue;
            }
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
        let block_label = if block_active {
            format!("{} \u{2713}", msg.selection_block)
        } else {
            msg.selection_block.to_string()
        };
        let mut items: Vec<(String, HitAction, bool)> = vec![
            (msg.copy_action.to_string(), HitAction::CopySelection, true),
            (
                msg.paste_action.to_string(),
                HitAction::PasteClipboard,
                false,
            ),
            (msg.select_all.to_string(), HitAction::SelectAll, false),
            (
                block_label.to_string(),
                HitAction::SelectionBlockToggle,
                block_active,
            ),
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
        let handle_clearance = stem + radius + 12.0 * s;
        let below = sel_bottom + handle_clearance;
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
            let visual_col = self
                .ui
                .row_maps
                .get(badge.row)
                .map(|map| map.logical_to_visual(badge.col))
                .unwrap_or(badge.col);
            let bx = grid.origin_x + visual_col as f32 * grid.cell_w;
            let by = (grid.origin_y + badge.row as f32 * grid.cell_h - badge_h * 0.35)
                .max(clip.y + 1.0 * s);
            let bw =
                (self.measure_w(&badge.label, FontFamily::Mono, font) + 10.0 * s).max(18.0 * s);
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
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                4.5 * s,
                fill,
                1.0 * s,
                border,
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
            let msg = self.msg();
            let mut labels: Vec<(String, HitAction, bool)> = vec![
                (msg.hint_open.to_string(), HitAction::HintOpen(index), true),
                (
                    msg.copy_action.to_string(),
                    HitAction::HintCopy(index),
                    false,
                ),
                (
                    msg.paste_action.to_string(),
                    HitAction::HintPaste(index),
                    false,
                ),
                (msg.close.to_string(), HitAction::HintClose, false),
            ];
            if self.layout.rtl {
                labels.reverse();
            }
            let font = 12.0 * s;
            let pad_x = 12.0 * s;
            let gap = 4.0 * s;
            let btn_h = 30.0 * s;
            let container_pad = 4.0 * s;
            let max_row_w = (clip.w - 12.0 * s).max(120.0 * s) - 2.0 * container_pad;
            let shown_labels: Vec<String> = labels
                .iter()
                .map(|(label, _, _)| {
                    let natural = self.measure_w(label, FontFamily::Ui, font) + 2.0 * pad_x;
                    if natural > max_row_w {
                        self.elide(
                            label,
                            FontFamily::Ui,
                            font,
                            (max_row_w - 2.0 * pad_x).max(10.0),
                        )
                    } else {
                        label.clone()
                    }
                })
                .collect();
            let widths: Vec<f32> = shown_labels
                .iter()
                .map(|label| {
                    (self.measure_w(label, FontFamily::Ui, font) + 2.0 * pad_x)
                        .min(max_row_w)
                        .max(1.0)
                })
                .collect();
            let mut rows: Vec<Vec<usize>> = Vec::new();
            let mut row: Vec<usize> = Vec::new();
            let mut row_w = 0.0;
            for (i, width) in widths.iter().copied().enumerate() {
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
                row.push(i);
            }
            if !row.is_empty() {
                rows.push(row);
            }
            let row_widths: Vec<f32> = rows
                .iter()
                .map(|row| {
                    row.iter().map(|&i| widths[i]).sum::<f32>()
                        + gap * row.len().saturating_sub(1) as f32
                })
                .collect();
            let tb_w = row_widths.iter().copied().fold(0.0_f32, f32::max) + 2.0 * container_pad;
            let row_count = rows.len().max(1);
            let tb_h = btn_h * row_count as f32
                + gap * row_count.saturating_sub(1) as f32
                + 2.0 * container_pad;
            let anchor_visual = self
                .ui
                .row_maps
                .get(badge.row)
                .map(|map| map.logical_to_visual(badge.col))
                .unwrap_or(badge.col);
            let cx = grid.origin_x + (anchor_visual as f32 + 0.5) * grid.cell_w;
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
            let inner_w = tb_w - 2.0 * container_pad;
            let mut by = ty + container_pad;
            for (row_index, row) in rows.iter().enumerate() {
                let mut bx = tx + container_pad + (inner_w - row_widths[row_index]).max(0.0) * 0.5;
                for &i in row {
                    let (_, action, emphasized) = &labels[i];
                    let label = shown_labels[i].as_str();
                    let emphasized = *emphasized;
                    let rect = Rect::new(bx, by, widths[i], btn_h);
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
                        rect.x + (rect.w - tw).max(0.0) * 0.5,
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
                        Some((rect.x, rect.y, rect.right(), rect.bottom())),
                    );
                    self.register(rect, action.clone(), None);
                    bx += widths[i] + gap;
                }
                by += btn_h + gap;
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

    /// Draw an overlay text input, appending the IME preedit and a visible
    /// caret. The tail is kept in view so long queries stay readable.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_input_tail(
        &mut self,
        rect: Rect,
        query: &str,
        placeholder: &str,
        preedit: &str,
        font: f32,
        text_color: [f32; 4],
        placeholder_color: [f32; 4],
        family: FontFamily,
        align: Align,
        clip: Option<(f32, f32, f32, f32)>,
    ) {
        let max_w = rect.w.max(0.0);
        let line_h = font * 1.35;
        let y = rect.y + (rect.h - line_h) * 0.5;
        if query.is_empty() && preedit.is_empty() {
            let shown = fit_input_tail(placeholder, max_w, |candidate| {
                self.measure_w(candidate, family, font)
            });
            let w = self.measure_w(&shown, family, font);
            let x = match align {
                Align::Start => rect.x,
                Align::Center => rect.x + (rect.w - w) * 0.5,
                Align::End => rect.right() - w,
            };
            self.text(x, y, font, placeholder_color, family, &shown, false, clip);
            return;
        }
        let full = format!("{query}{preedit}|");
        let (ellipsis, start) = input_tail_start(&full, max_w, |candidate| {
            self.measure_w(candidate, family, font)
        });
        let accent = col(self.colors.accent, 1.0);
        let query_end = query.len();
        let preedit_end = query_end + preedit.len();
        let caret_end = full.len();
        let mut spans: Vec<TextSpan> = Vec::new();
        let mut shown = String::new();
        if ellipsis {
            spans.push(TextSpan::new("…", text_color));
            shown.push('…');
        }
        for (seg_start, seg_end, color) in [
            (0usize, query_end, text_color),
            (query_end, preedit_end, accent),
            (preedit_end, caret_end, accent),
        ] {
            let a = seg_start.max(start);
            let b = seg_end.min(caret_end);
            if a < b {
                let part = &full[a..b];
                spans.push(TextSpan::new(part, color));
                shown.push_str(part);
            }
        }
        let w = self.measure_w(&shown, family, font);
        let x = match align {
            Align::Start => rect.x,
            Align::Center => rect.x + (rect.w - w) * 0.5,
            Align::End => rect.right() - w,
        };
        self.text_spans(x, y, font, family, spans, clip);
    }
}
