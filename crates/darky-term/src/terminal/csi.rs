use super::*;

impl Terminal {
    pub(crate) fn csi_dispatch(
        &mut self,
        prefix: &[u8],
        raw_params: &[u8],
        intermediates: &[u8],
        final_byte: u8,
    ) {
        let params = parse_params(raw_params);
        let raw_first = |idx: usize| -> u16 {
            params
                .get(idx)
                .and_then(|group| group.first().copied())
                .unwrap_or(0)
        };
        let prefix_char = prefix.first().copied();

        if intermediates == b"!" && final_byte == b'p' {
            self.soft_reset();
            return;
        }
        if intermediates == b"$" && final_byte == b'p' {
            // DECRQM
            let mode = raw_first(0);
            let private = prefix_char == Some(b'?');
            let state = self.mode_state(private, mode);
            let q = if private { "?" } else { "" };
            self.push_response(format!("\x1b[{q}{mode};{state}$y").as_bytes());
            return;
        }
        if let Some(&inter) = intermediates.first() {
            let mut handled = true;
            match inter {
                b'#' => {
                    if params.is_empty() {
                        match final_byte {
                            b'{' => {
                                if self.sgr_stack.len() < 16 {
                                    self.sgr_stack.push(self.active_screen().pen);
                                }
                            }
                            b'}' => {
                                if let Some(pen) = self.sgr_stack.pop() {
                                    self.active_screen_mut().pen = pen;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                b'"' => {
                    if final_byte == b'q' {
                        // DECSCA: 1 protects cells from DECSED/DECSEL; 0/2 clear.
                        let ps = raw_first(0);
                        self.active_screen_mut().pen.attrs.protected = ps == 1;
                    }
                }
                b'$' => self.csi_dollar(&params, final_byte),
                b'\'' => self.csi_apostrophe(&params, final_byte),
                b'*' => {
                    if final_byte == b'y' {
                        self.decrqcra(&params);
                    }
                }
                b'!' => {}
                b' ' => handled = false,
                _ => handled = false,
            }
            if handled {
                return;
            }
        }

        match prefix_char {
            Some(b'?') => self.csi_private(&params, final_byte),
            Some(b'>') => self.csi_gt(&params, final_byte),
            Some(b'<') => self.csi_lt(&params, final_byte),
            Some(b'=') => self.csi_eq(&params, final_byte),
            Some(b'!') => {}
            _ => self.csi_standard(&params, intermediates, final_byte, &raw_first),
        }
    }

    pub(crate) fn csi_standard(
        &mut self,
        params: &[Vec<u16>],
        intermediates: &[u8],
        final_byte: u8,
        raw_first: &dyn Fn(usize) -> u16,
    ) {
        let _ = raw_first;
        let p = |idx: usize, default: u16| -> usize {
            params
                .get(idx)
                .and_then(|g| g.first().copied())
                .filter(|v| *v != 0)
                .unwrap_or(default) as usize
        };
        match final_byte {
            b'@' => {
                // ICH
                let count = p(0, 1);
                let (x, y) = self.cursor_position();
                let (left, right) = self.horizontal_margins();
                let pen = self.erase_pen();
                let screen = self.active_screen_mut();
                if let Some(line) = screen.lines.get_mut(y) {
                    let len = line.cells.len();
                    let right = right.min(len);
                    let left = left.min(right);
                    let limit = right.saturating_sub(count).max(left);
                    if x >= left && x < limit {
                        let shifted = line.cells[x..limit].to_vec();
                        line.cells[x + count..limit + count].clone_from_slice(&shifted);
                    }
                    let blank_start = x.max(left);
                    let blank_end = (x.saturating_add(count)).min(right);
                    if blank_start < blank_end {
                        for cell in &mut line.cells[blank_start..blank_end] {
                            *cell = Cell::blank(&pen);
                        }
                    }
                    normalize_wide(line, &pen);
                }
                self.mark_row(y);
            }
            b'A' => {
                let n = p(0, 1);
                self.move_cursor_rel(0, -(n as i32));
            }
            b'B' => {
                let n = p(0, 1);
                self.move_cursor_rel(0, n as i32);
            }
            b'C' => {
                let n = p(0, 1);
                self.move_cursor_rel(n as i32, 0);
            }
            b'D' => {
                let n = p(0, 1);
                self.move_cursor_rel(-(n as i32), 0);
            }
            b'E' => {
                let n = p(0, 1);
                self.move_cursor_rel(0, n as i32);
                let left = self.horizontal_margins().0;
                self.active_screen_mut().cursor_x = left;
            }
            b'F' => {
                let n = p(0, 1);
                self.move_cursor_rel(0, -(n as i32));
                let left = self.horizontal_margins().0;
                self.active_screen_mut().cursor_x = left;
            }
            b'G' | b'`' => {
                let col = p(0, 1).saturating_sub(1);
                let y = self.active_screen().cursor_y;
                self.set_cursor(col, y);
            }
            b'H' | b'f' => {
                let row = p(0, 1).saturating_sub(1);
                let col = p(1, 1).saturating_sub(1);
                self.set_cursor(col, row);
            }
            b'I' => {
                self.tab_forward(p(0, 1));
            }
            b'J' => self.erase_display(p(0, 0) as u16),
            b'K' => self.erase_line(p(0, 0) as u16),
            b'L' => {
                // IL
                let count = p(0, 1);
                let y = self.active_screen().cursor_y;
                let top = self.active_screen().scroll_top;
                let bottom = self.active_screen().scroll_bottom.min(self.rows - 1);
                let (left, right) = self.horizontal_margins();
                let pen = self.erase_pen();
                let alt = self.alt_active;
                let scrolled = y >= top && y <= bottom;
                {
                    let screen = self.active_screen_mut();
                    if scrolled {
                        scroll_region_down(&mut screen.lines, y, bottom, count, &pen, left, right);
                    }
                }
                if alt && scrolled {
                    self.scroll_alt_placements(y, bottom, count, false);
                }
                self.active_screen_mut().cursor_x = left;
                self.active_screen_mut().wrap_next = false;
                let end = bottom.min(self.dirty_rows.len().saturating_sub(1));
                if y <= end {
                    self.mark_rows(y, end);
                }
                self.dirty = true;
            }
            b'M' => {
                // DL
                let count = p(0, 1);
                let y = self.active_screen().cursor_y;
                let top = self.active_screen().scroll_top;
                let bottom = self.active_screen().scroll_bottom.min(self.rows - 1);
                let (left, right) = self.horizontal_margins();
                let pen = self.erase_pen();
                let alt = self.alt_active;
                let scrolled = y >= top && y <= bottom;
                {
                    let screen = self.active_screen_mut();
                    if scrolled {
                        scroll_region_up(&mut screen.lines, y, bottom, count, &pen, left, right);
                    }
                }
                if alt && scrolled {
                    self.scroll_alt_placements(y, bottom, count, true);
                }
                self.active_screen_mut().cursor_x = left;
                self.active_screen_mut().wrap_next = false;
                let end = bottom.min(self.dirty_rows.len().saturating_sub(1));
                if y <= end {
                    self.mark_rows(y, end);
                }
                self.dirty = true;
            }
            b'P' => {
                // DCH
                let count = p(0, 1);
                let (x, y) = self.cursor_position();
                let (left, right) = self.horizontal_margins();
                let pen = self.erase_pen();
                let screen = self.active_screen_mut();
                if let Some(line) = screen.lines.get_mut(y) {
                    let len = line.cells.len();
                    let right = right.min(len);
                    let start = x.max(left.min(right));
                    for i in start..right {
                        line.cells[i] = if i + count < right {
                            line.cells[i + count].clone()
                        } else {
                            Cell::blank(&pen)
                        };
                    }
                    normalize_wide(line, &pen);
                }
                self.mark_row(y);
            }
            b'S' => {
                let n = p(0, 1);
                self.scroll_up(n);
            }
            b'T' => {
                let n = p(0, 1);
                self.scroll_down(n);
            }
            b'X' => {
                let count = p(0, 1);
                let (x, y) = self.cursor_position();
                let (_, right) = self.horizontal_margins();
                let end = (x + count).min(right);
                self.erase_cells(y, x, end);
            }
            b'Z' => self.tab_backward(p(0, 1)),
            b'a' => {
                let n = p(0, 1);
                self.move_cursor_rel(n as i32, 0);
            }
            b'b' => {
                // REP repeat last printed char
                let count = p(0, 1);
                if let Some(ch) = self.last_printed {
                    for _ in 0..count {
                        self.print_char(ch);
                    }
                }
            }
            b'c' => {
                if params.is_empty() {
                    self.push_response(b"\x1b[?62;c");
                } else {
                    let arg = params.first().and_then(|g| g.first()).copied().unwrap_or(0);
                    if arg == 0 {
                        self.push_response(b"\x1b[?62;c");
                    }
                }
            }
            b'd' => {
                let row = p(0, 1).saturating_sub(1);
                let x = self.active_screen().cursor_x;
                self.set_cursor(x, row);
            }
            b'e' => {
                let n = p(0, 1);
                self.move_cursor_rel(0, n as i32);
            }
            b'g' => {
                let mode = p(0, 0);
                match mode {
                    0 => {
                        let x = self.active_screen().cursor_x;
                        if x < self.tab_stops.len() {
                            self.tab_stops[x] = false;
                        }
                    }
                    3 => {
                        self.tab_stops.fill(false);
                    }
                    _ => {}
                }
            }
            b'h' => {
                let modes: Vec<u16> = params.iter().filter_map(|g| g.first().copied()).collect();
                for mode in modes {
                    self.set_ansi_mode(mode, true);
                }
            }
            b'l' => {
                let modes: Vec<u16> = params.iter().filter_map(|g| g.first().copied()).collect();
                for mode in modes {
                    self.set_ansi_mode(mode, false);
                }
            }
            b'm' => self.apply_sgr(params),
            b'n' => {
                let arg = p(0, 0);
                match arg {
                    5 => self.push_response(b"\x1b[0n"),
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
                        self.push_response(format!("\x1b[{};{}R", y + 1, x + 1).as_bytes());
                    }
                    _ => {}
                }
            }
            b'q' => {
                if !intermediates.is_empty() && intermediates != b" " {
                    return;
                }
                // DECSCUSR
                let style = p(0, 0);
                match style {
                    0 => {
                        self.cursor_shape = self.default_cursor_shape;
                        self.cursor_blink = true;
                    }
                    1 => {
                        self.cursor_shape = CursorShape::Block;
                        self.cursor_blink = true;
                    }
                    2 => {
                        self.cursor_shape = CursorShape::Block;
                        self.cursor_blink = false;
                    }
                    3 => {
                        self.cursor_shape = CursorShape::Underline;
                        self.cursor_blink = true;
                    }
                    4 => {
                        self.cursor_shape = CursorShape::Underline;
                        self.cursor_blink = false;
                    }
                    5 => {
                        self.cursor_shape = CursorShape::Bar;
                        self.cursor_blink = true;
                    }
                    6 => {
                        self.cursor_shape = CursorShape::Bar;
                        self.cursor_blink = false;
                    }
                    _ => {}
                }
            }
            b'r' => {
                // DECSTBM
                let top = p(0, 1).saturating_sub(1).min(self.rows - 1);
                let bottom = params
                    .get(1)
                    .and_then(|g| g.first().copied())
                    .filter(|v| *v != 0)
                    .map(|v| (v as usize).saturating_sub(1))
                    .unwrap_or(self.rows - 1)
                    .min(self.rows - 1);
                if top < bottom {
                    let left = self.horizontal_margins().0;
                    let s = self.active_screen_mut();
                    s.scroll_top = top;
                    s.scroll_bottom = bottom;
                    if s.origin_mode {
                        s.cursor_x = left;
                        s.cursor_y = top;
                    } else {
                        s.cursor_x = left;
                        s.cursor_y = 0;
                    }
                    s.wrap_next = false;
                }
            }
            b's' => {
                if intermediates.is_empty() && self.slrm_enabled && !params.is_empty() {
                    // DECSLRM: CSI Pl ; Pr s (1-based, inclusive).
                    let left =
                        params.first().and_then(|g| g.first()).copied().unwrap_or(0) as usize;
                    let right =
                        params.get(1).and_then(|g| g.first()).copied().unwrap_or(0) as usize;
                    let left = if left == 0 { 1 } else { left };
                    let right = if right == 0 {
                        self.cols
                    } else {
                        right.min(self.cols)
                    };
                    if left < right && right <= self.cols {
                        let left0 = left - 1;
                        let s = self.active_screen_mut();
                        s.left_margin = left0;
                        s.right_margin = right;
                        s.cursor_x = left0;
                        s.cursor_y = 0;
                        s.wrap_next = false;
                    }
                } else if params.is_empty() && intermediates.is_empty() {
                    self.save_cursor();
                }
            }
            b't' => {
                // Window manipulation and title stack (XTerm).
                let arg = p(0, 0);
                let ps = params
                    .get(1)
                    .and_then(|g| g.first().copied())
                    .unwrap_or(0);
                match arg {
                    10 => {
                        let op = match ps {
                            0 => Some(WindowOp::Fullscreen(false)),
                            1 => Some(WindowOp::Fullscreen(true)),
                            2 => Some(WindowOp::Toggle),
                            _ => None,
                        };
                        if let Some(op) = op {
                            if self.window_ops.len() < 16 {
                                self.window_ops.push(op);
                            }
                        }
                    }
                    11 => self.push_response(b"\x1b[1t"),
                    13 => self.push_response(b"\x1b[3;0;0t"),
                    14 => {
                        let (w, h) = self.screen_px;
                        self.push_response(format!("\x1b[4;{h};{w}t").as_bytes());
                    }
                    16 => {
                        let (w, h) = self.cell_px;
                        self.push_response(format!("\x1b[6;{h};{w}t").as_bytes());
                    }
                    18 => {
                        let rows = self.rows;
                        let cols = self.cols;
                        self.push_response(format!("\x1b[8;{rows};{cols}t").as_bytes());
                    }
                    19 => {
                        let rows = self.rows;
                        let cols = self.cols;
                        self.push_response(format!("\x1b[9;{rows};{cols}t").as_bytes());
                    }
                    // Title reporting (CSI 20/21 t) is disabled for security
                    // (matching Kitty/Alacritty/XTerm defaults): untrusted
                    // terminal output could otherwise inject shell commands.
                    20 | 21 => {}

                    22 => {
                        if ps <= 2 {
                            if self.title_stack.len() >= 32 {
                                self.title_stack.remove(0);
                                if !self.title_stack_kinds.is_empty() {
                                    self.title_stack_kinds.remove(0);
                                }
                            }
                            self.title_stack
                                .push((self.icon_title.clone(), self.title.clone()));
                            self.title_stack_kinds.push(ps as u8);
                        }
                    }
                    23 => {
                        if ps <= 2 {
                            if let Some((icon, title)) = self.title_stack.pop() {
                                let _ = self.title_stack_kinds.pop();
                                match ps {
                                    0 => {
                                        self.icon_title = icon;
                                        self.title = title;
                                    }
                                    1 => self.icon_title = icon,
                                    2 => self.title = title,
                                    _ => {}
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            b'u' if params.is_empty() && intermediates.is_empty() => {
                self.restore_cursor();
            }
            _ => {}
        }
    }

    pub(crate) fn csi_dollar(&mut self, params: &[Vec<u16>], final_byte: u8) {
        let val = |idx: usize| -> u16 {
            params
                .get(idx)
                .and_then(|g| g.first().copied())
                .unwrap_or(0)
        };
        match final_byte {
            b'v' => {
                // DECCRA: copy a source rectangle to a destination position.
                let get1 = |idx: usize| val(idx).max(1) as usize;
                let rows = self.rows;
                let cols = self.cols;
                let src_top = get1(0).saturating_sub(1).min(rows - 1);
                let src_left = get1(1).saturating_sub(1).min(cols - 1);
                let src_bottom = get1(2).saturating_sub(1).min(rows - 1);
                let src_right = get1(3).saturating_sub(1).min(cols - 1);
                if src_bottom < src_top || src_right < src_left {
                    return;
                }
                let snapshot: Vec<Vec<Cell>> = {
                    let s = self.active_screen();
                    (src_top..=src_bottom)
                        .map(|y| s.lines[y].cells[src_left..=src_right].to_vec())
                        .collect()
                };
                let dst_top = get1(5).saturating_sub(1).min(rows - 1);
                let dst_left = get1(6).saturating_sub(1).min(cols - 1);
                let pen = self.erase_pen();
                let mut changed = Vec::new();
                {
                    let s = self.active_screen_mut();
                    for (dr, row) in snapshot.iter().enumerate() {
                        let y = dst_top + dr;
                        if y >= rows {
                            break;
                        }
                        let line = &mut s.lines[y];
                        for (dc, cell) in row.iter().enumerate() {
                            let x = dst_left + dc;
                            if x >= cols {
                                break;
                            }
                            line.cells[x] = cell.clone();
                        }
                        normalize_wide(line, &pen);
                        changed.push(y);
                    }
                }
                for y in changed {
                    self.mark_row(y);
                }
            }
            b'x' => {
                // DECFRA: fill a rectangle with a character.
                let code = val(0);
                let ch = char::from_u32(code as u32)
                    .filter(|c| !c.is_control())
                    .unwrap_or(' ');
                let cols = self.cols;
                let rows = self.rows;
                let Some((x1, y1, x2, y2)) = param_rect(params, 1, cols, rows) else {
                    return;
                };
                let pen = self.active_screen().pen;
                let erase = self.erase_pen();
                let wide = ch.width().unwrap_or(1) >= 2;
                let mut changed = Vec::new();
                {
                    let s = self.active_screen_mut();
                    for y in y1..=y2 {
                        let line = &mut s.lines[y];
                        for cell in &mut line.cells[x1..=x2] {
                            *cell = Cell::blank(&pen);
                        }
                        let mut x = x1;
                        while x <= x2 {
                            let mut cell = Cell::from_pen(&pen);
                            cell.ch = ch;
                            if wide && x + 1 <= x2 && x + 1 < cols {
                                cell.width = 2;
                                line.cells[x] = cell;
                                let mut spacer = Cell::from_pen(&pen);
                                spacer.ch = ' ';
                                spacer.width = 0;
                                line.cells[x + 1] = spacer;
                                x += 2;
                            } else {
                                cell.width = 1;
                                line.cells[x] = cell;
                                x += 1;
                            }
                        }
                        normalize_wide(line, &erase);
                        changed.push(y);
                    }
                }
                for y in changed {
                    self.mark_row(y);
                }
            }
            b'z' | b'{' => {
                // DECERA / DECSERA: erase (optionally selective) a rectangle.
                let selective = final_byte == b'{';
                let cols = self.cols;
                let rows = self.rows;
                let Some((x1, y1, x2, y2)) = param_rect(params, 0, cols, rows) else {
                    return;
                };
                for y in y1..=y2 {
                    self.erase_cells_selective(y, x1, x2 + 1, selective);
                }
            }
            b'r' | b't' => {
                // DECCARA / DECRARA: change or toggle attributes in a rectangle.
                let toggle = final_byte == b't';
                let cols = self.cols;
                let rows = self.rows;
                let Some((x1, y1, x2, y2)) = param_rect(params, 0, cols, rows) else {
                    return;
                };
                let ops: Vec<(u16, u16)> = params
                    .iter()
                    .skip(4)
                    .map(|g| (g.first().copied().unwrap_or(0), g.get(1).copied().unwrap_or(0)))
                    .collect();
                if ops.is_empty() {
                    return;
                }
                let mut changed = Vec::new();
                {
                    let s = self.active_screen_mut();
                    for y in y1..=y2 {
                        let line = &mut s.lines[y];
                        for cell in &mut line.cells[x1..=x2] {
                            for &(code, sub) in &ops {
                                apply_dec_attr(&mut cell.attrs, code, sub, toggle);
                            }
                        }
                        changed.push(y);
                    }
                }
                for y in changed {
                    self.mark_row(y);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn csi_apostrophe(&mut self, params: &[Vec<u16>], final_byte: u8) {
        if final_byte != b'}' && final_byte != b'~' {
            return;
        }
        let count = params
            .first()
            .and_then(|g| g.first().copied())
            .filter(|v| *v != 0)
            .unwrap_or(1) as usize;
        let (left, right) = self.horizontal_margins();
        let (cursor_x, _) = self.cursor_position();
        let top = self.active_screen().scroll_top.min(self.rows - 1);
        let bottom = self
            .active_screen()
            .scroll_bottom
            .min(self.rows - 1)
            .max(top);
        let pen = self.erase_pen();
        {
            let s = self.active_screen_mut();
            for row in top..=bottom {
                let Some(line) = s.lines.get_mut(row) else {
                    continue;
                };
                let width = line.cells.len();
                let left = left.min(width);
                let right = right.min(width);
                if left >= right {
                    continue;
                }
                let x = cursor_x.clamp(left, right - 1);
                let available = right - x;
                let n = count.min(available);
                if n == 0 {
                    continue;
                }
                if final_byte == b'}' {
                    // DECIC: insert blank columns at the cursor.
                    let tail: Vec<Cell> = line.cells[x..right - n].to_vec();
                    for (i, cell) in tail.into_iter().enumerate() {
                        line.cells[x + n + i] = cell;
                    }
                    for cell in &mut line.cells[x..x + n] {
                        *cell = Cell::blank(&pen);
                    }
                } else {
                    // DECDC: delete columns at the cursor.
                    for i in x..right - n {
                        line.cells[i] = line.cells[i + n].clone();
                    }
                    for cell in &mut line.cells[right - n..right] {
                        *cell = Cell::blank(&pen);
                    }
                }
                normalize_wide(line, &pen);
            }
        }
        for row in top..=bottom {
            self.mark_row(row);
        }
    }

    pub(crate) fn decrqcra(&mut self, params: &[Vec<u16>]) {
        let pid = params
            .first()
            .and_then(|g| g.first().copied())
            .unwrap_or(0);
        let cols = self.cols;
        let rows = self.rows;
        let mut sum: u16 = 0;
        if let Some((x1, y1, x2, y2)) = param_rect(params, 2, cols, rows) {
            let s = self.active_screen();
            for y in y1..=y2 {
                for x in x1..=x2 {
                    sum = sum.wrapping_add(s.lines[y].cells[x].ch as u32 as u16);
                }
            }
        }
        self.push_response(format!("\x1bP{}!~{:04X}\x1b\\", pid, sum).as_bytes());
    }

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
            b'p' => {
                if first == 1 {
                    // DECRQM? ignore
                }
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

/// Parse `Pt;Pl;Pb;Pr` (1-based inclusive, zero/omitted = full extent).
pub(crate) fn param_rect(
    params: &[Vec<u16>],
    base: usize,
    cols: usize,
    rows: usize,
) -> Option<(usize, usize, usize, usize)> {
    if cols == 0 || rows == 0 {
        return None;
    }
    let raw = |idx: usize| -> usize {
        params
            .get(base + idx)
            .and_then(|g| g.first().copied())
            .unwrap_or(0) as usize
    };
    let top = raw(0).max(1).min(rows) - 1;
    let left = raw(1).max(1).min(cols) - 1;
    let bottom = if raw(2) == 0 {
        rows - 1
    } else {
        raw(2).min(rows) - 1
    };
    let right = if raw(3) == 0 {
        cols - 1
    } else {
        raw(3).min(cols) - 1
    };
    if bottom < top || right < left {
        return None;
    }
    Some((left, top, right, bottom))
}

pub(crate) fn apply_dec_attr(attrs: &mut crate::color::Attrs, code: u16, sub: u16, toggle: bool) {
    match code {
        0 if !toggle => {
            attrs.bold = false;
            attrs.dim = false;
            attrs.underline = UnderlineStyle::None;
            attrs.blink = false;
            attrs.reverse = false;
        }
        1 => attrs.bold = if toggle { !attrs.bold } else { true },
        4 => {
            let style = match sub {
                0 => UnderlineStyle::None,
                2 => UnderlineStyle::Double,
                3 => UnderlineStyle::Curly,
                4 => UnderlineStyle::Dotted,
                5 => UnderlineStyle::Dashed,
                _ => UnderlineStyle::Single,
            };
            if toggle {
                attrs.underline = if attrs.underline == UnderlineStyle::None {
                    style
                } else {
                    UnderlineStyle::None
                };
            } else {
                attrs.underline = style;
            }
        }
        5 => attrs.blink = if toggle { !attrs.blink } else { true },
        7 => attrs.reverse = if toggle { !attrs.reverse } else { true },
        21 if !toggle => attrs.underline = UnderlineStyle::Double,
        22 if !toggle => {
            attrs.bold = false;
            attrs.dim = false;
        }
        24 if !toggle => attrs.underline = UnderlineStyle::None,
        25 if !toggle => attrs.blink = false,
        27 if !toggle => attrs.reverse = false,
        _ => {}
    }
}

pub(crate) fn push_sgr_color(parts: &mut Vec<String>, color: Color, fg_base: u16, ext: u16) {
    match color {
        Color::Default => {}
        Color::Indexed(n) if ext != 58 && n < 8 => {
            parts.push((fg_base + n as u16).to_string())
        }
        Color::Indexed(n) if ext != 58 && n < 16 => {
            parts.push((fg_base + 52 + (n - 8) as u16).to_string())
        }
        Color::Indexed(n) => {
            parts.push(ext.to_string());
            parts.push("5".to_string());
            parts.push(n.to_string());
        }
        Color::Rgb(r, g, b) => {
            parts.push(ext.to_string());
            parts.push("2".to_string());
            parts.push(r.to_string());
            parts.push(g.to_string());
            parts.push(b.to_string());
        }
    }
}

pub(crate) fn sgr_report(pen: &Pen) -> String {
    let mut parts: Vec<String> = vec!["0".to_string()];
    let a = &pen.attrs;
    if a.bold {
        parts.push("1".into());
    }
    if a.dim {
        parts.push("2".into());
    }
    if a.italic {
        parts.push("3".into());
    }
    match a.underline {
        UnderlineStyle::None => {}
        UnderlineStyle::Single => parts.push("4".into()),
        UnderlineStyle::Double => parts.push("21".into()),
        UnderlineStyle::Curly => parts.push("4:3".into()),
        UnderlineStyle::Dotted => parts.push("4:4".into()),
        UnderlineStyle::Dashed => parts.push("4:5".into()),
    }
    if a.blink {
        parts.push("5".into());
    }
    if a.reverse {
        parts.push("7".into());
    }
    if a.hidden {
        parts.push("8".into());
    }
    if a.strike {
        parts.push("9".into());
    }
    if a.overline {
        parts.push("53".into());
    }
    push_sgr_color(&mut parts, pen.fg, 30, 38);
    push_sgr_color(&mut parts, pen.bg, 40, 48);
    if pen.underline_color != Color::Default {
        push_sgr_color(&mut parts, pen.underline_color, 30, 58);
    }
    parts.join(";")
}

pub(crate) fn parse_params(raw: &[u8]) -> Vec<Vec<u16>> {
    if raw.is_empty() {
        return Vec::new();
    }
    let s = String::from_utf8_lossy(raw);
    let mut out = Vec::new();
    for group in s.split(';') {
        let mut vals = Vec::new();
        for part in group.split(':') {
            let v = if part.is_empty() {
                0
            } else {
                part.parse::<u32>().unwrap_or(0).min(u16::MAX as u32) as u16
            };
            vals.push(v);
        }
        out.push(vals);
    }
    out
}

pub(crate) fn parse_extended_color(groups: &[Vec<u16>], index: usize, _fg: bool) -> Option<(Color, usize)> {
    let group = groups.get(index)?;
    let mode = group.get(1).copied();
    if let Some(mode) = mode {
        match mode {
            2 => {
                if group.len() >= 6 {
                    return Some((
                        Color::Rgb(group[3] as u8, group[4] as u8, group[5] as u8),
                        0,
                    ));
                }
                if group.len() >= 5 {
                    return Some((
                        Color::Rgb(group[2] as u8, group[3] as u8, group[4] as u8),
                        0,
                    ));
                }
            }
            5 => {
                if let Some(v) = group.get(2) {
                    return Some((Color::Indexed(*v as u8), 0));
                }
            }
            _ => {}
        }
    }
    // Semicolon form: 38;5;n or 38;2;r;g;b
    let mode = groups.get(index + 1)?.first().copied()?;
    match mode {
        5 => {
            let idx = groups.get(index + 2)?.first().copied()? as u8;
            Some((Color::Indexed(idx), 2))
        }
        2 => {
            let r = groups.get(index + 2)?.first().copied()? as u8;
            let g = groups.get(index + 3)?.first().copied()? as u8;
            let b = groups.get(index + 4)?.first().copied()? as u8;
            Some((Color::Rgb(r, g, b), 4))
        }
        _ => None,
    }
}
