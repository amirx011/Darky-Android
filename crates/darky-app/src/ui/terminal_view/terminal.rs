use super::*;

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
        // On narrow viewports the settings panel overlays almost the whole
        // terminal, leaving only a thin edge strip. Drawing terminal content
        // clipped to that strip shows broken word fragments on whichever side
        // the panel does not cover (more noticeable in RTL). Leave a clean
        // terminal background in the strip instead.
        if self.layout.settings_overlay && self.layout.panel.is_some() {
            return;
        }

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
        let var_clip = clip;
        if focused {
            let mut grid = grid;
            grid.clip = var_clip;
            self.ui.grid = Some(grid);
            self.ui.term_rect = Some(term_rect);
        }
        let sel = selection;
        let scroll = term.scroll_offset;
        let term_cursor = term.cursor_position();
        let cursor_color = term.theme_cursor();
        let preedit_active = focused
            && scroll == 0
            && !self.ui.preedit.is_empty()
            && !self.has_text_input_overlay();
        let pending = if focused && scroll == 0 {
            self.ui.pending_commit.clone()
        } else {
            None
        };
        let cursor_line_generation = term
            .view_line_with_generation(term_cursor.1, scroll)
            .map(|(generation, _)| generation);
        let valid_pending = pending.as_ref().filter(|pending| {
            pending.row == term_cursor.1
                && pending.col == term_cursor.0
                && cursor_line_generation == Some(pending.line_generation)
                && std::time::Instant::now() < pending.expires
        });
        let overlay = if preedit_active {
            let text = if let Some(pending) = valid_pending {
                format!("{}{}", pending.text, self.ui.preedit)
            } else {
                self.ui.preedit.clone()
            };
            Some((text, true))
        } else {
            valid_pending.map(|pending| (pending.text.clone(), false))
        };
        let overlay_hash = overlay.as_ref().map(|(text, underline)| {
            let mut hash = 0xcbf2_9ce4_8422_2325u64;
            for byte in text.bytes() {
                hash = mix_style(hash, byte as u64 + 1);
            }
            mix_style(hash, *underline as u64 + 1)
        });
        let overlay_plan = overlay.as_ref().and_then(|(text, _)| {
            if text.is_empty() {
                return None;
            }
            let plan = plan_overlay(
                term_cursor.1,
                term_cursor.0,
                term.cursor_wrap_pending(),
                text,
                cols,
                rows,
            );
            if plan.segments.is_empty() {
                None
            } else {
                Some(plan)
            }
        });
        let effective_cursor_row = overlay_plan
            .as_ref()
            .map(|plan| plan.cursor_row)
            .unwrap_or(term_cursor.1);
        let effective_cursor_col = overlay_plan
            .as_ref()
            .map(|plan| plan.cursor_col)
            .unwrap_or(term_cursor.0);
        let mut cursor_visual: Option<(usize, usize)> = None;
        if focused {
            self.ui.row_maps.clear();
            self.ui.row_maps.resize_with(rows, RowMap::default);
        }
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
        self.draw_kitty_graphics(
            tab_id, term, ox, oy, cell_w, cell_h, rows, scroll, top_i64, var_clip,
        );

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
            let Some((line_generation, line)) = term.view_line_with_generation(row, scroll) else {
                continue;
            };
            let abs_row = if term.alt_active() {
                term.scrolled_lines + row as u64
            } else {
                term.scrolled_lines.saturating_sub(scroll as u64) + row as u64
            };
            let slot = ((tab_id as u64) << 32) | (abs_row & 0xffff_ffff);
            row_tag.set(Some((slot, line_generation)));
            let base_layout = self.ui.bidi_cache.layout(
                RowLayoutKey::new(line_generation, cols),
                &line.cells,
                cols,
            );
            let overlay_segment = overlay_plan.as_ref().and_then(|plan| plan.segment(row));
            let mut synthetic: Option<Vec<darky_term::Cell>> = None;
            let mut overlay_width = 0usize;
            if let Some(segment) = overlay_segment {
                let underline = overlay.as_ref().is_some_and(|(_, underline)| *underline);
                let pen = darky_term::Pen {
                    fg: Color::Default,
                    bg: Color::Default,
                    underline_color: if underline {
                        Color::rgb(cursor_color)
                    } else {
                        Color::Default
                    },
                    attrs: darky_term::Attrs {
                        underline: if underline {
                            darky_term::UnderlineStyle::Single
                        } else {
                            darky_term::UnderlineStyle::None
                        },
                        ..Default::default()
                    },
                    hyperlink: None,
                };
                let (cells, width) = overlay_cells(
                    &line.cells,
                    cols,
                    segment.start_col,
                    &segment.text,
                    &pen,
                    underline,
                );
                synthetic = Some(cells);
                overlay_width = width;
            }
            let cells: &[darky_term::Cell] = synthetic.as_deref().unwrap_or(&line.cells);
            let synthetic_layout;
            let layout: &RowLayout = if synthetic.is_some() {
                synthetic_layout = RowLayout::new(cells, cols);
                &synthetic_layout
            } else {
                base_layout.as_ref()
            };
            if focused && row < self.ui.row_maps.len() {
                self.ui.row_maps[row] = RowMap::from_layout(layout);
            }
            let cursor_boundary = if row == effective_cursor_row {
                effective_cursor_col.min(cols)
            } else {
                term_cursor.0.min(cols)
            };
            let cursor_target = layout.cursor_target_logical(cursor_boundary, cols);
            if focused && row == effective_cursor_row && row < rows {
                cursor_visual = Some(layout.cursor_visual(effective_cursor_col, cols));
            }
            let doubled = line.size_attr != LineSize::Normal;
            let advance = if doubled { cell_w * 2.0 } else { cell_w };
            let glyph_px = if doubled { font_px * 2.0 } else { font_px };
            let (draw_y, line_height, row_clip) = match line.size_attr {
                LineSize::Normal | LineSize::DoubleWidth => (row_y, cell_h, var_clip),
                LineSize::DoubleHeightTop => {
                    let Some(clip) =
                        var_clip.intersect(&Rect::new(var_clip.x, row_y, var_clip.w, cell_h))
                    else {
                        continue;
                    };
                    (row_y, cell_h * 2.0, clip)
                }
                LineSize::DoubleHeightBottom => {
                    let Some(clip) =
                        var_clip.intersect(&Rect::new(var_clip.x, row_y, var_clip.w, cell_h))
                    else {
                        continue;
                    };
                    (row_y - cell_h, cell_h * 2.0, clip)
                }
            };
            let mut row_generation = terminal_row_style_generation(
                base_style_generation,
                term,
                row,
                glyph_px,
                line_height,
                advance,
                (effective_cursor_col, effective_cursor_row),
                focused,
                self.blink_on,
                scroll,
            );
            if overlay_segment.is_some() {
                if let Some(hash) = overlay_hash {
                    row_generation = mix_style(row_generation, hash);
                }
                row_generation = mix_style(row_generation, overlay_width as u64);
            }
            row_style_generation.set(row_generation);
            for col_i in 0..cols {
                let Some(cell) = cells.get(col_i) else {
                    break;
                };
                if cell.is_spacer() {
                    continue;
                }
                let span = if cell.width >= 2 { 2 } else { 1 };
                let phrase = layout.phrase_at(col_i);
                let visual_col = layout.logical_to_visual(col_i);
                let x = ox + visual_col as f32 * advance;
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
                                self.quad(block.x, block.y, block.w, block.h, col(bg_rgb, 1.0));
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
                                let shape_tag =
                                    row_tag.get().map(|(slot, line_generation)| ShapeTag {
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
                if is_blank && phrase.is_none() {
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
                    (cursor_target, effective_cursor_row),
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
                // laid out against its own cell: right-to-left phrases are
                // shaped as one logical-order run and placed at their visual
                // span, while wide/emoji/icon glyphs stay pinned to their cell.
                let kind = if phrase.is_some() {
                    RunKind::Rtl
                } else if cell.extra.is_some() || !ch.is_ascii() {
                    RunKind::Cell
                } else {
                    RunKind::Ascii
                };
                let (run_start, run_end) = match phrase {
                    Some(phrase) => (phrase.visual_start, phrase.visual_end),
                    None => (visual_col, visual_col + span),
                };
                let same = match &run {
                    Some(prev) => {
                        kind != RunKind::Cell
                            && prev.kind == kind
                            && match kind {
                                RunKind::Rtl => {
                                    prev.start == run_start && prev.end == run_end
                                }
                                _ => {
                                    prev.spans[0].color == text_color
                                        && prev.spans[0].bold == bold
                                        && prev.spans[0].italic == italic
                                }
                            }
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
                        start: run_start,
                        end: run_end,
                        kind,
                        spans: vec![TextSpan {
                            text: glyph,
                            color: text_color,
                            bold,
                            italic,
                        }],
                    });
                } else if let Some(prev) = &mut run {
                    prev.end = run_end;
                    if prev.kind == RunKind::Rtl {
                        // Keep one shaping buffer for the whole RTL phrase;
                        // style/selection changes only split spans.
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
        // Cursor. IME preedit and the short-lived pending commit are folded
        // into the row layout above, so the cursor uses the same visual map.
        if scroll == 0
            && term.cursor_visible
            && self.blink_on
            && effective_cursor_row < rows
        {
            let (cursor_col, cursor_span) = cursor_visual.unwrap_or((
                effective_cursor_col.min(cols.saturating_sub(1)),
                1,
            ));
            let cx = ox + cursor_col as f32 * cell_w;
            let cy = oy + effective_cursor_row as f32 * cell_h;
            let cursor_w = cell_w * cursor_span as f32;
            let rect = Rect::new(cx, cy, cursor_w, cell_h);
            let visible = rect.intersects(&var_clip);
            if visible && effective_cursor_col <= cols {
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
