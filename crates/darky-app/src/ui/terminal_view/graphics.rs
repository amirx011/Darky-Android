use super::*;

impl<'a> FrameBuilder<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_kitty_graphics(
        &mut self,
        tab_id: usize,
        term: &Terminal,
        ox: f32,
        oy: f32,
        cell_w: f32,
        cell_h: f32,
        rows: usize,
        scroll: usize,
        top_i64: i64,
        var_clip: Rect,
    ) {
        let (placeholder_groups, placeholder_origins) =
            collect_placeholders(term, top_i64, rows, scroll);
        let mut placements: Vec<_> = term
            .graphics
            .placements
            .iter()
            .filter(|p| p.alt_screen == term.alt_active())
            .collect();
        placements.sort_by_key(|p| p.z_index);
        for placement in placements.iter().copied() {
            if placement.virtual_placeholder {
                continue;
            }
            let Some(image) = term.graphics.images.get(&placement.image_id) else {
                continue;
            };
            if image.width == 0 || image.height == 0 {
                continue;
            }
            let Some((origin_row, origin_col)) =
                resolve_placement_origin(placement, &placements, &placeholder_origins, 0)
            else {
                continue;
            };
            let px = ox + origin_col as f32 * cell_w + placement.x_offset as f32;
            let row = origin_row - top_i64;
            let py = oy + row as f32 * cell_h + placement.y_offset as f32;
            let (dw, dh) = if placement.cols > 0 && placement.rows > 0 {
                (
                    placement.cols as f32 * cell_w,
                    placement.rows as f32 * cell_h,
                )
            } else if placement.cols > 0 {
                let w = placement.cols as f32 * cell_w;
                (w, w * image.height as f32 / image.width as f32)
            } else if placement.rows > 0 {
                let h = placement.rows as f32 * cell_h;
                (h * image.width as f32 / image.height as f32, h)
            } else {
                (image.width as f32, image.height as f32)
            };
            let src_x = placement.src_x.min(image.width) as f32 / image.width as f32;
            let src_y = placement.src_y.min(image.height) as f32 / image.height as f32;
            let src_w = if placement.src_w == 0 {
                1.0 - src_x
            } else {
                (placement.src_w as f32 / image.width as f32).min(1.0 - src_x)
            };
            let src_h = if placement.src_h == 0 {
                1.0 - src_y
            } else {
                (placement.src_h as f32 / image.height as f32).min(1.0 - src_y)
            };
            let dst = Rect::new(px, py, dw, dh);
            if !dst.intersects(&var_clip) {
                continue;
            }
            let draw = ImageDraw {
                image_id: ((tab_id as u64) << 32) | image.id as u64,
                x: px,
                y: py,
                w: dw,
                h: dh,
                uv: [src_x, src_y, src_x + src_w, src_y + src_h],
                alpha: 1.0,
                clip: var_clip.tuple().into(),
            };
            if placement.z_index < 0 {
                self.scene.images_below.push(draw);
            } else {
                self.scene.images.push(draw);
            }
        }

        // Kitty Unicode placeholders (`U+10EEEE` + combining diacritics) pair
        // with virtual placements (`U=1`) and draw merged contiguous strips.
        for ((image_id, placement_id), mut cells) in placeholder_groups {
            let Some(image) = term.graphics.images.get(&image_id) else {
                continue;
            };
            if image.width == 0 || image.height == 0 {
                continue;
            }
            let virtual_placement = placements
                .iter()
                .copied()
                .find(|p| {
                    p.virtual_placeholder
                        && p.image_id == image_id
                        && p.placement_id == placement_id
                })
                .or_else(|| {
                    if placement_id == 0 {
                        placements
                            .iter()
                            .copied()
                            .find(|p| p.virtual_placeholder && p.image_id == image_id)
                    } else {
                        None
                    }
                });
            let Some(vp) = virtual_placement else {
                continue;
            };
            cells.sort_by_key(|(row, col, _)| (*row, *col));
            let grid_cols = if vp.cols > 0 {
                vp.cols
            } else {
                image.width.div_ceil(cell_w.max(1.0) as u32).max(1)
            } as f32;
            let grid_rows = if vp.rows > 0 {
                vp.rows
            } else {
                image.height.div_ceil(cell_h.max(1.0) as u32).max(1)
            } as f32;
            let image_w = image.width as f32;
            let image_h = image.height as f32;
            let src_x0 = vp.src_x.min(image.width) as f32 / image_w;
            let src_y0 = vp.src_y.min(image.height) as f32 / image_h;
            let src_w = if vp.src_w == 0 {
                image.width.saturating_sub(vp.src_x.min(image.width)) as f32 / image_w
            } else {
                vp.src_w
                    .min(image.width.saturating_sub(vp.src_x.min(image.width)))
                    as f32
                    / image_w
            };
            let src_h = if vp.src_h == 0 {
                image.height.saturating_sub(vp.src_y.min(image.height)) as f32 / image_h
            } else {
                vp.src_h
                    .min(image.height.saturating_sub(vp.src_y.min(image.height)))
                    as f32
                    / image_h
            };
            let mut idx = 0usize;
            while idx < cells.len() {
                let (abs_row, start_col, start_info) = cells[idx];
                let mut end = idx + 1;
                while end < cells.len() {
                    let (next_row, next_col, next_info) = cells[end];
                    let (prev_row, prev_col, prev_info) = cells[end - 1];
                    let contiguous = next_row == abs_row
                        && next_row == prev_row
                        && next_col == prev_col + 1
                        && next_info.row == prev_info.row
                        && next_info.col == prev_info.col + 1;
                    if !contiguous {
                        break;
                    }
                    end += 1;
                }
                let view_row = abs_row as i64 - top_i64;
                let last_info = cells[end - 1].2;
                let x = ox + start_col as f32 * cell_w;
                let y = oy + view_row as f32 * cell_h;
                let w = (end - idx) as f32 * cell_w;
                let dst = Rect::new(x, y, w, cell_h);
                if view_row >= 0 && view_row < rows as i64 && dst.intersects(&var_clip) {
                    let u0 = src_x0 + (start_info.col as f32 / grid_cols) * src_w;
                    let u1 = src_x0 + ((last_info.col + 1) as f32 / grid_cols) * src_w;
                    let v0 = src_y0 + (start_info.row as f32 / grid_rows) * src_h;
                    let v1 = src_y0 + ((last_info.row + 1) as f32 / grid_rows) * src_h;
                    let draw = ImageDraw {
                        image_id: ((tab_id as u64) << 32) | image.id as u64,
                        x,
                        y,
                        w,
                        h: cell_h,
                        uv: [
                            u0.min(u1).clamp(0.0, 1.0),
                            v0.min(v1).clamp(0.0, 1.0),
                            u0.max(u1).clamp(0.0, 1.0),
                            v0.max(v1).clamp(0.0, 1.0),
                        ],
                        alpha: 1.0,
                        clip: var_clip.tuple().into(),
                    };
                    if vp.z_index < 0 {
                        self.scene.images_below.push(draw);
                    } else {
                        self.scene.images.push(draw);
                    }
                }
                idx = end;
            }
        }
    }
}
