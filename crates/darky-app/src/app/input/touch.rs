use crate::*;

impl App {
    #[cfg(target_os = "android")]
    pub(crate) fn cancel_touch_gesture(&mut self) {
        if let Some(touch) = self.touch.take() {
            if touch.mouse_sent {
                if let Some((col, row)) = self.mouse_report_point(touch.last.0, touch.last.1, true)
                {
                    self.send_mouse_report(0, MouseReport::Release, col, row);
                }
                self.mouse_button_down = None;
            }
        }
        self.touches.clear();
        self.pinch = None;
        self.keybar_repeat = None;
        self.ui.hover = None;
    }

    /// Track a newly pressed finger for pinching and parallel touches.
    pub(super) fn touch_contact_press(&mut self, finger: FingerId, x: f32, y: f32) {
        if let Some(contact) = self.touches.iter_mut().find(|c| c.finger == finger) {
            contact.pos = (x, y);
            contact.start = (x, y);
        } else {
            self.touches.push(TouchContact {
                finger,
                pos: (x, y),
                start: (x, y),
            });
        }
    }

    pub(super) fn touch_contact_move(&mut self, finger: FingerId, x: f32, y: f32) {
        if let Some(contact) = self.touches.iter_mut().find(|c| c.finger == finger) {
            contact.pos = (x, y);
        }
    }

    pub(super) fn touch_contact_release(&mut self, finger: FingerId) {
        self.touches.retain(|c| c.finger != finger);
        if self.touches.len() < 2 {
            self.pinch = None;
        }
    }

    /// Pinch zoom is only allowed on the terminal viewport itself; touches
    /// that begin on the keybar, settings, dropdown or an overlay must remain
    /// ordinary multi-touch controls.
    pub(super) fn touch_allows_pinch(&self, touch: &TouchGesture) -> bool {
        !touch.keybar
            && !touch.panel
            && !touch.dropdown
            && !self.ui.settings_open
            && !self.ui.hosts_open
            && !self.ui.tab_list_open
            && !self.palette_open
            && self.list_mode.is_none()
            && self.pending_paste.is_none()
            && self.pending_clipboard_read.is_none()
            && self.pending_zmodem.is_none()
            && !self.has_rdp_modal()
            && !self.storage_prompt_blocking()
    }

    pub(super) fn pinch_second_finger_in_terminal(&self) -> bool {
        self.touches
            .iter()
            .skip(1)
            .all(|contact| self.pointer_in_terminal(contact.start.0, contact.start.1))
    }

    pub(super) fn touch_on_display(&self, touch: &TouchGesture) -> bool {
        self.display_active()
            && !self.ui.hosts_open
            && !touch.keybar
            && !touch.panel
            && !touch.dropdown
            && self.display_contains_point(touch.start.0, touch.start.1)
    }

