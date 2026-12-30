use super::*;

impl Terminal {
    pub(crate) fn csi_private(&mut self, params: &[Vec<u16>], final_byte: u8) {
        let values: Vec<u16> = params.iter().filter_map(|g| g.first().copied()).collect();
        let first = values.first().copied().unwrap_or(0);
        let arg =
            |idx: usize, def: u16| values.get(idx).copied().filter(|v| *v != 0).unwrap_or(def);
        match final_byte {
            b's' => {
                // XTSAVE: save the listed private modes.
                for mode in values {
                    if let Some(on) = self.private_mode_enabled(mode) {
                        if self.saved_private_modes.len() < 256 {
                            self.saved_private_modes.insert(mode, on);
                        }
                    }
                }
            }
            b'r' => {
                // XTRESTORE: restore previously saved private modes.
                for mode in values {
                    if let Some(on) = self.saved_private_modes.get(&mode).copied() {
                        self.set_private_mode(mode, on);
                    }
                }
            }
            b'm' if first == 4 => {
                // XTerm modifyOtherKeys query.
                self.push_response(format!("\x1b[>4;{}m", self.modify_other_keys).as_bytes());
            }
            b'h' => {
                for mode in values {
                    self.set_private_mode(mode, true);
                }
            }
            b'l' => {
                for mode in values {
                    self.set_private_mode(mode, false);
                }
            }
            b'J' => self.erase_display_selective(arg(0, 0), true),
            b'K' => self.erase_line_selective(arg(0, 0), true),
            b'n' => match first {
                6 => {
                    let (x, y) = self.cursor_position();
                    let origin = self.active_screen().origin_mode;
                    let top = self.active_screen().scroll_top;
                    let y = if origin { y.saturating_sub(top) } else { y };
                    let x = if origin && self.slrm_enabled {
                        x.saturating_sub(self.horizontal_margins().0)
                    } else {
                        x
                    };
                    self.push_response(format!("\x1b[?{};{}R", y + 1, x + 1).as_bytes());
                }
                15 => self.push_response(b"\x1b[?13n"),
                25 => self.push_response(b"\x1b[?20n"),
                996 => {
                    let code = if self.light_theme { 2 } else { 1 };
                    self.push_response(format!("\x1b[?997;{code}n").as_bytes());
                }
                _ => {}
            },
            b'S' => {
                // XTSMGRAPHICS: Pi=1 color registers, Pi=2 Sixel geometry.
                let pa = values.get(1).copied().unwrap_or(1);
                match first {
                    1 if pa != 3 => {
                        self.push_response(b"\x1b[?1;0;256S");
                    }
                    2 if pa != 3 => {
                        let (w, h) = self.screen_px;
                        self.push_response(format!("\x1b[?2;0;{w};{h}S").as_bytes());
                    }
                    _ => {}
                }
            }
            b'c' => {
                // DA1
                self.push_response(b"\x1b[?62;4;6;22c");
            }
            b'u' => {
                // Kitty keyboard query
                let flags = self.kitty_keyboard().flags;
                self.push_response(format!("\x1b[?{}u", flags).as_bytes());
            }
            b'p' if first == 1 => {
                // DECRQM? ignore
            }
            _ => {}
        }
    }

    pub(crate) fn csi_gt(&mut self, params: &[Vec<u16>], final_byte: u8) {
        let values: Vec<u16> = params.iter().filter_map(|g| g.first().copied()).collect();
        match final_byte {
            b'u' => {
                let flags = values.first().copied().unwrap_or(0).min(31) as u8;
                const MAX_KITTY_KB_STACK: usize = 64;
                let kb = self.kitty_keyboard_mut();
                if kb.stack.len() >= MAX_KITTY_KB_STACK {
                    kb.stack.remove(0);
                }
                kb.stack.push(kb.flags);
                kb.flags = flags;
            }
            b'c' => {
                // DA2
                self.push_response(b"\x1b[>0;2;0c");
            }
            b'q' => {
                // XTVERSION
                self.push_response(
                    format!("\x1bP>|darky({})\x1b\\", env!("CARGO_PKG_VERSION")).as_bytes(),
                );
            }
            b'm' => {
                // modifyOtherKeys: CSI > 4 ; Ps m sets 0..=2; CSI > 4 m resets.
                let level = values
                    .get(1)
                    .copied()
                    .filter(|v| *v != 0)
                    .unwrap_or(0)
                    .min(2) as u8;
                if values.first().copied() == Some(4) {
                    self.modify_other_keys = level;
                }
            }
            _ => {}
        }
    }

    pub(crate) fn csi_lt(&mut self, params: &[Vec<u16>], final_byte: u8) {
        let values: Vec<u16> = params.iter().filter_map(|g| g.first().copied()).collect();
        if final_byte == b'u' {
            let count = values.first().copied().unwrap_or(1).max(1) as usize;
            for _ in 0..count {
                let kb = self.kitty_keyboard_mut();
                if let Some(flags) = kb.stack.pop() {
                    kb.flags = flags;
                } else {
                    kb.flags = 0;
                    break;
                }
            }
        }
    }

