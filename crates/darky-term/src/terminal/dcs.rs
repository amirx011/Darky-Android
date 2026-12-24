use super::*;

impl Terminal {
    pub(crate) fn apc_dispatch(&mut self, bytes: &[u8]) {
        if bytes.first() == Some(&b'G') {
            let cursor = self.cursor_position();
            let absolute = self.scrolled_lines + cursor.1 as u64;
            let advance = self.graphics.handle_apc(
                bytes,
                cursor,
                absolute,
                self.cell_px,
                self.alt_active,
            );
            if let Some((cols, rows, true)) = advance {
                let cols_n = self.cols.max(1) as u64;
                let rows_n = self.rows.max(1) as u64;
                let eff_cols = (cols as u64).min(cols_n);
                let eff_rows = (rows.max(1) as u64).min(rows_n);
                let total = cursor.0 as u64 + eff_cols;
                let mut y = cursor.1 as u64 + (eff_rows - 1) + total / cols_n;
                let x = (total % cols_n) as usize;
                let overflow = y.saturating_sub(rows_n - 1).min(rows_n);
                if overflow > 0 {
                    self.scroll_up(overflow as usize);
                    y = y.saturating_sub(overflow).min(rows_n - 1);
                }
                self.set_cursor(x, y as usize);
            }
            self.dirty = true;
        }
    }

    pub(crate) fn dcs_dispatch(&mut self, bytes: &[u8]) {
        if let Some(arg) = bytes
            .strip_prefix(b"=")
            .and_then(|rest| rest.strip_suffix(b"s"))
        {
            match arg {
                b"1" => {
                    self.synchronized_output = true;
                    return;
                }
                b"0" => {
                    self.synchronized_output = false;
                    self.dirty = true;
                    self.dirty_rows.fill(true);
                    return;
                }
                _ => {}
            }
        }
        if let Some(query) = bytes.strip_prefix(b"$q") {
            // DECRQSS: report the current setting of a control function.
            match query {
                b"m" => {
                    let sgr = sgr_report(&self.active_screen().pen);
                    self.push_response(format!("\x1bP1$r{}m\x1b\\", sgr).as_bytes());
                }
                b"r" => {
                    let s = self.active_screen();
                    let top = s.scroll_top + 1;
                    let bottom = s.scroll_bottom.min(self.rows - 1) + 1;
                    self.push_response(format!("\x1bP1$r{};{}r\x1b\\", top, bottom).as_bytes());
                }
                b"s" => {
                    let (left, right) = self.horizontal_margins();
                    self.push_response(format!("\x1bP1$r{};{}s\x1b\\", left + 1, right).as_bytes());
                }
                b"\"q" => {
                    let prot = if self.active_screen().pen.attrs.protected {
                        1
                    } else {
                        0
                    };
                    self.push_response(format!("\x1bP1$r{}\"q\x1b\\", prot).as_bytes());
                }
                b"q" | b" q" => {
                    let style = match (self.cursor_shape, self.cursor_blink) {
                        (CursorShape::Block, true) => 1,
                        (CursorShape::Block, false) => 2,
                        (CursorShape::Underline, true) => 3,
                        (CursorShape::Underline, false) => 4,
                        (CursorShape::Bar, true) => 5,
                        (CursorShape::Bar, false) => 6,
                    };
                    self.push_response(format!("\x1bP1$r{} q\x1b\\", style).as_bytes());
                }
                _ => self.push_response(b"\x1bP0$r\x1b\\"),
            }
            return;
        }
        if let Some(query) = bytes.strip_prefix(b"+q") {
            // XTGETTCAP: names and values are hex encoded, one reply per name.
            for name_hex in query.split(|b| *b == b';').filter(|part| !part.is_empty()) {
                let Some(name) = decode_hex(name_hex) else {
                    self.push_response(b"\x1bP0+r\x1b\\");
                    continue;
                };
                let value = std::str::from_utf8(&name).ok().and_then(xtgettcap_value);
                match value {
                    Some(Some(value)) => {
                        self.push_response(b"\x1bP1+r");
                        self.push_response(&encode_hex(&name));
                        self.push_response(b"=");
                        self.push_response(&encode_hex(value.as_bytes()));
                        self.push_response(b"\x1b\\");
                    }
                    Some(None) => {
                        self.push_response(b"\x1bP1+r");
                        self.push_response(&encode_hex(&name));
                        self.push_response(b"\x1b\\");
                    }
                    None => {
                        self.push_response(b"\x1bP0+r");
                        self.push_response(&encode_hex(&name));
                        self.push_response(b"\x1b\\");
                    }
                }
            }
            return;
        }
        if let Some(q_pos) = bytes.iter().position(|&b| b == b'q') {
            let header = &bytes[..q_pos];
            let valid_header = header
                .iter()
                .all(|b| b.is_ascii_digit() || *b == b';');
            if valid_header {
                self.handle_sixel(bytes);
            }
        }
    }

    pub(crate) fn handle_sixel(&mut self, bytes: &[u8]) {
        let bg = self.default_bg;
        let Some(image) = decode_sixel(bytes, bg) else {
            return;
        };
        let cursor = self.cursor_position();
        let absolute = self.scrolled_lines + cursor.1 as u64;
        let Some(_) = self.graphics.insert_raw_placement(
            image.width,
            image.height,
            image.rgba,
            cursor,
            absolute,
            self.cell_px,
            self.alt_active,
        ) else {
            return;
        };
        let cw = self.cell_px.0.max(1) as usize;
        let ch = self.cell_px.1.max(1) as usize;
        let img_cols = (image.width as usize).div_ceil(cw).max(1);
        let img_rows = (image.height as usize).div_ceil(ch).max(1);
        if self.sixel_scrolling {
            let (cx, cy) = cursor;
            let y = (cy + img_rows - 1).min(self.rows - 1);
            let x = (cx + img_cols).min(self.cols - 1);
            self.set_cursor(x, y);
        } else {
            let mut y = cursor.1 + img_rows;
            if y >= self.rows {
                let overflow = y - (self.rows - 1);
                self.scroll_up(overflow);
                y = self.rows - 1;
            }
            self.set_cursor(0, y);
        }
        self.dirty = true;
        self.dirty_rows.fill(true);
    }
}

