use super::*;

impl Terminal {
    pub fn print_char(&mut self, ch: char) {
        let width = ch.width().unwrap_or(0);
        if width == 0 {
            // Combining marks attach to the previously printed cell.
            if matches!(ch, '\u{200d}' | '\u{fe0f}' | '\u{fe0e}' | '\u{20e3}') {
                self.append_combining(ch);
                return;
            }
            if ch.is_control() {
                return;
            }
            self.append_combining(ch);
            return;
        }
        if self.can_join_previous(ch) && self.join_previous_cluster(ch) {
            return;
        }
        let slot = {
            let s = self.active_screen_mut();
            s.single_shift.take().unwrap_or(s.gl)
        };
        let charset = self.active_screen().charsets[slot.min(3)];
        let ch = translate_charset(charset, ch);
        let width = if self.cols < 2 { 1 } else { width.min(2) };
        if self.wrap_pending(width) {
            self.do_wrap();
        }
        let cols = self.cols;
        let (left_m, right_m) = self.horizontal_margins();
        let x = self.active_screen().cursor_x;
        if x < left_m || x >= right_m {
            let screen = self.active_screen_mut();
            screen.cursor_x = if x < left_m {
                left_m
            } else {
                right_m.saturating_sub(1)
            };
        }
        let mut width = width;
        if width == 2 && right_m.saturating_sub(left_m) < 2 {
            // A double-width glyph cannot fit in a 1-column DECSLRM region.
            width = 1;
        }
        let x = self.active_screen().cursor_x;
        if width == 2 && x + 2 > right_m {
            if self.auto_wrap {
                self.do_wrap();
            } else {
                let screen = self.active_screen_mut();
                screen.cursor_x = right_m.saturating_sub(2).max(left_m);
            }
        }
        let x = self.active_screen().cursor_x;
        if width == 2 && x + 2 > right_m {
            width = 1;
        }
        let y = self.active_screen().cursor_y;
        if self.insert_mode {
            self.insert_blanks_at(x, width);
        }
        let pen = self.active_screen().pen;
        let auto_wrap = self.auto_wrap;
        {
            let screen = self.active_screen_mut();
            let line = &mut screen.lines[y];
            if x < cols {
                let mut cell = Cell::from_pen(&pen);
                cell.ch = ch;
                cell.width = width as u8;
                line.cells[x] = cell;
            }
            if width == 2 && x + 1 < cols {
                let mut spacer = Cell::from_pen(&pen);
                spacer.ch = ' ';
                spacer.width = 0;
                line.cells[x + 1] = spacer;
            }
            // If we overwrote half of an existing wide cell, clean its other half.
            if x > 0 && line.cells[x - 1].width == 2 {
                line.cells[x - 1] = Cell::blank(&pen);
            }
            if x + width < cols
                && line
                    .cells
                    .get(x + width)
                    .map(|c| c.is_spacer())
                    .unwrap_or(false)
            {
                line.cells[x + width] = Cell::blank(&pen);
            }
            screen.cursor_x += width;
            if screen.cursor_x >= right_m {
                screen.cursor_x = right_m.saturating_sub(1).min(cols.saturating_sub(1));
                screen.wrap_next = auto_wrap;
            }
            line.wrapped = false;
        }
        self.last_printed = Some(ch);
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
        self.mark_row(y);
    }

    pub(super) fn previous_cell_target(&self) -> Option<(usize, usize)> {
        let s = self.active_screen();
        if !s.wrap_next && s.cursor_x == 0 {
            // No cell has been printed to the left on this row.
            return None;
        }
        let y = s.cursor_y;
        let candidate = if s.wrap_next {
            s.cursor_x.min(self.cols.saturating_sub(1))
        } else {
            s.cursor_x.saturating_sub(1)
        };
        let cell = s.lines.get(y)?.cells.get(candidate)?;
        let x = if cell.is_spacer() && candidate > 0 {
            candidate - 1
        } else {
            candidate
        };
        let cell = s.lines.get(y)?.cells.get(x)?;
        (cell.width != 0).then_some((x, y))
    }

