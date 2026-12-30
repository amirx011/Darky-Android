use super::*;

impl Terminal {
    pub(super) fn enter_alt_screen(&mut self, save_cursor: bool, clear: bool) {
        let cols = self.cols;
        if !self.alt_active {
            if save_cursor {
                self.save_cursor();
            }
            self.alt_active = true;
            // Horizontal margins belong to each screen; alt apps start full-width.
            self.alt.left_margin = 0;
            self.alt.right_margin = cols;
            let pen = Pen::default();
            if clear {
                for line in &mut self.alt.lines {
                    line.clear(&pen);
                }
                self.alt.cursor_x = 0;
                self.alt.cursor_y = 0;
                self.graphics.placements.retain(|p| !p.alt_screen);
                self.alt.scroll_top = 0;
                self.alt.scroll_bottom = self.rows - 1;
                self.alt.wrap_next = false;
                self.alt.pen = pen;
            }
        } else if clear {
            let pen = self.active_screen().pen;
            for line in &mut self.alt.lines {
                line.clear(&pen);
            }
            self.alt.cursor_x = 0;
            self.alt.cursor_y = 0;
            self.alt.scroll_top = 0;
            self.alt.scroll_bottom = self.rows - 1;
            self.alt.left_margin = 0;
            self.alt.right_margin = cols;
        }
        self.mark_all_dirty();
    }

    pub(super) fn leave_alt_screen(&mut self, restore_cursor: bool) {
        if self.alt_active {
            self.alt_active = false;
            if restore_cursor {
                self.restore_cursor();
            }
            self.scroll_offset = 0;
            self.mark_all_dirty();
        }
    }

    pub(super) fn decaln(&mut self) {
        let cols = self.cols;
        let rows = self.rows;
        let pen = Pen::default();
        self.slrm_enabled = false;
        self.scroll_offset_clear();
        let screen = self.active_screen_mut();
        screen.scroll_top = 0;
        screen.scroll_bottom = rows.saturating_sub(1);
        screen.left_margin = 0;
        screen.right_margin = cols;
        screen.origin_mode = false;
        screen.cursor_x = 0;
        screen.cursor_y = 0;
        screen.wrap_next = false;
        for line in &mut screen.lines {
            for cell in &mut line.cells {
                *cell = Cell::blank(&pen);
                cell.ch = 'E';
            }
            line.wrapped = false;
            line.size_attr = LineSize::Normal;
        }
        self.last_printed = None;
        self.mark_all_rows();
    }

    pub(super) fn decbi(&mut self) {
        let (left, right) = self.horizontal_margins();
        let (x, y) = self.cursor_position();
        if x > left {
            self.active_screen_mut().cursor_x -= 1;
            self.active_screen_mut().wrap_next = false;
            return;
        }
        let top = self.active_screen().scroll_top.min(self.rows - 1);
        let bottom = self
            .active_screen()
            .scroll_bottom
            .min(self.rows - 1)
            .max(top);
        let pen = self.erase_pen();
        {
            let screen = self.active_screen_mut();
            for row in top..=bottom {
                if let Some(line) = screen.lines.get_mut(row) {
                    shift_line_right(line, left, right, &pen);
                }
            }
            screen.wrap_next = false;
        }
        let _ = y;
        for row in top..=bottom {
            self.mark_row(row);
        }
    }

    pub(super) fn decfi(&mut self) {
        let (left, right) = self.horizontal_margins();
        let (x, _) = self.cursor_position();
        if x + 1 < right {
            let max_x = self.cols.saturating_sub(1);
            let s = self.active_screen_mut();
            s.cursor_x = (x + 1).min(max_x);
            s.wrap_next = false;
            return;
        }
        let top = self.active_screen().scroll_top.min(self.rows - 1);
        let bottom = self
            .active_screen()
            .scroll_bottom
            .min(self.rows - 1)
            .max(top);
        let pen = self.erase_pen();
        {
            let screen = self.active_screen_mut();
            for row in top..=bottom {
                if let Some(line) = screen.lines.get_mut(row) {
                    shift_line_left(line, left, right, &pen);
                }
            }
            screen.wrap_next = false;
        }
        for row in top..=bottom {
            self.mark_row(row);
        }
    }

