use super::*;

impl Terminal {
    pub fn new(cols: usize, rows: usize, scrollback_limit: usize) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let pen = Pen::default();
        let palette = default_palette();
        let mut screen = Screen::new(cols, rows, &pen);
        screen.pen.hyperlink = None;
        Self {
            cols,
            rows,
            primary: screen.clone(),
            alt: Screen::new(cols, rows, &pen),
            alt_active: false,
            scrollback: Scrollback::new(scrollback_limit),
            scroll_offset: 0,
            scrolled_lines: 0,
            cell_px: (0, 0),
            screen_px: (0, 0),
            parser: Parser::default(),
            title: String::new(),
            cwd: None,
            hyperlinks: Default::default(),
            hyperlink_ids: Default::default(),
            next_hyperlink: 1,
            current_hyperlink: None,
            responses: Vec::new(),
            clipboard_requests: Vec::new(),
            mime_clipboard_requests: Vec::new(),
            mime_write: None,
            notification_events: Vec::new(),
            osc99_pending: Vec::new(),
            bell_pending: false,
            profile_changes: Vec::new(),
            dirty: true,
            dirty_rows: vec![true; rows],
            palette_generation: next_color_generation(),
            synchronized_output: false,
            auto_wrap: true,
            insert_mode: false,
            newline_mode: false,
            cursor_visible: true,
            cursor_blink: true,
            cursor_shape: CursorShape::Block,
            default_cursor_shape: CursorShape::Block,
            app_cursor_keys: false,
            app_keypad: false,
            bracketed_paste: false,
            focus_reporting: false,
            mouse_mode: MouseMode::Off,
            mouse_encoding: MouseEncoding::X10,
            mouse_click: false,
            mouse_drag: false,
            mouse_move: false,
            kitty_keyboard_primary: KittyKeyboardState::default(),
            kitty_keyboard_alt: KittyKeyboardState::default(),
            color_scheme_updates: false,
            modify_other_keys: 0,
            reverse_wraparound: false,
            alternate_scroll: true,
            backarrow_bs: false,
            meta_sends_escape: true,
            alt_sends_escape: true,
            sgr_pixel_mouse: false,
            saved_private_modes: std::collections::HashMap::new(),
            sgr_stack: Vec::new(),
            unicode_core: false,
            sixel_scrolling: false,
            icon_title: String::new(),
            title_stack: Vec::new(),
            title_stack_kinds: Vec::new(),
            selection_bg: None,
            selection_fg: None,
            color_stack: Vec::new(),
            window_ops: Vec::new(),
            graphics: KittyGraphics::new(),
            default_fg: DEFAULT_FG,
            default_bg: DEFAULT_BG,
            cursor_color: DEFAULT_CURSOR,
            base_palette: palette,
            palette,
            base_fg: DEFAULT_FG,
            base_bg: DEFAULT_BG,
            base_cursor: DEFAULT_CURSOR,
            tab_stops: (0..cols).map(|i| i % 8 == 0).collect(),
            last_printed: None,
            light_theme: false,
            prompt_markers: Vec::new(),
            shell_marks: Vec::new(),
            key_stack: Vec::new(),
            slrm_enabled: false,
            reverse_video: false,
            pointer_shape: PointerShape::Default,
        }
    }

    /// Append bytes to the reply queue, capping total buffered output so
    /// query floods from untrusted output cannot grow memory without bound.
    pub(super) fn push_response(&mut self, bytes: &[u8]) {
        const MAX_RESPONSES: usize = 64 * 1024;
        let remaining = MAX_RESPONSES.saturating_sub(self.responses.len());
        if remaining > 0 {
            let take = bytes.len().min(remaining);
            self.responses.extend_from_slice(&bytes[..take]);
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        let mut parser = std::mem::take(&mut self.parser);
        parser.advance(self, bytes);
        self.parser = parser;
        if !self.responses.is_empty() || !self.graphics.responses.is_empty() {
            self.dirty = true;
        }
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        if cols == self.cols && rows == self.rows {
            return;
        }
        let primary_pen = self.primary.pen;
        let alt_pen = self.alt.pen;
        let old_rows = self.rows;
        let old_scrolled = self.scrolled_lines;
        let cols_changed = cols != self.cols;
        if cols_changed {
            // Reflow the underlying primary screen even while an alt-screen
            // application (vim/htop/tmux) owns the display, otherwise its
            // wrapped shell lines are truncated on rotation.
            let outcome = reflow_primary(
                &mut self.scrollback,
                &mut self.primary,
                self.scrolled_lines,
                cols,
                rows,
                &primary_pen,
            );
            let new_oldest = outcome
                .scrolled_lines
                .saturating_sub(self.scrollback.len() as u64);
            self.scrolled_lines = outcome.scrolled_lines;
            self.prompt_markers = std::mem::take(&mut self.prompt_markers)
                .into_iter()
                .filter_map(|m| outcome.row_map.get(&m).copied())
                .filter(|&m| m >= new_oldest)
                .collect();
            self.shell_marks = std::mem::take(&mut self.shell_marks)
                .into_iter()
                .filter_map(|mut mark| {
                    outcome.row_map.get(&mark.abs_row).copied().map(|n| {
                        mark.abs_row = n;
                        mark
                    })
                })
                .filter(|mark| mark.abs_row >= new_oldest)
                .collect();
            let delta = self.scrolled_lines as i64 - old_scrolled as i64;
            let placements = std::mem::take(&mut self.graphics.placements);
            for mut placement in placements {
                if placement.alt_screen {
                    // Alt placements store their anchor relative to the
                    // absolute row base; keep them on the same alt row.
                    let shifted = placement.abs_row as i64 + delta;
                    placement.abs_row = shifted.max(0) as u64;
                    self.graphics.placements.push(placement);
                } else if let Some(&mapped) = outcome.row_map.get(&placement.abs_row) {
                    if mapped >= new_oldest {
                        placement.abs_row = mapped;
                        self.graphics.placements.push(placement);
                    }
                }
            }
        } else {
            // Row-only resizes adjust the hidden primary screen too, so
            // leaving the alt screen after a rotation does not lose shell
            // output.
            if rows < old_rows {
                let mut excess = old_rows - rows;
                // Blank lines below the cursor go first.
                while excess > 0
                    && self.primary.lines.len() > self.primary.cursor_y + 1
                    && self.primary.lines.last().is_some_and(line_is_blank)
                {
                    self.primary.lines.pop();
                    excess -= 1;
                }
                // The rest scrolls off the top into the scrollback.
                for _ in 0..excess {
                    if self.primary.lines.len() <= 1 {
                        break;
                    }
                    let line = self.primary.lines.remove(0);
                    self.scrollback.push(line);
                    self.scrolled_lines += 1;
                    self.primary.cursor_y = self.primary.cursor_y.saturating_sub(1);
                }
            } else if rows > old_rows {
                // Pull history back so the prompt stays at the bottom.
                for _ in 0..(rows - old_rows) {
                    let Some(mut line) = self.scrollback.lines.pop_back() else {
                        break;
                    };
                    line.resize(cols, &primary_pen);
                    self.primary.lines.insert(0, line);
                    self.primary.cursor_y += 1;
                    self.scrolled_lines = self.scrolled_lines.saturating_sub(1);
                }
            }
        }
        self.primary.resize(cols, rows, &primary_pen);
        self.alt.resize(cols, rows, &alt_pen);
        if !cols_changed {
            let delta = self.scrolled_lines as i64 - old_scrolled as i64;
            if delta != 0 {
                self.shift_alt_placements(delta);
            }
        }
        self.cols = cols;
        self.rows = rows;
        self.tab_stops = (0..cols).map(|i| i % 8 == 0).collect();
        self.dirty_rows = vec![true; rows];
        self.dirty = true;
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
    }

    pub fn lines(&self) -> &[Line] {
        &self.active_screen().lines
    }

    pub fn alt_active(&self) -> bool {
        self.alt_active
    }

    pub fn scrollback_len(&self) -> usize {
        self.scrollback.len()
    }

    /// Change the history limit live (`0` = unlimited up to the memory budget).
    pub fn set_scrollback_limit(&mut self, limit: usize) {
        self.scrollback.set_limit(limit);
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
    }

    /// All lines with their absolute numbering, oldest first.
    pub fn searchable_lines(&self) -> Vec<(u64, &Line)> {
        if self.alt_active {
            return self
                .alt
                .lines
                .iter()
                .enumerate()
                .map(|(i, line)| (self.scrolled_lines + i as u64, line))
                .collect();
        }
        let oldest = self
            .scrolled_lines
            .saturating_sub(self.scrollback.len() as u64);
        let mut out = Vec::with_capacity(self.scrollback.len() + self.primary.lines.len());
        for (i, line) in self.scrollback.lines.iter().enumerate() {
            out.push((oldest + i as u64, line));
        }
        for (i, line) in self.primary.lines.iter().enumerate() {
            out.push((self.scrolled_lines + i as u64, line));
        }
        out
    }

    /// Shell integration marks ordered by arrival/line.
    pub fn shell_marks(&self) -> &[ShellMark] {
        &self.shell_marks
    }

    /// Convert a viewport row (0 = top of the visible area) to an absolute
    /// history row based on `scrolled_lines` that survives scrollback trimming
    /// and new output.
    pub fn absolute_row(&self, view_row: usize) -> usize {
        let top = self
            .scrolled_lines
            .saturating_sub(self.scroll_offset as u64)
            .min(usize::MAX as u64) as usize;
        top.saturating_add(view_row)
    }

    /// Convert an absolute row back to a viewport row, if it is visible.
    pub fn viewport_row(&self, absolute: usize) -> Option<usize> {
        let top = self
            .scrolled_lines
            .saturating_sub(self.scroll_offset as u64);
        let absolute = absolute as u64;
        absolute
            .checked_sub(top)
            .filter(|row| *row < self.rows as u64)
            .map(|row| row as usize)
    }

    /// Look up a line directly by its absolute history row (scrollback +
    /// active screen), independent of the current scroll offset.
    pub fn absolute_line(&self, absolute: usize) -> Option<&Line> {
        let absolute = absolute as u64;
        if self.alt_active {
            let index = absolute.checked_sub(self.scrolled_lines)?;
            return self.alt.lines.get(index as usize);
        }
        let oldest = self
            .scrolled_lines
            .saturating_sub(self.scrollback.len() as u64);
        if absolute < oldest {
            return None;
        }
        if absolute < self.scrolled_lines {
            let index = absolute.checked_sub(oldest)? as usize;
            return self.scrollback.lines.get(index);
        }
        let index = absolute.checked_sub(self.scrolled_lines)? as usize;
        self.primary.lines.get(index)
    }

    /// Return a line from the combined scrollback + active screen. `row` is
    /// 0-based from the top of the visible viewport.
    pub fn view_line(&self, row: usize, offset: usize) -> Option<&Line> {
        self.view_line_with_generation(row, offset)
            .map(|(_, line)| line)
    }

    /// Like [`Self::view_line`], also returning the line's content generation
    /// so the renderer can reuse shaped text for unchanged rows.
    pub fn view_line_with_generation(&self, row: usize, offset: usize) -> Option<(u64, &Line)> {
        let line = if self.alt_active {
            self.alt.lines.get(row)?
        } else {
            let history = self.scrollback.len();
            let start = history.saturating_sub(offset);
            let index = start + row;
            if index < history {
                self.scrollback.lines.get(index)?
            } else {
                self.primary.lines.get(index - history)?
            }
        };
        Some((line.generation(), line))
    }

    pub fn max_scroll_offset(&self) -> usize {
        if self.alt_active {
            0
        } else {
            self.scrollback.len()
        }
    }

    pub fn cursor_position(&self) -> (usize, usize) {
        let s = self.active_screen();
        (s.cursor_x, s.cursor_y)
    }

    /// Whether the cursor is parked on the last column waiting for the next
    /// printed glyph to wrap to the following row.
    pub fn cursor_wrap_pending(&self) -> bool {
        self.active_screen().wrap_next
    }

    pub fn cursor(&self) -> (usize, usize) {
        self.cursor_position()
    }

    pub fn cursor_pen(&self) -> Pen {
        let mut p = self.active_screen().pen;
        p.hyperlink = None;
        p
    }

    pub fn active_pen(&self) -> Pen {
        self.active_screen().pen
    }

    pub fn screen_lines(&self) -> &[Line] {
        &self.active_screen().lines
    }

    pub fn is_alt_screen(&self) -> bool {
        self.alt_active
    }

    pub fn kitty_keyboard_flags(&self) -> u8 {
        self.kitty_keyboard().flags
    }

    pub(super) fn kitty_keyboard(&self) -> &KittyKeyboardState {
        if self.alt_active {
            &self.kitty_keyboard_alt
        } else {
            &self.kitty_keyboard_primary
        }
    }

    pub(super) fn kitty_keyboard_mut(&mut self) -> &mut KittyKeyboardState {
        if self.alt_active {
            &mut self.kitty_keyboard_alt
        } else {
            &mut self.kitty_keyboard_primary
        }
    }

    pub(super) fn update_mouse_mode(&mut self) {
        self.mouse_mode = if self.mouse_move {
            MouseMode::Move
        } else if self.mouse_drag {
            MouseMode::Drag
        } else if self.mouse_click {
            MouseMode::Click
        } else {
            MouseMode::Off
        };
    }

    pub fn take_responses(&mut self) -> Vec<u8> {
        let mut out = std::mem::take(&mut self.responses);
        for r in self.graphics.responses.drain(..) {
            out.extend_from_slice(&r);
        }
        out
    }

    pub fn take_clipboard_requests(&mut self) -> Vec<ClipboardRequest> {
        std::mem::take(&mut self.clipboard_requests)
    }

    pub fn take_mime_clipboard_requests(&mut self) -> Vec<MimeClipboardRequest> {
        std::mem::take(&mut self.mime_clipboard_requests)
    }

    pub fn take_notifications(&mut self) -> Vec<Notification> {
        std::mem::take(&mut self.notification_events)
            .into_iter()
            .map(|event| Notification {
                title: event.title,
                body: event.body,
            })
            .collect()
    }

    /// Drain notifications with the Kitty OSC 99 metadata the host needs.
    pub fn take_notification_events(&mut self) -> Vec<NotificationEvent> {
        std::mem::take(&mut self.notification_events)
    }

    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.bell_pending)
    }

    /// Drain Konsole OSC 50 profile/colour-change requests.
    pub fn take_profile_changes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.profile_changes)
    }

    pub fn take_window_ops(&mut self) -> Vec<WindowOp> {
        std::mem::take(&mut self.window_ops)
    }

    /// Current OSC 22 pointer shape requested by the application.
    pub fn pointer_shape(&self) -> PointerShape {
        self.pointer_shape
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
        self.dirty_rows.fill(false);
    }

    pub fn drain_input(&mut self) -> Vec<u8> {
        self.take_responses()
    }

    /// Install the app theme's base colours. User OSC overrides are preserved
    /// only when `reset_overrides` is false.
    pub fn set_theme_colors(
        &mut self,
        fg: Rgb,
        bg: Rgb,
        cursor: Rgb,
        palette16: [Rgb; 16],
        light: bool,
    ) {
        let changed = self.light_theme != light;
        self.base_fg = fg;
        self.base_bg = bg;
        self.base_cursor = cursor;
        self.light_theme = light;
        let (fg, bg) = if self.reverse_video {
            (bg, fg)
        } else {
            (fg, bg)
        };
        self.default_fg = fg;
        self.default_bg = bg;
        self.cursor_color = cursor;
        self.base_palette = default_palette();
        for (i, rgb) in palette16.into_iter().enumerate() {
            self.base_palette[i] = rgb;
        }
        self.palette = self.base_palette;
        self.touch_colors();
        if changed && self.color_scheme_updates {
            let code = if light { 2 } else { 1 };
            self.push_response(format!("\x1b[?997;{code}n").as_bytes());
        }
    }

    pub fn set_appearance(
        &mut self,
        fg: Rgb,
        bg: Rgb,
        cursor: Rgb,
        palette16: [Rgb; 16],
        light: bool,
    ) {
        self.set_theme_colors(fg, bg, cursor, palette16, light);
    }

    pub fn rgb_for(&self, color: Color) -> Rgb {
        match color {
            Color::Default => self.default_fg,
            Color::Indexed(i) => self.palette[i as usize],
            Color::Rgb(r, g, b) => [r, g, b],
        }
    }

    pub fn bg_rgb_for(&self, color: Color) -> Rgb {
        match color {
            Color::Default => self.default_bg,
            other => self.rgb_for(other),
        }
    }

    pub fn palette_color(&self, index: usize) -> Rgb {
        self.palette[index % 256]
    }

    pub fn theme_default_fg(&self) -> Rgb {
        self.default_fg
    }

    pub fn theme_default_bg(&self) -> Rgb {
        self.default_bg
    }

    pub fn theme_cursor(&self) -> Rgb {
        self.cursor_color
    }

    pub fn theme_light(&self) -> bool {
        self.light_theme
    }

    pub(super) fn active_screen(&self) -> &Screen {
        if self.alt_active {
            &self.alt
        } else {
            &self.primary
        }
    }

    pub(super) fn active_screen_mut(&mut self) -> &mut Screen {
        if self.alt_active {
            &mut self.alt
        } else {
            &mut self.primary
        }
    }

    pub fn palette_generation(&self) -> u64 {
        self.palette_generation
    }

    #[inline]
    pub(crate) fn touch_colors(&mut self) {
        self.palette_generation = next_color_generation();
    }

    pub(super) fn mark_row(&mut self, row: usize) {
        self.dirty = true;
        if row < self.dirty_rows.len() {
            self.dirty_rows[row] = true;
        }
        if let Some(line) = self.active_screen_mut().lines.get_mut(row) {
            line.touch();
        }
    }

    pub(crate) fn mark_rows(&mut self, start: usize, end: usize) {
        let end = end.min(self.dirty_rows.len().saturating_sub(1));
        if start > end {
            return;
        }
        self.dirty = true;
        for row in &mut self.dirty_rows[start..=end] {
            *row = true;
        }
        for line in &mut self.active_screen_mut().lines[start..=end] {
            line.touch();
        }
    }

    pub(crate) fn mark_all_rows(&mut self) {
        self.dirty = true;
        self.dirty_rows.fill(true);
        for line in &mut self.active_screen_mut().lines {
            line.touch();
        }
    }

    /// Mark every visible row dirty without invalidating shaped-text
    /// generations. Used when rows are relocated or only styled (scroll,
    /// alternate-screen switch, palette/reverse-video changes).
    pub(crate) fn mark_all_dirty(&mut self) {
        self.dirty = true;
        self.dirty_rows.fill(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row_text(term: &Terminal, row: usize) -> String {
        term.screen_lines()[row]
            .cells
            .iter()
            .map(|cell| cell.ch)
            .collect()
    }

    #[test]
    fn cursor_wrap_pending_defers_wrap_until_next_glyph() {
        let mut term = Terminal::new(4, 3, 10);
        term.feed(b"abcd");
        assert_eq!(term.cursor_position(), (3, 0));
        assert!(term.cursor_wrap_pending());
        assert!(!term.screen_lines()[0].wrapped);
        assert_eq!(row_text(&term, 0), "abcd");

        term.feed(b"e");
        assert_eq!(term.cursor_position(), (1, 1));
        assert!(!term.cursor_wrap_pending());
        assert!(term.screen_lines()[0].wrapped);
        assert_eq!(row_text(&term, 0), "abcd");
        assert_eq!(row_text(&term, 1), "e   ");
    }

    #[test]
    fn cursor_wrap_pending_clears_on_cursor_move_and_with_autowrap_off() {
        let mut moved = Terminal::new(4, 3, 10);
        moved.feed(b"abcd");
        assert!(moved.cursor_wrap_pending());
        moved.feed(b"\x1b[D");
        assert_eq!(moved.cursor_position(), (2, 0));
        assert!(!moved.cursor_wrap_pending());

        let mut nowrap = Terminal::new(4, 3, 10);
        nowrap.feed(b"\x1b[?7labcd");
        assert_eq!(nowrap.cursor_position(), (3, 0));
        assert!(!nowrap.cursor_wrap_pending());
        nowrap.feed(b"e");
        assert_eq!(nowrap.cursor_position(), (3, 0));
        assert_eq!(row_text(&nowrap, 0), "abce");
    }
}