    pub(super) fn can_join_previous(&self, ch: char) -> bool {
        if !self.unicode_core {
            return false;
        }
        let Some((x, y)) = self.previous_cell_target() else {
            return false;
        };
        let Some(cell) = self
            .active_screen()
            .lines
            .get(y)
            .and_then(|line| line.cells.get(x))
        else {
            return false;
        };
        if cell.ch == ' ' && cell.extra.is_none() {
            return false;
        }
        if is_skin_tone_modifier(ch) {
            return true;
        }
        if cell
            .extra
            .as_deref()
            .is_some_and(|extra| extra.ends_with('\u{200d}'))
        {
            // A zero-width joiner joins the next base symbol into the cluster.
            return true;
        }
        is_regional_indicator(ch) && is_regional_indicator(cell.ch) && cell.extra.is_none()
    }

    pub(super) fn join_previous_cluster(&mut self, ch: char) -> bool {
        let Some((x, y)) = self.previous_cell_target() else {
            return false;
        };
        self.append_to_cell(x, y, ch, true);
        true
    }

    pub(super) fn append_to_cell(&mut self, x: usize, y: usize, ch: char, adjust_width: bool) {
        let cols = self.cols;
        let (left_m, right_m) = self.horizontal_margins();
        let auto_wrap = self.auto_wrap;
        let pen = self.active_screen().pen;
        let old_width = match self
            .active_screen()
            .lines
            .get(y)
            .and_then(|line| line.cells.get(x))
        {
            Some(cell) if cell.width != 0 => cell.width as usize,
            _ => return,
        };
        let new_width = if adjust_width {
            let mut combined = self.active_screen().lines[y].cells[x].text();
            combined.push(ch);
            let desired = combined.width().clamp(1, 2);
            if desired == 2 && old_width == 1 {
                if x + 2 <= right_m && x + 1 < cols {
                    2
                } else {
                    1
                }
            } else if desired == 1 && old_width == 2 {
                1
            } else {
                old_width
            }
        } else {
            old_width
        };
        {
            let screen = self.active_screen_mut();
            let Some(line) = screen.lines.get_mut(y) else {
                return;
            };
            let Some(cell) = line.cells.get_mut(x) else {
                return;
            };
            cell.append_extra(ch);
            if new_width != old_width {
                cell.width = new_width as u8;
            }
            if new_width != old_width {
                if new_width == 2 {
                    if let Some(next) = line.cells.get_mut(x + 1) {
                        let mut spacer = Cell::from_pen(&pen);
                        spacer.ch = ' ';
                        spacer.width = 0;
                        *next = spacer;
                    }
                } else if line.cells.get(x + 1).is_some_and(Cell::is_spacer) {
                    line.cells[x + 1] = Cell::blank(&pen);
                }
                let next_x = x + new_width;
                if next_x >= right_m {
                    screen.cursor_x = right_m
                        .saturating_sub(1)
                        .min(cols.saturating_sub(1))
                        .max(left_m);
                    screen.wrap_next = auto_wrap;
                } else {
                    screen.cursor_x = next_x;
                    screen.wrap_next = false;
                }
            }
        }
        self.mark_row(y);
    }

    pub(super) fn append_combining(&mut self, ch: char) {
        let Some((target_x, y)) = self.previous_cell_target() else {
            return;
        };
        self.append_to_cell(target_x, y, ch, self.unicode_core);
    }

    pub(super) fn wrap_pending(&self, _width: usize) -> bool {
        self.active_screen().wrap_next
    }

    pub(super) fn do_wrap(&mut self) {
        let y = self.active_screen().cursor_y;
        let left = self.horizontal_margins().0;
        {
            let screen = self.active_screen_mut();
            screen.wrap_next = false;
            screen.cursor_x = left;
            if let Some(line) = screen.lines.get_mut(y) {
                line.wrapped = true;
                line.touch();
            }
        }
        self.line_feed_index();
        let y = self.active_screen().cursor_y;
        self.mark_row(y);
    }

