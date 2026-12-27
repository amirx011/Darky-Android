use super::*;
use darky_render::ShapeTag;
use std::cell::Cell;
use unicode_width::UnicodeWidthStr;

#[inline]
fn mix_style(mut hash: u64, value: u64) -> u64 {
    hash ^= value;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash.rotate_left(13)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn terminal_base_style_generation(
    term: &Terminal,
    sel: Option<Selection>,
    sel_bg: darky_term::Rgb,
    sel_fg: darky_term::Rgb,
    font_px: f32,
    cell_h: f32,
    scale: f32,
    font_generation: u64,
) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    h = mix_style(h, term.palette_generation());
    h = mix_style(h, term.alt_active() as u64);
    h = mix_style(h, font_generation);
    h = mix_style(h, rgb_bits(sel_bg));
    h = mix_style(h, rgb_bits(sel_fg));
    h = mix_style(h, rgb_bits(term.theme_default_bg()));
    h = mix_style(h, rgb_bits(term.theme_default_fg()));
    h = mix_style(h, font_px.to_bits() as u64);
    h = mix_style(h, cell_h.to_bits() as u64);
    h = mix_style(h, scale.to_bits() as u64);
    if let Some(sel) = sel {
        h = mix_style(h, ((sel.anchor.0 as u64) << 32) | sel.anchor.1 as u64);
        h = mix_style(h, ((sel.head.0 as u64) << 32) | sel.head.1 as u64);
        h = mix_style(h, sel.mode as u64);
    }
    h
}

fn rgb_bits(rgb: darky_term::Rgb) -> u64 {
    rgb[0] as u64 | ((rgb[1] as u64) << 8) | ((rgb[2] as u64) << 16)
}

/// Row-scoped style key: cursor blink/move and per-row glyph metrics only
/// invalidate the row that actually changed, leaving the rest of the viewport
/// reused from the shaping cache.
#[allow(clippy::too_many_arguments)]
fn terminal_row_style_generation(
    base: u64,
    term: &Terminal,
    row: usize,
    glyph_px: f32,
    line_height: f32,
    advance: f32,
    cursor: (usize, usize),
    focused: bool,
    blink_on: bool,
    scroll: usize,
) -> u64 {
    let mut h = base;
    h = mix_style(h, glyph_px.to_bits() as u64);
    h = mix_style(h, line_height.to_bits() as u64);
    h = mix_style(h, advance.to_bits() as u64);
    if row == cursor.1 {
        h = mix_style(h, focused as u64);
        h = mix_style(h, blink_on as u64);
        h = mix_style(h, (scroll == 0) as u64);
        h = mix_style(h, term.cursor_visible as u64);
        h = mix_style(h, term.cursor_shape as u64);
        h = mix_style(h, cursor.0 as u64);
    }
    h
}