    pub(crate) fn csi_eq(&mut self, params: &[Vec<u16>], final_byte: u8) {
        let values: Vec<u16> = params.iter().filter_map(|g| g.first().copied()).collect();
        if final_byte == b'u' {
            let flags = values.first().copied().unwrap_or(0).min(31) as u8;
            let mode = values.get(1).copied().unwrap_or(1);
            let kb = self.kitty_keyboard_mut();
            match mode {
                2 => kb.flags |= flags,
                3 => kb.flags &= !flags,
                _ => kb.flags = flags,
            }
        }
    }

    /// DECRQM answer: 0 = unknown, 1 = set, 2 = reset.
    pub(crate) fn mode_state(&self, private: bool, mode: u16) -> u8 {
        let on = |b: bool| if b { 1 } else { 2 };
        if !private {
            return match mode {
                4 => on(self.insert_mode),
                20 => on(self.newline_mode),
                _ => 0,
            };
        }
        match mode {
            1 => on(self.app_cursor_keys),
            5 => on(self.reverse_video),
            6 => on(self.active_screen().origin_mode),
            45 => on(self.reverse_wraparound),
            66 => on(self.app_keypad),
            67 => on(self.backarrow_bs),
            69 => on(self.slrm_enabled),
            7 => on(self.auto_wrap),
            12 => on(self.cursor_blink),
            25 => on(self.cursor_visible),
            47 | 1047 | 1049 => on(self.alt_active),
            1000 => on(self.mouse_click),
            1002 => on(self.mouse_drag),
            1003 => on(self.mouse_move),
            1004 => on(self.focus_reporting),
            1005 => on(self.mouse_encoding == MouseEncoding::Utf8),
            1006 => on(self.mouse_encoding == MouseEncoding::Sgr),
            1007 => on(self.alternate_scroll),
            1015 => on(self.mouse_encoding == MouseEncoding::Urxvt),
            1016 => on(self.sgr_pixel_mouse),
            1036 => on(self.meta_sends_escape),
            1039 => on(self.alt_sends_escape),
            2004 => on(self.bracketed_paste),
            2026 => on(self.synchronized_output),
            2027 => on(self.unicode_core),
            2031 => on(self.color_scheme_updates),
            8452 => on(self.sixel_scrolling),
            _ => 0,
        }
    }