    pub(super) fn insert_blanks_at(&mut self, x: usize, count: usize) {
        let cols = self.cols;
        let (left, right) = self.horizontal_margins();
        let right = right.min(cols);
        let left = left.min(right);
        let y = self.active_screen().cursor_y;
        let pen = self.erase_pen();
        let screen = self.active_screen_mut();
        let line = &mut screen.lines[y];
        if x < left || x >= right {
            return;
        }
        let count = count.min(right - x);
        line.cells.truncate(cols);
        let tail: Vec<Cell> = line.cells[x..right - count].to_vec();
        for (i, cell) in tail.into_iter().enumerate() {
            line.cells[x + count + i] = cell;
        }
        for cell in &mut line.cells[x..x + count] {
            *cell = Cell::blank(&pen);
        }
        normalize_wide(line, &pen);
        line.touch();
    }

    pub(super) fn line_feed_index(&mut self) {
        let y = self.active_screen().cursor_y;
        let bottom = self.active_screen().scroll_bottom.min(self.rows - 1);
        let top = self.active_screen().scroll_top.min(bottom);
        if y == bottom {
            self.scroll_up(1);
        } else if y + 1 < self.rows {
            self.active_screen_mut().cursor_y = y + 1;
        } else {
            let s = self.active_screen_mut();
            s.cursor_y = bottom;
        }
        let _ = top;
    }

    pub(super) fn reverse_index(&mut self) {
        let y = self.active_screen().cursor_y;
        let top = self.active_screen().scroll_top;
        if y == top {
            self.scroll_down(1);
        } else if y > 0 {
            self.active_screen_mut().cursor_y = y - 1;
        }
    }

    /// Keep alt-screen image anchors tied to their rows when the absolute
    /// scrollback base (`scrolled_lines`) moves.
    pub(super) fn shift_alt_placements(&mut self, delta: i64) {
        if delta == 0 {
            return;
        }
        for placement in &mut self.graphics.placements {
            if placement.alt_screen {
                let shifted = placement.abs_row as i64 + delta;
                placement.abs_row = shifted.max(0) as u64;
            }
        }
    }

    /// Move alt-screen image anchors with a scroll inside `top..=bottom`.
    pub(super) fn scroll_alt_placements(&mut self, top: usize, bottom: usize, count: usize, up: bool) {
        if count == 0 || top > bottom {
            return;
        }
        let height = bottom - top + 1;
        let count = count.min(height) as u64;
        let base = self.scrolled_lines;
        let top_abs = base.saturating_add(top as u64);
        let bottom_abs = base.saturating_add(bottom as u64);
        self.graphics.placements.retain_mut(|placement| {
            if !placement.alt_screen
                || placement.abs_row < top_abs
                || placement.abs_row > bottom_abs
            {
                return true;
            }
            if up {
                if placement.abs_row < top_abs.saturating_add(count) {
                    return false;
                }
                placement.abs_row -= count;
                true
            } else {
                let shifted = placement.abs_row.saturating_add(count);
                if shifted > bottom_abs {
                    return false;
                }
                placement.abs_row = shifted;
                true
            }
        });
    }

    pub(super) fn scroll_up(&mut self, count: usize) {
        let rows = self.rows;
        let cols = self.cols;
        let alt = self.alt_active;
        let old_scrolled = self.scrolled_lines;
        let top = self.active_screen().scroll_top.min(rows - 1);
        let bottom = self.active_screen().scroll_bottom.min(rows - 1).max(top);
        let count = count.min(bottom - top + 1);
        if count == 0 {
            return;
        }
        let (left, right) = self.horizontal_margins();
        let pen = self.erase_pen();
        if alt {
            scroll_region_up(&mut self.alt.lines, top, bottom, count, &pen, left, right);
            self.scroll_alt_placements(top, bottom, count, true);
        } else {
            for _ in 0..count {
                if top == 0
                    && bottom + 1 == rows
                    && left == 0
                    && right == cols
                    && !self.primary.lines.is_empty()
                {
                    // Full-width scroll at the top: move the line into history
                    // and append a blank row at the bottom.
                    let line = self.primary.lines.remove(0);
                    self.scrollback.push(line);
                    self.scrolled_lines += 1;
                    let cols = self.cols;
                    self.primary.lines.insert(bottom, Line::new(cols, &pen));
                } else {
                    scroll_region_up(&mut self.primary.lines, top, bottom, 1, &pen, left, right);
                }
            }
            let delta = self.scrolled_lines as i64 - old_scrolled as i64;
            if delta != 0 {
                self.shift_alt_placements(delta);
            }
        }
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
        self.mark_all_dirty();
    }