impl<'a> FrameBuilder<'a> {
    pub(crate) fn draw_terminal(
        &mut self,
        tab_id: usize,
        term_rect: Rect,
        term: &Terminal,
        selection: Option<Selection>,
        focused: bool,
    ) {
        let s = self.s();
        let c_bg = term.theme_default_bg();
        self.quad(
            term_rect.x,
            term_rect.y,
            term_rect.w,
            term_rect.h,
            col(c_bg, self.layout.bg_alpha),
        );

        let pad = self.layout.pad;
        let cell_w = self.layout.cell_w;
        let cell_h = self.layout.cell_h;
        let font_px = self.layout.font_px;
        let ox = term_rect.x + pad;
        let oy = term_rect.y + pad;
        let cols = term.cols;
        let rows = term.rows;
        let clip = term_rect;
        let grid = GridGeom {
            origin_x: ox,
            origin_y: oy,
            cell_w,
            cell_h,
            cols,
            rows,
            clip,
        };

        // Region that stays visible if the settings panel overlays the terminal.
        let mut var_clip = clip;
        if let Some(panel) = self.layout.panel {
            if self.layout.settings_overlay {
                var_clip = if self.layout.rtl {
                    if let Some(inter) = var_clip.intersect(&Rect::new(
                        panel.right(),
                        panel.y,
                        var_clip.right() - panel.right(),
                        var_clip.h,
                    )) {
                        inter
                    } else {
                        var_clip
                    }
                } else if let Some(inter) = var_clip.intersect(&Rect::new(
                    var_clip.x,
                    panel.y,
                    panel.x - var_clip.x,
                    var_clip.h,
                )) {
                    inter
                } else {
                    var_clip
                };
            }
        }
        if focused {
            let mut grid = grid;
            grid.clip = var_clip;
            self.ui.grid = Some(grid);
            self.ui.term_rect = Some(term_rect);
        }
        let sel = selection;
        let scroll = term.scroll_offset;
        let term_cursor = term.cursor_position();
        let preedit_cols = if focused {
            preedit_columns(&self.ui.preedit, term_cursor.0, cols)
        } else {
            0
        };
        // Keep the blinking cursor after the composing word, not on its first
        // letter, since preedit text is drawn from `term_cursor` rightwards.
        let cursor = if preedit_cols > 0 {
            (
                (term_cursor.0 + preedit_cols).min(cols.saturating_sub(1)),
                term_cursor.1,
            )
        } else {
            term_cursor
        };
        let cursor_color = term.theme_cursor();
        let (theme_sel_bg, theme_sel_fg) = selection_colors(self.theme);
        let sel_bg = term.selection_bg.unwrap_or(theme_sel_bg);
        let sel_fg = term.selection_fg.unwrap_or(theme_sel_fg);
        let font_generation = self
            .renderer
            .as_deref_mut()
            .map(|renderer| renderer.shaping_font_generation())
            .unwrap_or(0);
        let base_style_generation = terminal_base_style_generation(
            term,
            sel,
            sel_bg,
            sel_fg,
            font_px,
            cell_h,
            s,
            font_generation,
        );
        let row_style_generation = Cell::new(base_style_generation);

        // Kitty graphics placements belong to the screen that created them.
        let top_i64 = term.scrolled_lines as i64 - term.scroll_offset as i64;
        draw_prompt_gutter(
            self, term, oy, term_rect, rows, cell_h, pad, top_i64, var_clip,
        );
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
                        placements.iter().copied().find(|p| {
                            p.virtual_placeholder && p.image_id == image_id
                        })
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

        let mut run: Option<TermRun> = None;
        let row_tag = Cell::new(None::<(u64, u64)>);
        let flush_run = |scene: &mut Scene,
                         run: &mut Option<TermRun>,
                         draw_y: f32,
                         row_y: f32,
                         ox: f32,
                         advance: f32,
                         font_px: f32,
                         line_height: f32,
                         clip: Rect,
                         cell_h: f32| {
            let Some(run) = run.take() else { return };
            if run.spans.iter().all(|span| span.text.is_empty()) {
                return;
            }
            let x = ox + run.start as f32 * advance;
            let w = run.end.saturating_sub(run.start).max(1) as f32 * advance;
            // Glyphs from fallback fonts (Persian, CJK, emoji, Nerd Icons) do
            // not have a monospace advance equal to `cell_w`. Clip every
            // non-ASCII run to its own cells so one glyph can never shift the
            // rest of the row.
            let clip_rect = if run.kind == RunKind::Ascii {
                Some(clip)
            } else {
                clip.intersect(&Rect::new(x, row_y, w, cell_h))
            };
            let Some(clip_rect) = clip_rect else { return };
            let shape_tag = row_tag.get().map(|(slot, line_generation)| ShapeTag {
                slot,
                line_generation,
                style_generation: row_style_generation.get(),
                // The run's start column is stable for a given line
                // generation, unlike a counter that shifts when runs clip.
                index: run.start as u32,
            });
            scene.text(TextItem {
                x,
                y: draw_y,
                font_size: font_px,
                line_height,
                family: FontFamily::Mono,
                spans: run.spans,
                width: None,
                clip: Some(clip_rect.tuple()),
                shape_tag,
            });
        };

        for row in 0..rows {
            let row_y = oy + row as f32 * cell_h;
            if row_y + cell_h < var_clip.y || row_y > var_clip.bottom() {
                continue;
            }
            let Some((line_generation, line)) = term.view_line_with_generation(row, scroll)
            else {
                continue;
            };
            let abs_row = if term.alt_active() {
                term.scrolled_lines + row as u64
            } else {
                term.scrolled_lines.saturating_sub(scroll as u64) + row as u64
            };
            let slot = ((tab_id as u64) << 32) | (abs_row & 0xffff_ffff);
            row_tag.set(Some((slot, line_generation)));
            let row_rtl_mask: Vec<bool> = if line
                .cells
                .iter()
                .take(cols)
                .any(|cell| !cell.is_spacer() && is_rtl_char(cell.ch))
            {
                let cells: Vec<Option<char>> = (0..cols)
                    .map(|idx| {
                        line.cells.get(idx).and_then(|cell| {
                            (!cell.is_spacer()).then_some(cell.ch)
                        })
                    })
                    .collect();
                rtl_run_mask(&cells)
            } else {
                Vec::new()
            };
            let doubled = line.size_attr != LineSize::Normal;
            let advance = if doubled { cell_w * 2.0 } else { cell_w };
            let glyph_px = if doubled { font_px * 2.0 } else { font_px };
            let (draw_y, line_height, row_clip) = match line.size_attr {
                LineSize::Normal | LineSize::DoubleWidth => {
                    (row_y, cell_h, var_clip)
                }
                LineSize::DoubleHeightTop => {
                    let Some(clip) = var_clip.intersect(&Rect::new(
                        var_clip.x,
                        row_y,
                        var_clip.w,
                        cell_h,
                    )) else {
                        continue;
                    };
                    (row_y, cell_h * 2.0, clip)
                }
                LineSize::DoubleHeightBottom => {
                    let Some(clip) = var_clip.intersect(&Rect::new(
                        var_clip.x,
                        row_y,
                        var_clip.w,
                        cell_h,
                    )) else {
                        continue;
                    };
                    (row_y - cell_h, cell_h * 2.0, clip)
                }
            };
            row_style_generation.set(terminal_row_style_generation(
                base_style_generation,
                term,
                row,
                glyph_px,
                line_height,
                advance,
                cursor,
                focused,
                self.blink_on,
                scroll,
            ));
            for col_i in 0..cols {
                let Some(cell) = line.cells.get(col_i) else {
                    break;
                };
                if cell.is_spacer() {
                    continue;
                }
                let span = if cell.width >= 2 { 2 } else { 1 };
                let x = ox + col_i as f32 * advance;
                let cw = advance * span as f32;
                if x + cw <= var_clip.x || x >= var_clip.right() {
                    flush_run(
                        self.scene,
                        &mut run,
                        draw_y,
                        row_y,
                        ox,
                        advance,
                        glyph_px,
                        line_height,
                        row_clip,
                        cell_h,
                    );
                    continue;
                }
                // Selection test.
                let selected = sel.is_some_and(|rect| cell_in_selection(rect, row, col_i));
                let mut fg_rgb = term.rgb_for(cell.fg);
                let mut bg_rgb = term.bg_rgb_for(cell.bg);
                let attrs = cell.attrs;
                if attrs.reverse {
                    std::mem::swap(&mut fg_rgb, &mut bg_rgb);
                }
                if attrs.dim {
                    fg_rgb = mix_rgb(fg_rgb, bg_rgb, 0.45);
                }
                if selected {
                    fg_rgb = sel_fg;
                }
                // Background.
                if bg_rgb != c_bg {
                    self.quad(x, row_y, cw, cell_h, col(bg_rgb, 1.0));
                }
                if selected {
                    self.quad(x, row_y, cw, cell_h, col(sel_bg, 1.0));
                }
                // Scrollback search highlights (current match is warmer).
                if focused && !self.overlays.search_matches.is_empty() {
                    let abs_row = if term.alt_active() {
                        term.scrolled_lines + row as u64
                    } else {
                        term.scrolled_lines.saturating_sub(scroll as u64) + row as u64
                    };
                    let matches = self.overlays.search_matches;
                    let row_start = matches.partition_point(|m| m.abs_row < abs_row);
                    let row_end =
                        row_start + matches[row_start..].partition_point(|m| m.abs_row <= abs_row);
                    for (offset, m) in matches[row_start..row_end].iter().enumerate() {
                        if col_i >= m.start && col_i < m.end {
                            let mi = row_start + offset;
                            let current = self.overlays.search_current == Some(mi);
                            let color = if current {
                                [1.0, 0.62, 0.12, 0.48]
                            } else {
                                [1.0, 0.86, 0.25, 0.28]
                            };
                            self.quad(x, row_y, cw, cell_h, color);
                            break;
                        }
                    }
                }

                // Kitty OSC 66 scaled text: the origin cell draws its glyph
                // run at the requested scale clipped to the multi-cell block.
                if let Some(meta) = cell.scale_meta.as_deref() {
                    if meta.is_origin {
                        flush_run(
                            self.scene,
                            &mut run,
                            draw_y,
                            row_y,
                            ox,
                            advance,
                            glyph_px,
                            line_height,
                            row_clip,
                            cell_h,
                        );
                        let block_w = meta.span_cols.max(1) as f32 * advance;
                        let block_h = meta.span_rows.max(1) as f32 * cell_h;
                        let block = Rect::new(x, row_y, block_w, block_h);
                        if let Some(clip_rect) = var_clip.intersect(&block) {
                            if bg_rgb != c_bg {
                                self.quad(
                                    block.x,
                                    block.y,
                                    block.w,
                                    block.h,
                                    col(bg_rgb, 1.0),
                                );
                            }
                            if !attrs.hidden {
                                let factor = (meta.scale as f32 * meta.num as f32
                                    / meta.den.max(1) as f32)
                                    .max(1.0);
                                let scaled_font = glyph_px * factor;
                                let line_h = scaled_font * 1.35;
                                let text_w =
                                    self.measure_w(&meta.text, FontFamily::Mono, scaled_font);
                                let tx = match meta.halign {
                                    1 => block.x + (block.w - text_w) * 0.5,
                                    2 => block.right() - text_w,
                                    _ => block.x,
                                };
                                let ty = match meta.valign {
                                    1 => block.y + (block.h - line_h) * 0.5,
                                    2 => block.bottom() - line_h,
                                    _ => block.y,
                                };
                                let text_color = col(fg_rgb, 1.0);
                                let shape_tag = row_tag.get().map(|(slot, line_generation)| ShapeTag {
                                    slot,
                                    line_generation,
                                    style_generation: row_style_generation.get(),
                                    index: col_i as u32,
                                });
                                self.scene.text(TextItem {
                                    x: tx,
                                    y: ty,
                                    font_size: scaled_font,
                                    line_height: line_h,
                                    family: FontFamily::Mono,
                                    spans: vec![TextSpan {
                                        text: meta.text.clone(),
                                        color: text_color,
                                        bold: attrs.bold,
                                        italic: attrs.italic,
                                    }],
                                    width: None,
                                    clip: Some(clip_rect.tuple()),
                                    shape_tag,
                                });
                            }
                        }
                    }
                    continue;
                }

                // Kitty Unicode placeholder cells are painted by the virtual
                // image pass above; never render the placeholder glyph itself.
                if cell.ch == '\u{10EEEE}' {
                    flush_run(
                        self.scene,
                        &mut run,
                        draw_y,
                        row_y,
                        ox,
                        advance,
                        glyph_px,
                        line_height,
                        row_clip,
                        cell_h,
                    );
                    continue;
                }

                // Decorations.
                let deco_color = if cell.underline_color != Color::Default {
                    col(term.rgb_for(cell.underline_color), 1.0)
                } else {
                    col(fg_rgb, 1.0)
                };
                if (attrs.underline != darky_term::UnderlineStyle::None || cell.hyperlink.is_some())
                    && !attrs.hidden
                {
                    use darky_term::UnderlineStyle;
                    let thickness = if attrs.underline == UnderlineStyle::Double {
                        2.0 * s
                    } else {
                        (1.0 * s).max(1.0)
                    };
                    let uy = row_y + cell_h - thickness - 1.0 * s;
                    match attrs.underline {
                        UnderlineStyle::Double => {
                            self.quad(x, uy, cw, thickness, deco_color);
                            self.quad(x, uy - 2.0 * s, cw, thickness, deco_color);
                        }
                        UnderlineStyle::Dotted => {
                            let dot = thickness.max(1.0);
                            let step = (4.0 * s).max(dot * 2.0);
                            let mut dx = 0.0;
                            while dx < cw {
                                self.quad(x + dx, uy, (dot).min(cw - dx), thickness, deco_color);
                                dx += step;
                            }
                        }
                        UnderlineStyle::Dashed => {
                            let dash = (cw * 0.55).max(2.0 * s);
                            self.quad(x, uy, dash.min(cw), thickness, deco_color);
                        }
                        UnderlineStyle::Curly => {
                            let amp = (1.2 * s).max(1.0);
                            let thick = thickness.max(1.0);
                            let bottom = row_y + cell_h - 1.0 * s;
                            let band_h = amp * 2.0 + thick;
                            self.push_quad(
                                Quad::rect(x, bottom - band_h, cw, band_h, deco_color)
                                    .procedural(
                                        ProceduralKind::Undercurl,
                                        undercurl_pattern(amp, thick),
                                    )
                                    .clipped(row_clip.tuple()),
                            );
                        }
                        _ => self.quad(x, uy, cw, thickness, deco_color),
                    }
                }
                if attrs.strike && !attrs.hidden {
                    let thickness = (1.0 * s).max(1.0);
                    self.quad(
                        x,
                        row_y + cell_h * 0.5 - thickness * 0.5,
                        cw,
                        thickness,
                        deco_color,
                    );
                }
                if attrs.overline && !attrs.hidden {
                    let thickness = (1.0 * s).max(1.0);
                    self.quad(x, row_y + 1.0 * s, cw, thickness, deco_color);
                }

                // Text.
                if attrs.hidden {
                    flush_run(
                        self.scene,
                        &mut run,
                        draw_y,
                        row_y,
                        ox,
                        advance,
                        glyph_px,
                        line_height,
                        row_clip,
                        cell_h,
                    );
                    continue;
                }
                let ch = cell.ch;
                let is_blank = ch == ' ' && cell.extra.is_none();
                if is_blank {
                    if row_rtl_mask.get(col_i).copied().unwrap_or(false) {
                        if let Some(prev) = &mut run {
                            if prev.kind == RunKind::Rtl {
                                if let Some(last) = prev.spans.last_mut() {
                                    last.text.push(' ');
                                }
                                prev.end = col_i + span;
                                continue;
                            }
                        }
                    }
                    flush_run(
                        self.scene,
                        &mut run,
                        draw_y,
                        row_y,
                        ox,
                        advance,
                        glyph_px,
                        line_height,
                        row_clip,
                        cell_h,
                    );
                    continue;
                }
                let mut text_color = col(fg_rgb, 1.0);
                // Block cursor inverts the glyph on the cursor cell.
                let cursor_here = block_cursor_cell(
                    focused,
                    scroll,
                    term.cursor_visible,
                    row,
                    col_i,
                    cursor,
                    term.cursor_shape,
                );
                if cursor_here && self.blink_on {
                    text_color = col(c_bg, 1.0);
                }
                if cell.extra.is_none() {
                    if let Some(shape) = procedural_glyph(ch) {
                        flush_run(
                            self.scene,
                            &mut run,
                            draw_y,
                            row_y,
                            ox,
                            advance,
                            glyph_px,
                            line_height,
                            row_clip,
                            cell_h,
                        );
                        let line = (1.0 * s).max(1.0);
                        self.push_quad(
                            Quad::rect(x, row_y, cw, cell_h, text_color)
                                .procedural(shape.kind, shape.pattern(line))
                                .clipped(row_clip.tuple()),
                        );
                        continue;
                    }
                }
                let bold = attrs.bold;
                let italic = attrs.italic;
                let mut glyph = String::new();
                glyph.push(ch);
                if let Some(extra) = &cell.extra {
                    glyph.push_str(extra);
                }
                // ASCII rows shape as one run (fast path). Everything else is
                // laid out against its own cell: right-to-left scripts keep
                // their bidi order, wide/emoji/icon glyphs cannot push their
                // neighbours out of the grid. Cells inside a line-level RTL
                // run (including spaces, punctuation and digits between RTL
                // words) join that run so cosmic-text reorders the phrase.
                let kind = if row_rtl_mask.get(col_i).copied().unwrap_or(false) {
                    RunKind::Rtl
                } else if cell.extra.is_some() || !ch.is_ascii() {
                    if is_rtl_char(ch) {
                        RunKind::Rtl
                    } else {
                        RunKind::Cell
                    }
                } else {
                    RunKind::Ascii
                };
                let same = match &run {
                    Some(prev) => {
                        kind != RunKind::Cell
                            && prev.kind == kind
                            && (kind == RunKind::Rtl
                                || (prev.spans[0].color == text_color
                                    && prev.spans[0].bold == bold
                                    && prev.spans[0].italic == italic))
                    }
                    None => false,
                };
                if !same {
                    flush_run(
                        self.scene,
                        &mut run,
                        draw_y,
                        row_y,
                        ox,
                        advance,
                        glyph_px,
                        line_height,
                        row_clip,
                        cell_h,
                    );
                    run = Some(TermRun {
                        start: col_i,
                        end: col_i + span,
                        kind,
                        spans: vec![TextSpan {
                            text: glyph,
                            color: text_color,
                            bold,
                            italic,
                        }],
                    });
                } else if let Some(prev) = &mut run {
                    prev.end = col_i + span;
                    if prev.kind == RunKind::Rtl {
                        // Keep one shaping buffer for the whole contiguous
                        // BiDi run; style/selection changes only split spans.
                        if let Some(last) = prev.spans.last_mut() {
                            if last.color == text_color
                                && last.bold == bold
                                && last.italic == italic
                            {
                                last.text.push_str(&glyph);
                            } else {
                                prev.spans.push(TextSpan {
                                    text: glyph,
                                    color: text_color,
                                    bold,
                                    italic,
                                });
                            }
                        }
                    } else {
                        prev.spans[0].text.push_str(&glyph);
                    }
                }
            }
            flush_run(
                self.scene,
                &mut run,
                draw_y,
                row_y,
                ox,
                advance,
                glyph_px,
                line_height,
                row_clip,
                cell_h,
            );
        }

        if !focused {
            return;
        }
        // IME preedit sits on top of the cursor cell until committed, unless
        // an active text overlay owns the composition.
        if !self.ui.preedit.is_empty() && !self.has_text_input_overlay() {
            let cx = ox + term_cursor.0 as f32 * cell_w;
            let cy = oy + term_cursor.1 as f32 * cell_h;
            let w = preedit_cols as f32 * cell_w;
            self.quad(cx, cy, w, cell_h, col(c_bg, 1.0));
            self.quad(
                cx,
                cy + cell_h - 2.0 * s,
                w,
                2.0 * s,
                col(cursor_color, 1.0),
            );
            let preedit = self.ui.preedit.clone();
            self.text(
                cx,
                cy,
                font_px,
                col(term.theme_default_fg(), 1.0),
                FontFamily::Mono,
                &preedit,
                false,
                Some(var_clip.tuple()),
            );
        }

        // Cursor.
        if scroll == 0 && term.cursor_visible && self.blink_on {
            let cx = ox + cursor.0 as f32 * cell_w;
            let cy = oy + cursor.1 as f32 * cell_h;
            let cursor_span = term
                .view_line(cursor.1, scroll)
                .and_then(|line| line.cells.get(cursor.0))
                .map(|c| if c.width >= 2 { 2.0 } else { 1.0 })
                .unwrap_or(1.0);
            let cursor_w = cell_w * cursor_span;
            let rect = Rect::new(cx, cy, cursor_w, cell_h);
            let visible = rect.intersects(&var_clip);
            if visible && cursor.0 < cols && cursor.1 < rows {
                let cursor_col = col(cursor_color, 0.9);
                match term.cursor_shape {
                    CursorShape::Block => {
                        // Quads are drawn before glyphs, so the cell text is
                        // rendered in the background color on top of this block.
                        self.quad(cx, cy, cursor_w, cell_h, col(cursor_color, 1.0));
                    }
                    CursorShape::Bar => {
                        let w = 2.0 * self.s();
                        self.quad(cx, cy, w, cell_h, cursor_col);
                    }
                    CursorShape::Underline => {
                        let h = (2.0 * self.s()).max(2.0);
                        self.quad(cx, cy + cell_h - h, cursor_w, h, cursor_col);
                    }
                }
            }
        }
    }
}