    /// Update two-finger pinch zoom from the first two active contacts.
    pub(super) fn update_pinch(&mut self) {
        if self.touches.len() < 2 {
            self.pinch = None;
            return;
        }
        let allowed = self
            .touch
            .as_ref()
            .is_some_and(|touch| self.touch_allows_pinch(touch))
            && self.pinch_second_finger_in_terminal();
        if !allowed {
            self.pinch = None;
            return;
        }
        let a = self.touches[0].pos;
        let b = self.touches[1].pos;
        let dist = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
        if dist < 1.0 {
            return;
        }
        let state = match self.pinch {
            Some(state) => state,
            None => {
                self.pinch = Some(PinchState {
                    start_distance: dist,
                    start_font: self.config.font_size,
                    applied_font: self.config.font_size,
                    start_viewport: None,
                    last_mid: ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5),
                });
                return;
            }
        };
        if state.start_distance <= 0.0 {
            return;
        }
        let target = (state.start_font * (dist / state.start_distance))
            .round()
            .clamp(10.0, 22.0);
        if (target - state.applied_font).abs() >= 1.0 {
            self.pinch = Some(PinchState {
                applied_font: target,
                ..state
            });
            self.set_font_size(target);
        }
    }

    /// Handle a finger touching the terminal viewport. Returns `true` when the
    /// touch was consumed as a terminal gesture; widget hits fall through to
    /// the regular click handler.
    pub(crate) fn handle_touch_button(
        &mut self,
        state: ElementState,
        finger_id: FingerId,
        x: f32,
        y: f32,
        event_loop: &dyn ActiveEventLoop,
    ) -> bool {
        if self.pending_paste.is_some()
            || self.pending_clipboard_read.is_some()
            || self.pending_zmodem.is_some()
            || self.has_rdp_modal()
            || self.storage_prompt_blocking()
            || self.hints_open
        {
            return false;
        }
        match state {
            ElementState::Pressed => {
                // A second finger turns the active gesture into a pinch and
                // cancels any pending single-finger tap, drag or key repeat.
                if self
                    .touch
                    .as_ref()
                    .is_some_and(|touch| touch.finger != finger_id)
                {
                    let display_second = self
                        .touch
                        .as_ref()
                        .is_some_and(|touch| self.touch_on_display(touch))
                        && self.display_contains_point(x, y);
                    let pinch_ok = self
                        .touch
                        .as_ref()
                        .is_some_and(|touch| self.touch_allows_pinch(touch))
                        && self.pointer_in_terminal(x, y);
                    self.touch_contact_press(finger_id, x, y);
                    if let Some(touch) = self.touch.as_mut() {
                        touch.moved = true;
                    }
                    self.keybar_repeat = None;
                    if display_second {
                        self.display_input_touch_second_press(x, y);
                        let trackpad = self
                            .tabs
                            .get(self.active)
                            .is_some_and(|tab| tab.display.trackpad);
                        if trackpad {
                            self.pinch = None;
                        } else {
                            self.update_display_pinch();
                        }
                    } else if pinch_ok {
                        self.update_pinch();
                    } else {
                        self.pinch = None;
                    }
                    self.request_redraw();
                    return true;
                }
                if self
                    .touch
                    .as_ref()
                    .is_some_and(|touch| touch.finger == finger_id)
                {
                    return true;
                }
                // Bottom-dock taps stay live even while settings or an
                // overlay is open; let the pointer handler activate them.
                if self
                    .ui
                    .hit_at(x, y)
                    .is_some_and(|hit| matches!(hit.action, HitAction::Dock(_)))
                {
                    return false;
                }
                if self.ui.hosts_open
                    && !self.ui.hosts_panel_rect.is_some_and(|r| r.contains(x, y))
                    && !self.ui.android_help
                    && !self.ui.android_storage_prompt
                {
                    self.close_hosts();
                    return true;
                }
                // A tap outside the settings panel dismisses it without
                // activating the control underneath.
                if self.ui.settings_open
                    && !self.ui.panel_rect.is_some_and(|r| r.contains(x, y))
                    && !self.ui.android_help
                    && !self.ui.android_storage_prompt
                {
                    self.close_settings();
                    return true;
                }
                // Touch controls defer activation to release so a drag
                // anywhere on the settings panel scrolls it. Sliders are the
                // exception: they need immediate press-and-drag adjustment.
                let settings_panel =
                    self.ui.settings_open && self.ui.panel_rect.is_some_and(|r| r.contains(x, y));
                let hosts_panel =
                    self.ui.hosts_open && self.ui.hosts_panel_rect.is_some_and(|r| r.contains(x, y));
                if settings_panel || hosts_panel {
                    let dropdown_hit = (self.ui.theme_menu_open || self.ui.starship_menu_open)
                        && self
                            .ui
                            .dropdown_menu_rect
                            .is_some_and(|rect| rect.contains(x, y));
                    if dropdown_hit {
                        self.touch_contact_press(finger_id, x, y);
                        self.touch = Some(TouchGesture {
                            finger: finger_id,
                            start: (x, y),
                            last: (x, y),
                            started: Instant::now(),
                            moved: false,
                            long_press: false,
                            mode: TouchMode::Tap,
                            cell: None,
                            anchor: None,
                            initial_selection: None,
                            mouse_passthrough: false,
                            mouse_sent: false,
                            panel: true,
                            dropdown: true,
                            keybar: false,
                            keybar_swiped: false,
                            scroll_accum: 0.0,
                        });
                        return true;
                    }
                    let slider_hit = self
                        .ui
                        .hit_at(x, y)
                        .is_some_and(|hit| matches!(hit.action, HitAction::Slider(_)));
                    if !slider_hit {
                        self.touch_contact_press(finger_id, x, y);
                        self.touch = Some(TouchGesture {
                            finger: finger_id,
                            start: (x, y),
                            last: (x, y),
                            started: Instant::now(),
                            moved: false,
                            long_press: false,
                            mode: TouchMode::Tap,
                            cell: None,
                            anchor: None,
                            initial_selection: None,
                            mouse_passthrough: false,
                            mouse_sent: false,
                            panel: true,
                            dropdown: false,
                            keybar: false,
                            keybar_swiped: false,
                            scroll_accum: 0.0,
                        });
                        return true;
                    }
                }
                if self.ui.keybar_rect.is_some_and(|rect| rect.contains(x, y)) {
                    let keybar_hit = self
                        .ui
                        .hit_at(x, y)
                        .is_some_and(|hit| matches!(hit.action, HitAction::MobileKey(_)));
                    if keybar_hit || self.ui.hit_at(x, y).is_none() {
                        self.touch_contact_press(finger_id, x, y);
                        self.touch = Some(TouchGesture {
                            finger: finger_id,
                            start: (x, y),
                            last: (x, y),
                            started: Instant::now(),
                            moved: false,
                            long_press: false,
                            mode: TouchMode::Tap,
                            cell: None,
                            anchor: None,
                            initial_selection: None,
                            mouse_passthrough: false,
                            mouse_sent: false,
                            panel: false,
                            dropdown: false,
                            keybar: true,
                            keybar_swiped: false,
                            scroll_accum: 0.0,
                        });
                        return true;
                    }
                }
                if self.overlay_touch_active() {
                    self.touch_contact_press(finger_id, x, y);
                    self.touch = Some(TouchGesture {
                        finger: finger_id,
                        start: (x, y),
                        last: (x, y),
                        started: Instant::now(),
                        moved: false,
                        long_press: false,
                        mode: TouchMode::Tap,
                        cell: None,
                        anchor: None,
                        initial_selection: None,
                        mouse_passthrough: false,
                        mouse_sent: false,
                        panel: true,
                        dropdown: false,
                        keybar: false,
                        keybar_swiped: false,
                        scroll_accum: 0.0,
                    });
                    return true;
                }
                if self.ui.hit_at(x, y).is_some()
                    || self.ui.topbar_rect.is_some_and(|r| r.contains(x, y))
                    || self.ui.panel_rect.is_some_and(|r| r.contains(x, y))
                {
                    return false;
                }
                if self.display_active()
                    && !self.ui.settings_open
                    && !self.ui.hosts_open
                    && self.display_contains_point(x, y)
                {
                    self.ui.theme_menu_open = false;
                    self.ui.starship_menu_open = false;
                    self.touch_contact_press(finger_id, x, y);
                    self.touch = Some(TouchGesture {
                        finger: finger_id,
                        start: (x, y),
                        last: (x, y),
                        started: Instant::now(),
                        moved: false,
                        long_press: false,
                        mode: TouchMode::Tap,
                        cell: None,
                        anchor: None,
                        initial_selection: None,
                        mouse_passthrough: false,
                        mouse_sent: false,
                        panel: false,
                        dropdown: false,
                        keybar: false,
                        keybar_swiped: false,
                        scroll_accum: 0.0,
                    });
                    self.display_input_touch_press(finger_id, 0, x, y);
                    self.request_redraw();
                    return true;
                }
                if !self.pointer_in_terminal(x, y) {
                    return false;
                }
                self.ui.theme_menu_open = false;
                self.ui.starship_menu_open = false;
                if self.focus_pane_at(x, y) {
                    // The pane grid updates on the next frame; consume this tap
                    // as the focus tap so it cannot select in the old pane.
                    return true;
                }
                let mouse_mode = self
                    .tabs
                    .get(self.active)
                    .map(|tab| tab.terminal.mouse_mode);
                let mouse_passthrough = mouse_mode.is_some_and(|mode| mode != MouseMode::Off)
                    && !self.modifiers.shift_key();
                let cell = self.grid_cell(x, y);
                let anchor = cell.and_then(|(row, col)| {
                    self.tabs
                        .get(self.active)
                        .map(|tab| (tab.terminal.absolute_row(row), col))
                });
                self.touch_contact_press(finger_id, x, y);
                self.touch = Some(TouchGesture {
                    finger: finger_id,
                    start: (x, y),
                    last: (x, y),
                    started: Instant::now(),
                    moved: false,
                    long_press: false,
                    mode: TouchMode::Tap,
                    cell,
                    anchor,
                    initial_selection: None,
                    mouse_passthrough,
                    mouse_sent: false,
                    panel: false,
                    dropdown: false,
                    keybar: false,
                    keybar_swiped: false,
                    scroll_accum: 0.0,
                });
                true
            }
            ElementState::Released => {
                self.touch_contact_release(finger_id);
                if self
                    .touch
                    .as_ref()
                    .is_some_and(|touch| touch.finger != finger_id)
                {
                    let display_gesture = self
                        .touch
                        .as_ref()
                        .is_some_and(|touch| self.touch_on_display(touch));
                    if display_gesture {
                        self.display_input_touch_release(finger_id, x, y, false);
                    }
                    // Secondary pinch finger lifted; keep the primary gesture
                    // alive but stop it from firing a stray tap on release.
                    if let Some(touch) = self.touch.as_mut() {
                        touch.moved = true;
                    }
                    self.request_redraw();
                    return true;
                }
                self.keybar_repeat = None;
                let Some(touch) = self.touch.take() else {
                    return false;
                };
                if touch.finger != finger_id {
                    self.touch = Some(touch);
                    return false;
                }
                let now = Instant::now();
                let display_gesture = self.touch_on_display(&touch);
                if touch.keybar {
                    if !touch.moved && !touch.long_press {
                        if let Some(hit) = self.ui.hit_at(touch.start.0, touch.start.1).cloned() {
                            if let HitAction::MobileKey(key) = hit.action {
                                self.handle_mobile_key(key, event_loop);
                            }
                        }
                    }
                    self.request_redraw();
                    return true;
                }
                if display_gesture {
                    if !touch.moved && !touch.long_press && !self.ui.mobile_keyboard {
                        self.set_soft_keyboard(true);
                    }
                    self.display_input_touch_release(finger_id, x, y, true);
                    self.request_redraw();
                    return true;
                }
                if touch.panel {
                    if !touch.moved {
                        if self.overlay_touch_active() {
                            self.handle_overlay_touch_tap(touch.start.0, touch.start.1, event_loop);
                        } else if let Some(hit) =
                            self.ui.hit_at(touch.start.0, touch.start.1).cloned()
                        {
                            self.handle_hit(hit, touch.start.0, touch.start.1, event_loop);
                        }
                    }
                } else if touch.long_press {
                    // Long-press selection is already live; keep it visible so
                    // the handles and Copy toolbar can be used.
                } else if touch.mouse_sent {
                    if let Some((col, row)) = self.mouse_report_point(x, y, true) {
                        self.send_mouse_report(0, MouseReport::Release, col, row);
                        self.last_mouse_cell = Some((col, row));
                    }
                    self.mouse_button_down = None;
                } else if touch.mouse_passthrough && !touch.moved {
                    if !self.ui.mobile_keyboard {
                        self.set_soft_keyboard(true);
                    }
                    if let Some((col, row)) = self.mouse_report_point(x, y, true) {
                        self.send_mouse_report(0, MouseReport::Press, col, row);
                        self.send_mouse_report(0, MouseReport::Release, col, row);
                        self.last_input = now;
                        self.last_mouse_cell = Some((col, row));
                    }
                } else if !touch.moved {
                    self.handle_touch_tap(touch.cell, now);
                } else if touch.mode == TouchMode::Select {
                    let empty = self
                        .tabs
                        .get(self.active)
                        .is_some_and(|tab| tab.selection.is_some_and(|sel| sel.anchor == sel.head));
                    if empty {
                        if let Some(tab) = self.tabs.get_mut(self.active) {
                            tab.selection = None;
                        }
                    }
                }
                self.request_redraw();
                true
            }
        }
    }

    /// Turn a stationary press on the terminal into word selection. Runs from
    /// `about_to_wait` once the finger has been held for `TOUCH_LONG_PRESS`.
    pub(crate) fn trigger_touch_long_press(&mut self) {
        if self
            .touch
            .as_ref()
            .is_some_and(|touch| self.touch_on_display(touch))
        {
            if let Some(touch) = self.touch.as_mut() {
                touch.long_press = true;
            }
            return;
        }
        if self
            .touch
            .as_ref()
            .is_some_and(|touch| touch.keybar && !touch.moved && !touch.long_press)
        {
            let Some((sx, sy)) = self.touch.as_ref().map(|touch| touch.start) else {
                return;
            };
            let Some(hit) = self.ui.hit_at(sx, sy).cloned() else {
                return;
            };
            if let HitAction::MobileKey(key) = hit.action {
                if keybar_key_repeats(key) {
                    // Held cursor/editing keys begin repeating immediately
                    // after the long-press threshold; release stops the timer.
                    self.repeat_mobile_key(key);
                    self.keybar_repeat = Some((key, Instant::now() + KEYBAR_REPEAT_INTERVAL));
                    if let Some(touch) = self.touch.as_mut() {
                        touch.long_press = true;
                    }
                    self.request_redraw();
                    return;
                }
                if matches!(key, MobileKey::Ctrl | MobileKey::Alt | MobileKey::Shift)
                    && !self.ui.preedit.is_empty()
                {
                    self.flush_and_reset_ime_state();
                }
                match key {
                    MobileKey::Ctrl => {
                        self.ui.mobile_ctrl = true;
                        self.ui.mobile_ctrl_sticky = true;
                        self.last_ctrl_tap = None;
                    }
                    MobileKey::Alt => {
                        self.ui.mobile_alt = true;
                        self.ui.mobile_alt_sticky = true;
                        self.last_alt_tap = None;
                    }
                    MobileKey::Shift => {
                        self.ui.mobile_shift = true;
                        self.ui.mobile_shift_sticky = true;
                        self.last_shift_tap = None;
                    }
                    _ => return,
                }
                if let Some(touch) = self.touch.as_mut() {
                    touch.long_press = true;
                }
                self.request_redraw();
            }
            return;
        }
        let Some((row, col)) = self
            .touch
            .as_ref()
            .filter(|touch| !touch.panel && !touch.keybar && !touch.moved && !touch.long_press)
            .and_then(|touch| touch.cell)
        else {
            return;
        };
        let Some(mut selection) = self.tabs.get(self.active).and_then(|tab| {
            let word_chars = self.config.word_chars.as_str();
            word_selection_at_with(&tab.terminal, row, col, word_chars)
        }) else {
            return;
        };
        if self.selection_block {
            selection.mode = SelectionMode::Block;
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = Some(selection);
        }
        if let Some(touch) = self.touch.as_mut() {
            touch.long_press = true;
            touch.mode = TouchMode::Select;
            touch.anchor = Some(selection.anchor);
            touch.initial_selection = Some(selection);
        }
        self.last_input = Instant::now();
        self.request_redraw();
    }

    pub(crate) fn handle_touch_moved(&mut self, finger_id: FingerId, x: f32, y: f32) {
        self.touch_contact_move(finger_id, x, y);
        if self.touches.len() >= 2 {
            let display_gesture = self
                .touch
                .as_ref()
                .is_some_and(|touch| self.touch_on_display(touch));
            if display_gesture {
                let trackpad = self
                    .tabs
                    .get(self.active)
                    .is_some_and(|tab| tab.display.trackpad);
                if trackpad {
                    self.display_input_touch_move(finger_id, x, y);
                } else {
                    self.update_display_pinch();
                }
                self.request_redraw();
                return;
            }
            let pinch_ok = self
                .touch
                .as_ref()
                .is_some_and(|touch| self.touch_allows_pinch(touch))
                && self.pinch_second_finger_in_terminal();
            if pinch_ok {
                self.update_pinch();
            } else {
                self.pinch = None;
            }
            self.request_redraw();
            return;
        }
        let slop = 8.0 * self.ui_scale();
        let Some(mut touch) = self.touch.take() else {
            return;
        };
        if touch.finger != finger_id {
            self.touch = Some(touch);
            return;
        }
        let dx = x - touch.start.0;
        let dy = y - touch.start.1;
        if touch.keybar {
            if !touch.moved {
                if dx.abs() < slop && dy.abs() < slop {
                    self.touch = Some(touch);
                    return;
                }
                touch.moved = true;
            }
            let delta_x = x - touch.last.0;
            touch.last = (x, y);
            let pages = self.keybar.page_count();
            if pages > 1 {
                // Swipe left/right to move to the next/previous page; no
                // numbered page toggle is drawn on the bar.
                if !touch.keybar_swiped {
                    let threshold = slop * 2.0;
                    let delta = if dx <= -threshold {
                        1
                    } else if dx >= threshold {
                        -1
                    } else {
                        0
                    };
                    if delta != 0 {
                        self.ui.mobile_keybar_page =
                            keybar_swipe_page(self.ui.mobile_keybar_page, delta, pages);
                        self.ui.keybar_scroll = 0.0;
                        touch.keybar_swiped = true;
                        self.touch = Some(touch);
                        self.request_redraw();
                        return;
                    }
                }
                self.touch = Some(touch);
                return;
            }
            if self.ui.keybar_max_scroll > 0.0 {
                // Single page with wide configured rows: drag scrolls the row.
                let next = (self.ui.keybar_scroll - delta_x).clamp(0.0, self.ui.keybar_max_scroll);
                if (next - self.ui.keybar_scroll).abs() > 0.01 {
                    self.ui.keybar_scroll = next;
                    self.request_redraw();
                }
            }
            self.touch = Some(touch);
            return;
        }
        if self.touch_on_display(&touch) {
            if !touch.moved {
                if dx.abs() < slop && dy.abs() < slop {
                    self.touch = Some(touch);
                    return;
                }
                touch.moved = true;
            }
            if self.display_input_touch_move(finger_id, x, y) {
                touch.last = (x, y);
                self.touch = Some(touch);
                self.request_redraw();
            } else {
                self.touch = Some(touch);
            }
            return;
        }
        if !touch.moved {
            if dx.abs() < slop && dy.abs() < slop {
                self.touch = Some(touch);
                return;
            }
            touch.moved = true;
            touch.mode = if touch.long_press {
                TouchMode::Select
            } else if touch.panel {
                TouchMode::Scroll
            } else if touch.mouse_passthrough {
                TouchMode::Mouse
            } else if dy.abs() >= dx.abs() {
                TouchMode::Scroll
            } else {
                TouchMode::Select
            };
        }
        let delta_y = y - touch.last.1;
        touch.last = (x, y);
        let mode = touch.mode;
        let panel = touch.panel;
        match mode {
            TouchMode::Scroll => {
                if panel {
                    if delta_y != 0.0 {
                        if self.ui.hosts_open {
                            let next = settings_scroll_by_pixels(
                                self.ui.hosts_scroll,
                                delta_y,
                                self.ui.max_hosts_scroll,
                            );
                            if (next - self.ui.hosts_scroll).abs() > 0.001 {
                                self.ui.hosts_scroll = next;
                                self.request_redraw();
                            }
                        } else if touch.dropdown {
                            let row_h =
                                (crate::ui::DROPDOWN_ITEM_HEIGHT * self.ui_scale()).max(1.0);
                            touch.scroll_accum -= delta_y;
                            let rows = (touch.scroll_accum / row_h).trunc();
                            if rows != 0.0 {
                                touch.scroll_accum -= rows * row_h;
                                self.scroll_dropdown_by_rows(rows as isize);
                            }
                        } else if self.overlay_touch_active() {
                            let row_h = self.overlay_touch_row_height();
                            touch.scroll_accum -= delta_y;
                            let rows = (touch.scroll_accum / row_h).trunc();
                            if rows != 0.0 {
                                touch.scroll_accum -= rows * row_h;
                                self.scroll_overlay_by_rows(rows as isize);
                            }
                        } else {
                            let next = settings_scroll_by_pixels(
                                self.ui.settings_scroll,
                                delta_y,
                                self.ui.max_settings_scroll,
                            );
                            if (next - self.ui.settings_scroll).abs() > 0.001 {
                                self.ui.settings_scroll = next;
                                self.request_redraw();
                            }
                        }
                    }
                } else if delta_y != 0.0 {
                    self.handle_wheel(
                        MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, delta_y as f64)),
                        x,
                        y,
                    );
                }
            }
            TouchMode::Mouse => {
                if !touch.mouse_sent {
                    if let Some((col, row)) = self.mouse_report_point(x, y, true) {
                        self.send_mouse_report(0, MouseReport::Press, col, row);
                        self.mouse_button_down = Some(0);
                        self.last_mouse_cell = Some((col, row));
                        touch.mouse_sent = true;
                    }
                }
                if touch.mouse_sent {
                    if let Some((col, row)) = self.mouse_report_point(x, y, true) {
                        if self.last_mouse_cell != Some((col, row)) {
                            self.last_mouse_cell = Some((col, row));
                            self.send_mouse_report(0, MouseReport::Motion, col, row);
                        }
                    }
                }
            }
            TouchMode::Select => {
                let head = self.grid_cell_clamped(x, y).and_then(|(row, col)| {
                    self.tabs
                        .get(self.active)
                        .map(|tab| (tab.terminal.absolute_row(row), col))
                });
                if let Some(head) = head {
                    let next = touch_selection_update(touch.initial_selection, touch.anchor, head);
                    if let Some(mut selection) = next {
                        if self.selection_block {
                            selection.mode = SelectionMode::Block;
                        }
                        if let Some(tab) = self.tabs.get_mut(self.active) {
                            if tab.selection != Some(selection) {
                                tab.selection = Some(selection);
                                self.request_redraw();
                            }
                        }
                    }
                }
            }
            TouchMode::Tap => {}
        }
        self.touch = Some(touch);
    }
}