    pub(super) fn scroll_down(&mut self, count: usize) {
        let rows = self.rows;
        let alt = self.alt_active;
        let top = self.active_screen().scroll_top.min(rows - 1);
        let bottom = self.active_screen().scroll_bottom.min(rows - 1).max(top);
        let count = count.min(bottom - top + 1);
        if count == 0 {
            return;
        }
        let (left, right) = self.horizontal_margins();
        let pen = self.erase_pen();
        if alt {
            scroll_region_down(&mut self.alt.lines, top, bottom, count, &pen, left, right);
            self.scroll_alt_placements(top, bottom, count, false);
        } else {
            for _ in 0..count {
                scroll_region_down(&mut self.primary.lines, top, bottom, 1, &pen, left, right);
            }
        }
        self.mark_all_dirty();
    }

    pub(crate) fn execute_byte(&mut self, byte: u8) {
        match byte {
            0x07 => self.bell_pending = true,
            0x08 => {
                let (left, right) = self.horizontal_margins();
                let reverse = self.reverse_wraparound;
                let y = self.active_screen().cursor_y;
                let s = self.active_screen_mut();
                s.wrap_next = false;
                if s.cursor_x > left {
                    s.cursor_x -= 1;
                } else if reverse
                    && s.cursor_x == left
                    && y > 0
                    && s.lines.get(y - 1).is_some_and(|line| line.wrapped)
                {
                    s.cursor_y = y - 1;
                    s.cursor_x = right.saturating_sub(1);
                }
            }
            0x09 => self.tab_forward(1),
            0x0a..=0x0c => {
                if self.newline_mode {
                    let left = self.horizontal_margins().0;
                    self.active_screen_mut().cursor_x = left;
                }
                self.line_feed_index();
                let y = self.active_screen().cursor_y;
                self.mark_row(y);
            }
            0x0d => {
                let left = self.horizontal_margins().0;
                let s = self.active_screen_mut();
                s.cursor_x = left;
                s.wrap_next = false;
            }
            0x0e => {
                // SO: shift out to G1.
                self.active_screen_mut().gl = 1;
            }
            0x0f => {
                // SI: shift in to G0.
                self.active_screen_mut().gl = 0;
            }
            0x18 | 0x1a => {}
            _ => {}
        }
    }

    pub(super) fn tab_forward(&mut self, count: usize) {
        let cols = self.cols;
        let mut x = self.active_screen().cursor_x;
        for _ in 0..count {
            let mut next = cols.saturating_sub(1);
            for i in (x + 1)..cols {
                if self.tab_stops.get(i).copied().unwrap_or(false) {
                    next = i;
                    break;
                }
            }
            if next == x && x >= cols.saturating_sub(1) {
                break;
            }
            x = next;
        }
        let s = self.active_screen_mut();
        s.cursor_x = x;
        s.wrap_next = false;
    }

    pub(super) fn tab_backward(&mut self, count: usize) {
        let mut x = self.active_screen().cursor_x;
        for _ in 0..count {
            let mut prev = 0;
            for i in (0..x).rev() {
                if self.tab_stops.get(i).copied().unwrap_or(false) {
                    prev = i;
                    break;
                }
            }
            if prev == x {
                break;
            }
            x = prev;
        }
        let s = self.active_screen_mut();
        s.cursor_x = x;
        s.wrap_next = false;
    }

    pub(super) fn set_cursor(&mut self, x: usize, y: usize) {
        let cols = self.cols;
        let rows = self.rows;
        let origin = self.active_screen().origin_mode;
        let top = self.active_screen().scroll_top;
        let bottom = self.active_screen().scroll_bottom.min(rows - 1);
        let (mut x, mut y) = (x.min(cols - 1), y.min(rows - 1));
        let (left_m, right_m) = self.horizontal_margins();
        if self.slrm_enabled {
            if origin {
                x = x.saturating_add(left_m).min(right_m.saturating_sub(1));
            } else {
                x = x.clamp(left_m, right_m.saturating_sub(1));
            }
        }
        if origin {
            y = (y + top).min(bottom);
        }
        if y < top || y > bottom {
            y = if origin { top } else { y.min(rows - 1) };
        }
        let s = self.active_screen_mut();
        s.cursor_x = x;
        s.cursor_y = y;
        s.wrap_next = false;
        let _ = &mut x;
    }