/// Visual state of the prompt gutter pill derived from OSC 133 marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PromptGutter {
    Running,
    Success,
    Failure,
}

/// Find the completion status for the prompt `A` mark at `index`.
pub(crate) fn prompt_gutter_state(marks: &[ShellMark], index: usize) -> PromptGutter {
    let Some(mark) = marks.get(index) else {
        return PromptGutter::Running;
    };
    let finished = marks
        .iter()
        .skip(index + 1)
        .find(|m| m.kind == 'D' && m.abs_row >= mark.abs_row);
    match finished {
        None => PromptGutter::Running,
        Some(d) if !matches!(d.exit_code, Some(code) if code != 0) => PromptGutter::Success,
        Some(_) => PromptGutter::Failure,
    }
}

pub(crate) fn prompt_gutter_color(kind: PromptGutter, accent: [u8; 3]) -> [f32; 4] {
    match kind {
        PromptGutter::Success => col([74, 222, 128], 0.95),
        PromptGutter::Failure => col([248, 113, 113], 0.95),
        PromptGutter::Running => col(accent, 0.95),
    }
}

/// Draw the exit-code gutter pills in the left padding next to each OSC 133
/// `A` prompt currently in view.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_prompt_gutter(
    builder: &mut FrameBuilder<'_>,
    term: &Terminal,
    oy: f32,
    term_rect: Rect,
    rows: usize,
    cell_h: f32,
    pad: f32,
    top_i64: i64,
    clip: Rect,
) {
    let marks = term.shell_marks();
    if marks.is_empty() {
        return;
    }
    let s = builder.s();
    let pill_w = (3.0 * s).max(1.0);
    // The pills live entirely in the left padding. With zero (or too little)
    // padding there is no room for them without covering terminal column 0.
    if pad < pill_w {
        return;
    }
    let gutter_x = term_rect.x + (pad - pill_w) * 0.5;
    // Leave a little extra vertical breathing room between consecutive pills.
    let pill_h = (cell_h - 5.5 * s).max(2.0);
    for (index, mark) in marks.iter().enumerate() {
        if mark.kind != 'A' {
            continue;
        }
        let view_row = mark.abs_row as i64 - top_i64;
        if view_row < 0 || view_row >= rows as i64 {
            continue;
        }
        let row_y = oy + view_row as f32 * cell_h;
        if row_y + cell_h < clip.y || row_y > clip.bottom() {
            continue;
        }
        let kind = prompt_gutter_state(marks, index);
        let color = prompt_gutter_color(kind, builder.colors.accent);
        let pill_y = row_y + (cell_h - pill_h) * 0.5;
        builder.rounded(gutter_x, pill_y, pill_w, pill_h, pill_w * 0.5, color);
    }
}