    pub(crate) fn private_mode_enabled(&self, mode: u16) -> Option<bool> {
        let state = self.mode_state(true, mode);
        match state {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }

    pub(crate) fn set_ansi_mode(&mut self, mode: u16, on: bool) {
        match mode {
            4 => self.insert_mode = on,
            20 => self.newline_mode = on,
            _ => {}
        }
    }

    pub(crate) fn set_private_mode(&mut self, mode: u16, on: bool) {
        match mode {
            1 => self.app_cursor_keys = on,
            5 => {
                // DECSCNM reverse video swaps the current default fg/bg
                // colours so OSC 10/11 overrides survive toggling.
                if self.reverse_video != on {
                    self.reverse_video = on;
                    std::mem::swap(&mut self.default_fg, &mut self.default_bg);
                    self.touch_colors();
                }
                self.mark_all_dirty();
            }
            6 => {
                let left = self.horizontal_margins().0;
                let s = self.active_screen_mut();
                s.origin_mode = on;
                s.cursor_x = left;
                s.cursor_y = if on { s.scroll_top } else { 0 };
                s.wrap_next = false;
            }
            7 => self.auto_wrap = on,
            45 => self.reverse_wraparound = on,
            66 => self.app_keypad = on,
            67 => self.backarrow_bs = on,
            69 => {
                self.slrm_enabled = on;
                if !on {
                    let cols = self.cols;
                    let s = self.active_screen_mut();
                    s.left_margin = 0;
                    s.right_margin = cols;
                }
            }
            12 => self.cursor_blink = on,
            25 => self.cursor_visible = on,
            47 => {
                if on {
                    self.enter_alt_screen(false, false);
                } else {
                    self.leave_alt_screen(false);
                }
            }
            1000 => {
                self.mouse_click = on;
                self.update_mouse_mode();
            }
            1002 => {
                self.mouse_drag = on;
                self.update_mouse_mode();
            }
            1003 => {
                self.mouse_move = on;
                self.update_mouse_mode();
            }
            1004 => self.focus_reporting = on,
            1005 => {
                if on {
                    self.sgr_pixel_mouse = false;
                    self.mouse_encoding = MouseEncoding::Utf8;
                } else if self.mouse_encoding == MouseEncoding::Utf8 {
                    self.mouse_encoding = MouseEncoding::X10;
                }
            }
            1006 => {
                if on {
                    self.sgr_pixel_mouse = false;
                    self.mouse_encoding = MouseEncoding::Sgr;
                } else if self.mouse_encoding == MouseEncoding::Sgr {
                    self.mouse_encoding = MouseEncoding::X10;
                }
            }
            1007 => self.alternate_scroll = on,
            1015 => {
                if on {
                    self.sgr_pixel_mouse = false;
                    self.mouse_encoding = MouseEncoding::Urxvt;
                } else if self.mouse_encoding == MouseEncoding::Urxvt {
                    self.mouse_encoding = MouseEncoding::X10;
                }
            }
            1016 => {
                if on {
                    self.sgr_pixel_mouse = true;
                    self.mouse_encoding = MouseEncoding::SgrPixel;
                } else if self.mouse_encoding == MouseEncoding::SgrPixel {
                    self.sgr_pixel_mouse = false;
                    self.mouse_encoding = MouseEncoding::X10;
                }
            }
            1036 => self.meta_sends_escape = on,
            1039 => self.alt_sends_escape = on,
            1047 => {
                if on {
                    self.enter_alt_screen(false, true);
                } else {
                    self.leave_alt_screen(false);
                }
            }
            1048 => {
                if on {
                    self.save_cursor();
                } else {
                    self.restore_cursor();
                }
            }
            1049 => {
                if on {
                    self.enter_alt_screen(true, true);
                } else {
                    self.leave_alt_screen(true);
                }
            }
            2004 => self.bracketed_paste = on,
            2026 => {
                self.synchronized_output = on;
                if !on {
                    self.mark_all_dirty();
                }
            }
            2027 => self.unicode_core = on,
            2031 => self.color_scheme_updates = on,
            8452 => self.sixel_scrolling = on,
            _ => {}
        }
    }

    pub(crate) fn apply_sgr(&mut self, params: &[Vec<u16>]) {
        let groups: Vec<Vec<u16>> = if params.is_empty() {
            vec![vec![0]]
        } else {
            params.to_vec()
        };
        let mut i = 0;
        while i < groups.len() {
            let group = &groups[i];
            let code = group.first().copied().unwrap_or(0);
            let mut consumed = 0usize;
            let pen = self.active_screen_mut();
            match code {
                0 => pen.pen.reset(),
                1 => pen.pen.attrs.bold = true,
                2 => pen.pen.attrs.dim = true,
                3 => pen.pen.attrs.italic = true,
                4 => {
                    let style = group.get(1).copied().unwrap_or(1);
                    pen.pen.attrs.underline = match style {
                        0 => UnderlineStyle::None,
                        1 => UnderlineStyle::Single,
                        2 => UnderlineStyle::Double,
                        3 => UnderlineStyle::Curly,
                        4 => UnderlineStyle::Dotted,
                        5 => UnderlineStyle::Dashed,
                        _ => UnderlineStyle::Single,
                    };
                }
                5 | 6 => pen.pen.attrs.blink = true,
                7 => pen.pen.attrs.reverse = true,
                8 => pen.pen.attrs.hidden = true,
                9 => pen.pen.attrs.strike = true,
                21 => pen.pen.attrs.underline = UnderlineStyle::Double,
                22 => {
                    pen.pen.attrs.bold = false;
                    pen.pen.attrs.dim = false;
                }
                23 => pen.pen.attrs.italic = false,
                24 => pen.pen.attrs.underline = UnderlineStyle::None,
                25 => pen.pen.attrs.blink = false,
                27 => pen.pen.attrs.reverse = false,
                28 => pen.pen.attrs.hidden = false,
                29 => pen.pen.attrs.strike = false,
                30..=37 => pen.pen.fg = Color::Indexed((code - 30) as u8),
                38 => {
                    if let Some((color, used)) = parse_extended_color(&groups, i, true) {
                        pen.pen.fg = color;
                        consumed = used;
                    }
                }
                39 => pen.pen.fg = Color::Default,
                40..=47 => pen.pen.bg = Color::Indexed((code - 40) as u8),
                48 => {
                    if let Some((color, used)) = parse_extended_color(&groups, i, false) {
                        pen.pen.bg = color;
                        consumed = used;
                    }
                }
                49 => pen.pen.bg = Color::Default,
                53 => pen.pen.attrs.overline = true,
                55 => pen.pen.attrs.overline = false,
                58 => {
                    if let Some((color, used)) = parse_extended_color(&groups, i, true) {
                        pen.pen.underline_color = color;
                        consumed = used;
                    }
                }
                59 => pen.pen.underline_color = Color::Default,
                90..=97 => pen.pen.fg = Color::Indexed((code - 90 + 8) as u8),
                100..=107 => pen.pen.bg = Color::Indexed((code - 100 + 8) as u8),
                _ => {}
            }
            i += 1 + consumed;
        }
    }
}