    /// Place the cursor using physical screen coordinates, without applying
    /// DECOM origin-mode translation a second time. Used by graphics cursor
    /// advancement, which already computes physical rows.
    pub(super) fn set_cursor_physical(&mut self, x: usize, y: usize) {
        let cols = self.cols;
        let rows = self.rows;
        let (left_m, right_m) = self.horizontal_margins();
        let nx = if self.slrm_enabled {
            x.clamp(left_m, right_m.saturating_sub(1))
        } else {
            x.min(cols - 1)
        };
        let ny = y.min(rows - 1);
        let s = self.active_screen_mut();
        s.cursor_x = nx;
        s.cursor_y = ny;
        s.wrap_next = false;
    }

    pub(super) fn move_cursor_rel(&mut self, dx: i32, dy: i32) {
        let (x, y) = self.cursor_position();
        let cols = self.cols;
        let rows = self.rows;
        let top = self.active_screen().scroll_top;
        let bottom = self.active_screen().scroll_bottom.min(rows - 1);
        let (left_m, right_m) = self.horizontal_margins();
        let nx = if self.slrm_enabled {
            (x as i32 + dx).clamp(left_m as i32, right_m.saturating_sub(1) as i32) as usize
        } else {
            (x as i32 + dx).clamp(0, cols.saturating_sub(1) as i32) as usize
        };
        let ny = if dy == 0 {
            y
        } else {
            let raw = (y as i32 + dy).clamp(0, rows.saturating_sub(1) as i32) as usize;
            if dy < 0 {
                if y >= top {
                    raw.max(top)
                } else {
                    raw
                }
            } else if y <= bottom {
                raw.min(bottom)
            } else {
                raw
            }
        };
        let s = self.active_screen_mut();
        s.cursor_x = nx;
        s.cursor_y = ny;
        s.wrap_next = false;
    }

    pub(super) fn save_cursor(&mut self) {
        let s = self.active_screen_mut();
        s.saved_cursor = Some(SavedCursor {
            x: s.cursor_x,
            y: s.cursor_y,
            pen: s.pen,
            wrap_next: s.wrap_next,
            origin_mode: s.origin_mode,
            charsets: s.charsets,
            gl: s.gl,
            single_shift: s.single_shift,
        });
    }

    pub(super) fn restore_cursor(&mut self) {
        let saved = self.active_screen().saved_cursor.clone();
        let cols = self.cols;
        let rows = self.rows;
        let s = self.active_screen_mut();
        if let Some(saved) = saved {
            s.cursor_x = saved.x.min(cols - 1);
            s.cursor_y = saved.y.min(rows - 1);
            s.pen = saved.pen;
            s.wrap_next = saved.wrap_next;
            s.origin_mode = saved.origin_mode;
            s.charsets = saved.charsets;
            s.gl = saved.gl;
            s.single_shift = saved.single_shift;
        } else {
            s.cursor_x = 0;
            s.cursor_y = 0;
            s.pen = Pen::default();
            s.wrap_next = false;
        }
    }

    /// Active horizontal margins as `(left, right)` with right exclusive.
    pub(super) fn horizontal_margins(&self) -> (usize, usize) {
        let screen = self.active_screen();
        if self.slrm_enabled
            && screen.left_margin < screen.right_margin
            && screen.right_margin <= self.cols
        {
            (screen.left_margin, screen.right_margin)
        } else {
            (0, self.cols)
        }
    }

    /// Pen used to fill erased cells: only the background colour survives (BCE).
    pub(super) fn erase_pen(&self) -> Pen {
        Pen {
            bg: self.active_screen().pen.bg,
            ..Pen::default()
        }
    }

    pub(super) fn erase_cells(&mut self, y: usize, start: usize, end_exclusive: usize) {
        self.erase_cells_selective(y, start, end_exclusive, false);
    }