/// How a terminal run is shaped. ASCII cells are monospace and can share one
/// buffer; other glyphs are pinned to the cells they own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunKind {
    Ascii,
    Cell,
    Rtl,
}

pub(crate) struct TermRun {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) kind: RunKind,
    pub(crate) spans: Vec<TextSpan>,
}

/// Display columns reserved for the IME preedit string starting at
/// `cursor_col`, clamped to the remaining row width.
pub(crate) fn preedit_columns(preedit: &str, cursor_col: usize, cols: usize) -> usize {
    if preedit.is_empty() {
        return 0;
    }
    let avail = cols.saturating_sub(cursor_col).max(1);
    UnicodeWidthStr::width(preedit).max(1).min(avail)
}

/// Arabic, Hebrew, Syriac, Thaana, NKo and the Arabic presentation forms.
pub(crate) fn is_rtl_char(ch: char) -> bool {
    matches!(ch as u32,
        0x0590..=0x08FF
        | 0xFB1D..=0xFDFF
        | 0xFE70..=0xFEFF
        | 0x10800..=0x10FFF
        | 0x1E800..=0x1EFFF)
}

/// Compute a per-column mask for RTL paragraph runs on one terminal line.
///
/// Terminal cells store text in logical order. `unicode-bidi` resolves the
/// direction of spaces and punctuation, and everything between the first and
/// last RTL letter of a phrase is shaped as one RTL run so words, digits and
/// spaces reorder together. Leading/trailing blank grid cells stay excluded
/// so they cannot shift the phrase or extend the clip rectangle across the row.
pub(crate) fn rtl_run_mask(cells: &[Option<char>]) -> Vec<bool> {
    let mut mask = vec![false; cells.len()];
    let mut text = String::new();
    let mut offsets: Vec<Option<usize>> = vec![None; cells.len()];
    for (idx, cell) in cells.iter().enumerate() {
        if let Some(ch) = cell {
            offsets[idx] = Some(text.len());
            text.push(*ch);
        }
    }
    let mut first = None;
    let mut last = None;
    for (idx, cell) in cells.iter().enumerate() {
        if cell.is_some_and(is_rtl_char) {
            first.get_or_insert(idx);
            last = Some(idx);
        }
    }
    let (Some(first), Some(last)) = (first, last) else {
        return mask;
    };
    for slot in mask.iter_mut().take(last + 1).skip(first) {
        *slot = true;
    }
    // A strong LTR letter ends the mixed phrase; digits, punctuation and
    // non-RTL letters such as Arabic numerals stay attached to the RTL run.
    // Whitespace is only included when it sits between two included cells.
    let bidi = BidiInfo::new(&text, None);
    let strong_ltr = |idx: usize| -> bool {
        offsets[idx]
            .and_then(|offset| bidi.original_classes.get(offset))
            .is_some_and(|class| *class == BidiClass::L)
    };
    let attaches = |idx: usize| -> bool {
        cells[idx].is_some_and(|ch| ch != ' ') && !strong_ltr(idx)
    };
    let mut right = last;
    loop {
        let mut probe = right + 1;
        while probe < cells.len() && cells[probe] == Some(' ') {
            probe += 1;
        }
        if probe < cells.len() && attaches(probe) {
            for slot in mask.iter_mut().take(probe + 1).skip(right + 1) {
                *slot = true;
            }
            right = probe;
        } else {
            break;
        }
    }
    let mut left = first;
    loop {
        let mut probe = left;
        while probe > 0 && cells[probe - 1] == Some(' ') {
            probe -= 1;
        }
        if probe > 0 && attaches(probe - 1) {
            for slot in mask.iter_mut().take(left).skip(probe - 1) {
                *slot = true;
            }
            left = probe - 1;
        } else {
            break;
        }
    }
    mask
}

pub(crate) fn block_cursor_cell(
    focused: bool,
    scroll: usize,
    cursor_visible: bool,
    row: usize,
    col: usize,
    cursor: (usize, usize),
    shape: CursorShape,
) -> bool {
    focused
        && scroll == 0
        && cursor_visible
        && row == cursor.1
        && col == cursor.0
        && matches!(shape, CursorShape::Block)
}