    pub(super) fn reset(&mut self) {
        let cols = self.cols;
        let rows = self.rows;
        let pen = Pen::default();
        self.primary = Screen::new(cols, rows, &pen);
        self.alt = Screen::new(cols, rows, &pen);
        self.tab_stops = (0..cols).map(|i| i % 8 == 0).collect();
        self.synchronized_output = false;
        self.last_printed = None;
        self.alt_active = false;
        self.scroll_offset_clear();
        self.auto_wrap = true;
        self.insert_mode = false;
        self.newline_mode = false;
        self.cursor_visible = true;
        self.cursor_blink = true;
        self.cursor_shape = self.default_cursor_shape;
        self.app_cursor_keys = false;
        self.app_keypad = false;
        self.bracketed_paste = false;
        self.focus_reporting = false;
        self.mouse_mode = MouseMode::Off;
        self.mouse_encoding = MouseEncoding::X10;
        self.mouse_click = false;
        self.mouse_drag = false;
        self.mouse_move = false;
        self.kitty_keyboard_primary = KittyKeyboardState::default();
        self.kitty_keyboard_alt = KittyKeyboardState::default();
        self.color_scheme_updates = false;
        self.modify_other_keys = 0;
        self.reverse_wraparound = false;
        self.alternate_scroll = true;
        self.backarrow_bs = false;
        self.meta_sends_escape = true;
        self.alt_sends_escape = true;
        self.sgr_pixel_mouse = false;
        self.saved_private_modes.clear();
        self.sgr_stack.clear();
        self.unicode_core = false;
        self.sixel_scrolling = false;
        self.title_stack.clear();
        self.title_stack_kinds.clear();
        self.selection_bg = None;
        self.selection_fg = None;
        self.color_stack.clear();
        self.window_ops.clear();
        self.slrm_enabled = false;
        self.reverse_video = false;
        self.graphics.clear();
        self.hyperlinks.clear();
        self.hyperlink_ids.clear();
        self.prompt_markers.clear();
        self.shell_marks.clear();
        self.current_hyperlink = None;
        self.default_fg = self.base_fg;
        self.default_bg = self.base_bg;
        self.cursor_color = self.base_cursor;
        self.palette = self.base_palette;
        self.dirty = true;
        self.dirty_rows = vec![true; rows];
        self.touch_colors();
    }

    pub(super) fn scroll_offset_clear(&mut self) {
        self.scroll_offset = 0;
    }

    pub(super) fn soft_reset(&mut self) {
        self.auto_wrap = true;
        self.insert_mode = false;
        self.app_cursor_keys = false;
        self.app_keypad = false;
        self.cursor_visible = true;
        self.cursor_shape = self.default_cursor_shape;
        if self.alt_active {
            self.kitty_keyboard_alt = KittyKeyboardState::default();
        } else {
            self.kitty_keyboard_primary = KittyKeyboardState::default();
        }
        self.mouse_mode = MouseMode::Off;
        self.mouse_click = false;
        self.mouse_drag = false;
        self.mouse_move = false;
        self.bracketed_paste = false;
        self.focus_reporting = false;
        self.synchronized_output = false;
        self.modify_other_keys = 0;
        self.reverse_wraparound = false;
        self.alternate_scroll = true;
        self.backarrow_bs = false;
        self.meta_sends_escape = true;
        self.alt_sends_escape = true;
        self.sgr_pixel_mouse = false;
        self.saved_private_modes.clear();
        self.sgr_stack.clear();
        self.last_printed = None;
        let pen = Pen::default();
        self.primary.pen = pen;
        self.alt.pen = pen;
        self.primary.origin_mode = false;
        self.primary.charsets = [Charset::Ascii; 4];
        self.primary.gl = 0;
        self.primary.single_shift = None;
        self.alt.origin_mode = false;
        self.alt.charsets = [Charset::Ascii; 4];
        self.alt.gl = 0;
        self.alt.single_shift = None;
        self.active_screen_mut().scroll_top = 0;
        self.active_screen_mut().scroll_bottom = self.rows - 1;
        self.active_screen_mut().saved_cursor = None;
        self.slrm_enabled = false;
        let cols = self.cols;
        let screen = self.active_screen_mut();
        screen.left_margin = 0;
        screen.right_margin = cols;
    }