    pub(super) fn erase_cells_selective(
        &mut self,
        y: usize,
        start: usize,
        end_exclusive: usize,
        selective: bool,
    ) {
        if y >= self.rows {
            return;
        }
        let cols = self.cols;
        let start = start.min(cols);
        let end = end_exclusive.min(cols);
        if start >= end {
            self.mark_row(y);
            return;
        }
        let pen = self.erase_pen();
        let screen = self.active_screen_mut();
        if let Some(line) = screen.lines.get_mut(y) {
            let full_line = start == 0 && end == cols;
            if selective {
                let len = line.cells.len();
                let mut kept_protected = false;
                for i in start..end {
                    if line.cells[i].attrs.protected {
                        kept_protected = true;
                        continue;
                    }
                    if line.cells[i].is_spacer() && i > 0 && line.cells[i - 1].attrs.protected {
                        kept_protected = true;
                        continue;
                    }
                    if line.cells[i].width == 2 && i + 1 < len && line.cells[i + 1].attrs.protected
                    {
                        kept_protected = true;
                        continue;
                    }
                    line.cells[i] = Cell::blank(&pen);
                }
                if full_line && !kept_protected {
                    line.wrapped = false;
                    line.size_attr = LineSize::Normal;
                }
            } else {
                for cell in &mut line.cells[start..end] {
                    *cell = Cell::blank(&pen);
                }
                normalize_wide(line, &pen);
                if full_line {
                    line.wrapped = false;
                    line.size_attr = LineSize::Normal;
                }
            }
        }
        self.mark_row(y);
    }

    pub(super) fn erase_display(&mut self, mode: u16) {
        self.erase_display_selective(mode, false);
    }

    pub(super) fn erase_display_selective(&mut self, mode: u16, selective: bool) {
        let (x, y) = self.cursor_position();
        let cols = self.cols;
        let rows = self.rows;
        match mode {
            0 => {
                self.erase_cells_selective(y, x, cols, selective);
                for row in (y + 1)..rows {
                    self.erase_cells_selective(row, 0, cols, selective);
                }
            }
            1 => {
                for row in 0..y {
                    self.erase_cells_selective(row, 0, cols, selective);
                }
                self.erase_cells_selective(y, 0, x + 1, selective);
            }
            2 => {
                for row in 0..rows {
                    self.erase_cells_selective(row, 0, cols, selective);
                }
                if self.alt_active {
                    self.graphics.placements.retain(|p| !p.alt_screen);
                } else {
                    self.graphics
                        .placements
                        .retain(|p| p.alt_screen || p.abs_row < self.scrolled_lines);
                    // The visible grid is erased: drop prompt/command marks
                    // pinned to those rows so the gutter and prompt-jump
                    // targets do not outlive the text they described. Marks
                    // in scrollback stay valid.
                    self.prompt_markers.retain(|&m| m < self.scrolled_lines);
                    self.shell_marks
                        .retain(|mark| mark.abs_row < self.scrolled_lines);
                }
            }
            3 => {
                // ED 3 erases saved scrollback only; the visible screen (and
                // images pinned to it) stays. Rebase absolute line numbers so
                // the screen starts at zero again.
                let removed = self.scrolled_lines;
                self.graphics
                    .placements
                    .retain(|p| p.alt_screen || p.abs_row >= removed);
                for placement in &mut self.graphics.placements {
                    placement.abs_row = placement.abs_row.saturating_sub(removed);
                }
                self.prompt_markers.retain(|&m| m >= removed);
                for marker in &mut self.prompt_markers {
                    *marker -= removed;
                }
                self.shell_marks.retain(|mark| mark.abs_row >= removed);
                for mark in &mut self.shell_marks {
                    mark.abs_row -= removed;
                }
                self.scrollback.lines.clear();
                self.scrolled_lines = 0;
                self.scroll_offset = 0;
            }
            _ => {}
        }
        self.dirty = true;
    }

    pub(super) fn erase_line(&mut self, mode: u16) {
        self.erase_line_selective(mode, false);
    }

    pub(super) fn erase_line_selective(&mut self, mode: u16, selective: bool) {
        let (x, y) = self.cursor_position();
        let (left, right) = self.horizontal_margins();
        match mode {
            0 => self.erase_cells_selective(y, x.max(left), right, selective),
            1 => self.erase_cells_selective(y, left, (x + 1).min(right), selective),
            2 => self.erase_cells_selective(y, left, right, selective),
            _ => {}
        }
    }
}