    pub(crate) fn esc_dispatch(&mut self, intermediates: &[u8], final_byte: u8) {
        if let Some(&inter) = intermediates.first() {
            match (inter, final_byte) {
                (b'(', b'0') => self.active_screen_mut().charsets[0] = Charset::DecSpecial,
                (b'(', b'A') => self.active_screen_mut().charsets[0] = Charset::Uk,
                (b'(', b'B') | (b'(', b'U') => {
                    self.active_screen_mut().charsets[0] = Charset::Ascii
                }
                (b')', b'0') => self.active_screen_mut().charsets[1] = Charset::DecSpecial,
                (b')', b'A') => self.active_screen_mut().charsets[1] = Charset::Uk,
                (b')', b'B') | (b')', b'U') => {
                    self.active_screen_mut().charsets[1] = Charset::Ascii
                }
                (b'*', b'0') => self.active_screen_mut().charsets[2] = Charset::DecSpecial,
                (b'*', b'A') => self.active_screen_mut().charsets[2] = Charset::Uk,
                (b'*', b'B') | (b'*', b'U') => {
                    self.active_screen_mut().charsets[2] = Charset::Ascii
                }
                (b'+', b'0') => self.active_screen_mut().charsets[3] = Charset::DecSpecial,
                (b'+', b'A') => self.active_screen_mut().charsets[3] = Charset::Uk,
                (b'+', b'B') | (b'+', b'U') => {
                    self.active_screen_mut().charsets[3] = Charset::Ascii
                }
                (b'#', b'3') => {
                    let y = self.active_screen().cursor_y;
                    if let Some(line) = self.active_screen_mut().lines.get_mut(y) {
                        line.size_attr = LineSize::DoubleHeightTop;
                    }
                    self.mark_row(y);
                }
                (b'#', b'4') => {
                    let y = self.active_screen().cursor_y;
                    if let Some(line) = self.active_screen_mut().lines.get_mut(y) {
                        line.size_attr = LineSize::DoubleHeightBottom;
                    }
                    self.mark_row(y);
                }
                (b'#', b'5') => {
                    let y = self.active_screen().cursor_y;
                    if let Some(line) = self.active_screen_mut().lines.get_mut(y) {
                        line.size_attr = LineSize::DoubleWidth;
                    }
                    self.mark_row(y);
                }
                (b'#', b'6') => {
                    let y = self.active_screen().cursor_y;
                    if let Some(line) = self.active_screen_mut().lines.get_mut(y) {
                        line.size_attr = LineSize::Normal;
                    }
                    self.mark_row(y);
                }
                (b'#', b'8') => self.decaln(),
                _ => {}
            }
            return;
        }
        match final_byte {
            b'6' => self.decbi(),
            b'9' => self.decfi(),
            b'n' => {
                // LS2: locking shift to G2.
                self.active_screen_mut().gl = 2;
            }
            b'o' => {
                // LS3: locking shift to G3.
                self.active_screen_mut().gl = 3;
            }
            b'N' => {
                // SS2: single shift to G2 for the next graphic character.
                self.active_screen_mut().single_shift = Some(2);
            }
            b'O' => {
                // SS3: single shift to G3 for the next graphic character.
                self.active_screen_mut().single_shift = Some(3);
            }
            b'7' => self.save_cursor(),
            b'8' => self.restore_cursor(),
            b'D' => {
                self.line_feed_index();
                let y = self.active_screen().cursor_y;
                self.mark_row(y);
            }
            b'E' => {
                let left = self.horizontal_margins().0;
                let s = self.active_screen_mut();
                s.cursor_x = left;
                self.line_feed_index();
                let y = self.active_screen().cursor_y;
                self.mark_row(y);
            }
            b'H' => {
                let x = self.active_screen().cursor_x;
                if x < self.tab_stops.len() {
                    self.tab_stops[x] = true;
                }
            }
            b'M' => {
                self.reverse_index();
                let y = self.active_screen().cursor_y;
                self.mark_row(y);
            }
            b'c' => self.reset(),
            b'=' => self.app_keypad = true,
            b'>' => self.app_keypad = false,
            b'Z' => {
                self.push_response(b"\x1b[?62;c");
            }
            _ => {}
        }
    }
}
