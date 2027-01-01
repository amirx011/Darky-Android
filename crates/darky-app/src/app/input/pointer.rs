use crate::*;

impl App {
    fn display_button_bit(button: MouseButton) -> u8 {
        match button {
            MouseButton::Left => 1 << 0,
            MouseButton::Right => 1 << 1,
            MouseButton::Middle => 1 << 2,
            MouseButton::Back => 1 << 3,
            MouseButton::Forward => 1 << 4,
            _ => 0,
        }
    }

    pub(crate) fn track_display_button(&mut self, button: MouseButton, pressed: bool) -> bool {
        let bit = Self::display_button_bit(button);
        if bit == 0 {
            return false;
        }
        if pressed {
            self.display_buttons_down |= bit;
            self.display_pointer_button(button, true);
            true
        } else {
            if self.display_buttons_down & bit == 0 {
                return false;
            }
            self.display_buttons_down &= !bit;
            self.display_pointer_button(button, false);
            true
        }
    }
    pub(crate) fn mouse_report_point(
        &self,
        x: f32,
        y: f32,
        clamped: bool,
    ) -> Option<(usize, usize)> {
        let grid = self.ui.grid?;
        if grid.cols == 0 || grid.rows == 0 {
            return None;
        }
        if !clamped && !grid.clip.contains(x, y) {
            return None;
        }
        let pixel = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.terminal.mouse_encoding == MouseEncoding::SgrPixel);
        if pixel {
            let max_x = ((grid.cols as f32 * grid.cell_w).ceil() as usize).saturating_sub(1);
            let max_y = ((grid.rows as f32 * grid.cell_h).ceil() as usize).saturating_sub(1);
            let px = ((x - grid.origin_x).max(0.0).floor() as usize).min(max_x);
            let py = ((y - grid.origin_y).max(0.0).floor() as usize).min(max_y);
            Some((px, py))
        } else {
            let visual_col = ((x - grid.origin_x) / grid.cell_w)
                .floor()
                .clamp(0.0, grid.cols.saturating_sub(1) as f32) as usize;
            let row = ((y - grid.origin_y) / grid.cell_h)
                .floor()
                .clamp(0.0, grid.rows.saturating_sub(1) as f32) as usize;
            let col = self.visual_to_logical_col(row, visual_col);
            Some((col, row))
        }
    }

    pub(crate) fn send_mouse_report(
        &mut self,
        button: u8,
        kind: MouseReport,
        col: usize,
        row: usize,
    ) {
        let bytes = {
            let Some(tab) = self.tabs.get(self.active) else {
                return;
            };
            encode_mouse(&tab.terminal, button, kind, col, row, self.modifiers)
        };
        if let Some(bytes) = bytes {
            self.send_active(&bytes);
            self.last_input = Instant::now();
        }
    }

    pub(crate) fn pointer_in_terminal(&self, x: f32, y: f32) -> bool {
        self.ui.term_rect.is_some_and(|rect| rect.contains(x, y))
            && self.ui.grid.is_some_and(|grid| grid.clip.contains(x, y))
    }

    pub(crate) fn resize_direction(&self, x: f32, y: f32) -> Option<ResizeDirection> {
        if cfg!(target_os = "android") {
            return None;
        }
        let window = self.window.as_ref()?;
        if window.is_maximized() {
            return None;
        }
        let size = window.surface_size();
        let (w, h) = (size.width as f32, size.height as f32);
        let e = 6.0 * window.scale_factor() as f32;
        let (l, r, t, b) = (x < e, x > w - e, y < e, y > h - e);
        Some(match (l, r, t, b) {
            (true, _, true, _) => ResizeDirection::NorthWest,
            (_, true, true, _) => ResizeDirection::NorthEast,
            (true, _, _, true) => ResizeDirection::SouthWest,
            (_, true, _, true) => ResizeDirection::SouthEast,
            (true, ..) => ResizeDirection::West,
            (_, true, ..) => ResizeDirection::East,
            (_, _, true, _) => ResizeDirection::North,
            (_, _, _, true) => ResizeDirection::South,
            _ => return None,
        })
    }

    pub(crate) fn handle_pointer_button(
        &mut self,
        state: ElementState,
        position: PhysicalPosition<f64>,
        source: ButtonSource,
        event_loop: &dyn ActiveEventLoop,
    ) {
        let x = position.x as f32;
        let y = position.y as f32;
        let now = Instant::now();
        let touch_finger = match source {
            ButtonSource::Touch { finger_id, .. } => Some(finger_id),
            // Synthetic touches from adb / instrumentation arrive with an
            // unknown tool type; Android never forwards real mice through
            // this event source, so treat it as a primary finger.
            #[cfg(target_os = "android")]
            ButtonSource::Unknown(_) => Some(FingerId::from_raw(0)),
            _ => None,
        };
        let button = source.mouse_button().or({
            #[cfg(target_os = "android")]
            if touch_finger.is_some() {
                Some(MouseButton::Left)
            } else {
                None
            }
            #[cfg(not(target_os = "android"))]
            None
        });

        if let Some(finger_id) = touch_finger {
            // Touch gestures do not hover: drop any desktop-style hover and
            // tooltip state so buttons do not stick after a finger drift.
            if self.ui.hover.take().is_some() {
                self.request_redraw();
            }
            if self.handle_touch_button(state, finger_id, x, y, event_loop) {
                return;
            }
        }

        match state {
            ElementState::Pressed => {
                if self.storage_prompt_blocking() {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        match hit.action {
                            HitAction::AndroidStorageGrant => self.request_android_storage_grant(),
                            HitAction::AndroidStorageContinue => self.decline_android_storage(),
                            _ => {}
                        }
                    }
                    return;
                }
                if self.has_rdp_modal() {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        match hit.action {
                            HitAction::RdpTofuAccept => self.confirm_rdp_tofu(),
                            HitAction::RdpTofuReject => self.reject_rdp_tofu(),
                            HitAction::RdpCredentialField(field) => {
                                self.focus_rdp_credential_field(field);
                                #[cfg(target_os = "android")]
                                if !self.ui.mobile_keyboard {
                                    self.set_soft_keyboard(true);
                                }
                            }
                            HitAction::RdpCredentialConnect => self.submit_rdp_credential(),
                            HitAction::RdpCredentialCancel => self.cancel_rdp_credential(),
                            _ => {}
                        }
                    }
                    return;
                }
                if self.pending_zmodem.is_some() {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        match hit.action {
                            HitAction::ZmodemConfirm => self.confirm_zmodem(),
                            HitAction::ZmodemCancel => self.cancel_zmodem(),
                            _ => {}
                        }
                    }
                    return;
                }
                if self.pending_clipboard_read.is_some() {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        match hit.action {
                            HitAction::ClipboardReadConfirm => self.confirm_clipboard_read(),
                            HitAction::ClipboardReadCancel => self.cancel_clipboard_read(),
                            _ => {}
                        }
                    }
                    return;
                }
                if self.pending_paste.is_some() {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        match hit.action {
                            HitAction::PasteConfirm => self.confirm_paste(),
                            HitAction::PasteCancel => self.cancel_paste(),
                            _ => {}
                        }
                    }
                    return;
                }
                // The Android bottom dock stays usable above transient
                // overlays and full-page settings.
                if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                    if matches!(hit.action, HitAction::Dock(_)) {
                        self.handle_hit(hit, x, y, event_loop);
                        return;
                    }
                }
                if self.palette_open {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        match hit.action {
                            HitAction::PaletteItem(_) | HitAction::PaletteClose => {
                                self.handle_hit(hit, x, y, event_loop);
                            }
                            HitAction::MobileKey(key) => {
                                self.handle_mobile_key(key, event_loop);
                            }
                            HitAction::Noop =>
                            {
                                #[cfg(target_os = "android")]
                                if !self.ui.mobile_keyboard {
                                    self.set_soft_keyboard(true);
                                }
                            }
                            _ => self.close_palette(),
                        }
                    } else {
                        self.close_palette();
                    }
                    return;
                }
                if self.ui.tab_list_open {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        match hit.action {
                            HitAction::TabListSelect(_)
                            | HitAction::TabListCloseTab(_)
                            | HitAction::TabListDismiss
                            | HitAction::TabListToggle
                            | HitAction::TabListScrollUp
                            | HitAction::TabListScrollDown => {
                                self.handle_hit(hit, x, y, event_loop);
                            }
                            HitAction::Noop => {}
                            HitAction::MobileKey(key) => {
                                self.handle_mobile_key(key, event_loop);
                            }
                            _ => {
                                self.ui.tab_list_open = false;
                                self.request_redraw();
                            }
                        }
                    } else {
                        self.ui.tab_list_open = false;
                        self.request_redraw();
                    }
                    return;
                }
                if self.hints_open {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        match hit.action {
                            HitAction::HintPick(_)
                            | HitAction::HintOpen(_)
                            | HitAction::HintCopy(_)
                            | HitAction::HintPaste(_)
                            | HitAction::HintClose
                            | HitAction::MobileKey(_) => {
                                self.handle_hit(hit, x, y, event_loop);
                            }
                            HitAction::Noop => {}
                            _ => self.close_hints(),
                        }
                    } else {
                        self.close_hints();
                    }
                    return;
                }
                if self.list_mode.is_some() {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        match hit.action {
                            HitAction::OverlayItem(_) | HitAction::OverlayClose => {
                                self.handle_hit(hit, x, y, event_loop);
                            }
                            HitAction::Noop =>
                            {
                                #[cfg(target_os = "android")]
                                if !self.ui.mobile_keyboard {
                                    self.set_soft_keyboard(true);
                                }
                            }
                            HitAction::MobileKey(key) => {
                                self.handle_mobile_key(key, event_loop);
                            }
                            _ => self.close_list(),
                        }
                    } else {
                        self.close_list();
                    }
                    return;
                }
                if self.ui.hosts_open {
                    if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                        if self.hosts_editor.is_some() {
                            match hit.action {
                                HitAction::HostsEditorField(_)
                                | HitAction::HostsEditorToggle(_)
                                | HitAction::HostsEditorSave
                                | HitAction::HostsEditorCancel
                                | HitAction::HostsEditorDelete
                                | HitAction::HostsClose => {
                                    self.handle_hit(hit, x, y, event_loop);
                                }
                                HitAction::Noop => {
                                    #[cfg(target_os = "android")]
                                    if !self.ui.mobile_keyboard {
                                        self.set_soft_keyboard(true);
                                    }
                                }
                                _ => self.hosts_cancel_editor(),
                            }
                        } else {
                            match hit.action {
                                HitAction::HostsClose
                                | HitAction::HostsTab(_)
                                | HitAction::HostsSearchFocus
                                | HitAction::HostsSearchClear
                                | HitAction::HostsAdd
                                | HitAction::HostsConnect(_)
                                | HitAction::HostsEdit(_)
                                | HitAction::HostsDelete(_) => {
                                    self.handle_hit(hit, x, y, event_loop);
                                }
                                HitAction::MobileKey(key) => {
                                    self.handle_mobile_key(key, event_loop);
                                }
                                HitAction::Noop => {
                                    #[cfg(target_os = "android")]
                                    if !self.ui.mobile_keyboard {
                                        self.set_soft_keyboard(true);
                                    }
                                }
                                _ => {
                                    if !self
                                        .ui
                                        .hosts_panel_rect
                                        .is_some_and(|r| r.contains(x, y))
                                    {
                                        self.close_hosts();
                                    }
                                }
                            }
                        }
                    } else if self
                        .ui
                        .hosts_panel_rect
                        .is_none_or(|r| !r.contains(x, y))
                    {
                        self.close_hosts();
                    } else if self.hosts_editor.is_some() {
                        self.hosts_cancel_editor();
                    }
                    return;
                }
                if self.ui.settings_open
                    && !self.ui.panel_rect.is_some_and(|r| r.contains(x, y))
                    && !self.ui.android_help
                    && !self.ui.android_storage_prompt
                {
                    self.close_settings();
                    return;
                }
                if button == Some(MouseButton::Left) {
                    if let Some(kind) = self.ui.hit_at(x, y).and_then(|hit| match &hit.action {
                        HitAction::SelectionHandle(_) => self.selection_handle_at(x, y),
                        _ => None,
                    }) {
                        self.selection_handle_drag = Some(kind);
                        return;
                    }
                }
                if button == Some(MouseButton::Left) {
                    if let Some(dir) = self.resize_direction(x, y) {
                        if let Some(window) = &self.window {
                            let _ = window.drag_resize_window(dir);
                        }
                        return;
                    }
                }
                if let Some(hit) = self.ui.hit_at(x, y).cloned() {
                    match (button, &hit.action) {
                        (Some(MouseButton::Left), _) => self.handle_hit(hit, x, y, event_loop),
                        (Some(MouseButton::Middle), HitAction::SelectTab(i)) => {
                            let i = *i;
                            self.close_group_at(i);
                            self.after_tab_closed(event_loop);
                        }
                        _ => {}
                    }
                    return;
                }
                self.ui.theme_menu_open = false;
                self.ui.starship_menu_open = false;
                if button == Some(MouseButton::Left)
                    && self.ui.topbar_rect.is_some_and(|rect| rect.contains(x, y))
                {
                    let double = self.last_topbar_click.is_some_and(|t| {
                        now.saturating_duration_since(t) < Duration::from_millis(400)
                    });
                    if double {
                        if let Some(window) = &self.window {
                            window.set_maximized(!window.is_maximized());
                        }
                        self.last_topbar_click = None;
                    } else {
                        self.last_topbar_click = Some(now);
                        if let Some(window) = &self.window {
                            let _ = window.drag_window();
                        }
                    }
                    return;
                }
                if button == Some(MouseButton::Left) {
                    if let Some(handle) = self.split_handle_at(x, y) {
                        self.split_drag = Some(SplitDrag {
                            path: handle.path,
                            axis: if handle.columns {
                                SplitAxis::Columns
                            } else {
                                SplitAxis::Rows
                            },
                            area: handle.area,
                        });
                        self.apply_split_drag(x, y);
                        return;
                    }
                }
                if self.focus_pane_at(x, y) {
                    return;
                }
                if self.display_active()
                    && !self.ui.settings_open
                    && !self.ui.hosts_open
                    && self.display_contains_point(x, y)
                {
                    if let Some(btn) = button {
                        self.display_pointer_motion(x, y);
                        self.track_display_button(btn, true);
                    }
                    return;
                }
                if self.pointer_in_terminal(x, y) {
                    self.last_input = now;
                    if button == Some(MouseButton::Left)
                        && self.modifiers.control_key()
                        && !self.modifiers.alt_key()
                    {
                        if self.modifiers.shift_key() {
                            if self.select_command_output_at(x, y) {
                                return;
                            }
                        } else if let Some(url) = self.link_at(x, y) {
                            open_terminal_url(&url);
                            return;
                        }
                    }
                    let mouse_mode = self
                        .tabs
                        .get(self.active)
                        .map(|tab| tab.terminal.mouse_mode);
                    let bypass = self.modifiers.shift_key();
                    if let (Some(mode), Some((col, row))) =
                        (mouse_mode, self.mouse_report_point(x, y, false))
                    {
                        if mode != MouseMode::Off && !bypass {
                            if let Some(button_code) = mouse_button_code(button) {
                                self.mouse_button_down = Some(button_code);
                                self.send_mouse_report(button_code, MouseReport::Press, col, row);
                            }
                            let _ = &mode;
                            return;
                        }
                    }
                    if gesture_starts_selection(button) {
                        if let Some((row, col)) = self.grid_cell(x, y) {
                            let count = match self.last_click {
                                Some((at, cell, n))
                                    if now.saturating_duration_since(at)
                                        < Duration::from_millis(400)
                                        && cell == (row, col) =>
                                {
                                    n.saturating_add(1).min(3)
                                }
                                _ => 1,
                            };
                            self.last_click = Some((now, (row, col), count));
                            if let Some(tab) = self.tabs.get_mut(self.active) {
                                let abs = tab.terminal.absolute_row(row);
                                let (anchor, head) = if self.modifiers.shift_key() {
                                    (
                                        tab.selection.map(|sel| sel.anchor).unwrap_or((abs, col)),
                                        (abs, col),
                                    )
                                } else if count >= 2 {
                                    let line = tab
                                        .terminal
                                        .view_line(row, tab.terminal.scroll_offset)
                                        .cloned();
                                    let Some(line) = line else {
                                        return;
                                    };
                                    let selection = if count >= 3 {
                                        Selection {
                                            anchor: (abs, 0),
                                            head: (abs, line.cells.len().saturating_sub(1)),
                                            mode: SelectionMode::Linear,
                                        }
                                    } else {
                                        word_selection_in_line(
                                            &line,
                                            abs,
                                            col,
                                            &self.config.word_chars,
                                        )
                                    };
                                    (selection.anchor, selection.head)
                                } else {
                                    ((abs, col), (abs, col))
                                };
                                let mode = if self.selection_block
                                    || (self.modifiers.control_key() && self.modifiers.alt_key())
                                {
                                    SelectionMode::Block
                                } else {
                                    SelectionMode::Linear
                                };
                                tab.selection = Some(Selection { anchor, head, mode });
                            }
                            self.selection_drag = true;
                            self.selection_drag_keep = count >= 2;
                            self.request_redraw();
                        }
                    }
                }
            }
            ElementState::Released => {
                if self.storage_prompt_blocking() {
                    return;
                }
                if self.has_rdp_modal() {
                    return;
                }
                if self.display_active()
                    && button.is_some()
                    && self.display_buttons_down != 0
                {
                    if let Some(btn) = button {
                        if self.track_display_button(btn, false) {
                            self.request_redraw();
                        }
                    }
                    return;
                }
                if self.split_drag.take().is_some() {
                    self.save_session();
                    self.request_redraw();
                    return;
                }
                if self.selection_handle_drag.take().is_some() {
                    self.request_redraw();
                }
                if self.ui.drag_slider.take().is_some() {
                    self.request_redraw();
                }
                if self.selection_drag && button == Some(MouseButton::Left) {
                    self.selection_drag = false;
                    let keep = std::mem::take(&mut self.selection_drag_keep);
                    let empty = !keep
                        && self.tabs.get(self.active).is_some_and(|tab| {
                            tab.selection.is_some_and(|sel| sel.anchor == sel.head)
                        });
                    if empty {
                        if let Some(tab) = self.tabs.get_mut(self.active) {
                            tab.selection = None;
                        }
                    }
                    self.request_redraw();
                }
                if let Some(button_code) = self.mouse_button_down.take() {
                    if button == mouse_button_from_code(button_code) {
                        if let Some((col, row)) = self.mouse_report_point(x, y, true) {
                            self.send_mouse_report(button_code, MouseReport::Release, col, row);
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn handle_pointer_moved(&mut self, x: f32, y: f32) {
        self.handle_pointer_moved_with_hover(x, y, true);
    }

    /// Shared pointer-motion handling. Touch movement keeps drag/selection
    /// processing but never activates hover state or desktop tooltips.
    pub(crate) fn handle_pointer_moved_with_hover(&mut self, x: f32, y: f32, allow_hover: bool) {
        if let Some(kind) = self.selection_handle_drag {
            self.drag_selection_handle(kind, x, y);
            return;
        }
        if self.split_drag.is_some() {
            self.apply_split_drag(x, y);
        }
        let pointer_shape = self
            .tabs
            .get(self.active)
            .map(|tab| tab.terminal.pointer_shape())
            .unwrap_or_default();
        let over_link = self.modifiers.control_key() && self.link_at(x, y).is_some();
        let over_handle = self.split_handle_at(x, y).map(|handle| handle.columns);
        let resize = if over_link || over_handle.is_some() {
            None
        } else {
            self.resize_direction(x, y)
        };
        #[cfg(not(target_os = "android"))]
        let hidden = pointer_hidden(pointer_shape, over_link, over_handle, resize.is_some());
        #[cfg(not(target_os = "android"))]
        if let Some(window) = &self.window {
            let icon = if over_link {
                CursorIcon::Pointer
            } else if let Some(columns) = over_handle {
                if columns {
                    CursorIcon::ColResize
                } else {
                    CursorIcon::RowResize
                }
            } else if let Some(direction) = resize {
                CursorIcon::from(direction)
            } else {
                cursor_icon_for_pointer_shape(pointer_shape)
            };
            window.set_cursor(WindowCursor::Icon(icon));
            window.set_cursor_visible(!hidden);
        }
        #[cfg(target_os = "android")]
        {
            let _ = resize;
            let icon = if over_link {
                PointerShape::Pointer.android_icon()
            } else if let Some(columns) = over_handle {
                if columns {
                    PointerShape::ResizeHorizontal.android_icon()
                } else {
                    PointerShape::ResizeVertical.android_icon()
                }
            } else {
                pointer_shape.android_icon()
            };
            if self.last_pointer_icon != Some(icon) {
                self.last_pointer_icon = Some(icon);
                crate::android::set_pointer_icon(icon);
            }
        }
        let old_hover = self.ui.hover;
        self.ui.hover = if allow_hover { Some((x, y)) } else { None };
        let mut redraw = old_hover != self.ui.hover;
        if redraw {
            self.request_redraw();
            redraw = false;
        }

        if self.split_drag.is_some() {
            return;
        }

        if let Some(kind) = self.ui.drag_slider {
            let rect = self.ui.hits.iter().rev().find_map(|hit| match &hit.action {
                HitAction::Slider(k) if *k == kind => Some(hit.rect),
                _ => None,
            });
            if let Some(rect) = rect {
                self.update_slider(kind, rect, x);
            }
            return;
        }

        if self.display_active() && !self.ui.settings_open && !self.ui.hosts_open {
            let dragging = self.display_buttons_down != 0 || self.mouse_button_down.is_some();
            let inside = self.display_contains_point(x, y) && self.ui.hit_at(x, y).is_none();
            if dragging || inside {
                if dragging {
                    self.display_pointer_motion_clamped(x, y);
                } else {
                    self.display_pointer_motion(x, y);
                }
                self.request_redraw();
            }
            if inside || dragging {
                return;
            }
        }

        if self.selection_drag {
            if let Some((row, col)) = self.grid_cell_clamped(x, y) {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    let abs = tab.terminal.absolute_row(row);
                    if let Some(selection) = &mut tab.selection {
                        if selection.head != (abs, col) {
                            selection.head = (abs, col);
                            self.selection_drag_keep = true;
                            redraw = true;
                        }
                    }
                }
            }
        }

        let mouse_mode = self
            .tabs
            .get(self.active)
            .map(|tab| tab.terminal.mouse_mode);
        let bypass = self.modifiers.shift_key();
        if let (Some(mode), Some((col, row))) = (mouse_mode, self.mouse_report_point(x, y, false)) {
            if mode != MouseMode::Off
                && !bypass
                && self.last_mouse_cell != Some((col, row))
                && (self.mouse_button_down.is_some() || mode == MouseMode::Move)
            {
                self.last_mouse_cell = Some((col, row));
                if let Some(button_code) = self.mouse_button_down {
                    if matches!(mode, MouseMode::Drag | MouseMode::Move) {
                        self.send_mouse_report(button_code, MouseReport::Motion, col, row);
                    }
                } else if mode == MouseMode::Move {
                    self.send_mouse_report(3, MouseReport::Motion, col, row);
                }
            }
        }

        if redraw {
            self.request_redraw();
        }
    }

    pub(crate) fn handle_wheel(&mut self, delta: MouseScrollDelta, x: f32, y: f32) {
        if self.storage_prompt_blocking() {
            return;
        }
        if (self.ui.theme_menu_open || self.ui.starship_menu_open)
            && self
                .ui
                .dropdown_menu_rect
                .is_some_and(|rect| rect.contains(x, y))
        {
            let lines = wheel_lines(delta);
            let rows = if lines > 0.0 {
                -(lines.ceil() as isize)
            } else if lines < 0.0 {
                (-lines).ceil() as isize
            } else {
                0
            };
            self.scroll_dropdown_by_rows(rows);
            return;
        }
        if self.ui.tab_list_open {
            let lines = wheel_lines(delta);
            let visible = self.ui.tab_list_visible.max(1);
            let max_scroll = self.group_count().saturating_sub(visible);
            if lines > 0.0 {
                self.ui.tab_list_scroll = self.ui.tab_list_scroll.saturating_sub(lines as usize);
            } else if lines < 0.0 {
                self.ui.tab_list_scroll =
                    (self.ui.tab_list_scroll + (-lines) as usize).min(max_scroll);
            }
            self.request_redraw();
            return;
        }
        if self.list_mode.is_some() || self.palette_open {
            let lines = wheel_lines(delta);
            let rows = if lines > 0.0 {
                -(lines.ceil() as isize)
            } else if lines < 0.0 {
                (-lines).ceil() as isize
            } else {
                0
            };
            self.scroll_overlay_by_rows(rows);
            return;
        }
        if self.pending_paste.is_some()
            || self.pending_clipboard_read.is_some()
            || self.pending_zmodem.is_some()
            || self.has_rdp_modal()
        {
            return;
        }
        if self.ui.hosts_open {
            let in_panel = match self.ui.hosts_panel_rect {
                Some(panel) => panel.contains(x, y),
                None => true,
            };
            if in_panel {
                let next = settings_scroll_from_delta(
                    self.ui.hosts_scroll,
                    delta,
                    self.ui_scale(),
                    self.ui.max_hosts_scroll,
                );
                if (next - self.ui.hosts_scroll).abs() > 0.01 {
                    self.ui.hosts_scroll = next;
                    self.request_redraw();
                }
            }
            return;
        }
        if self.display_active()
            && !self.ui.settings_open
            && !self.ui.hosts_open
            && self.display_contains_point(x, y)
        {
            self.display_wheel(delta, x, y);
            return;
        }
        if self.modifiers.control_key() {
            let lines = wheel_lines(delta);
            if lines > 0.0 {
                self.zoom_font(1.0);
            } else if lines < 0.0 {
                self.zoom_font(-1.0);
            }
            return;
        }
        if self.ui.settings_open {
            if let Some(panel) = self.ui.panel_rect {
                if panel.contains(x, y) {
                    let next = settings_scroll_from_delta(
                        self.ui.settings_scroll,
                        delta,
                        self.ui_scale(),
                        self.ui.max_settings_scroll,
                    );
                    if (next - self.ui.settings_scroll).abs() > 0.01 {
                        self.ui.settings_scroll = next;
                        self.request_redraw();
                    }
                    return;
                }
            }
        }
        let in_any_pane = self.last_panes.iter().any(|(_, rect)| rect.contains(x, y));
        if !in_any_pane && !self.pointer_in_terminal(x, y) {
            return;
        }
        if self.focus_pane_at(x, y) {
            // Focus follows the wheel; update the grid immediately so mouse
            // reports below use the newly focused pane, not the previous one.
            self.ui.grid = self.active_pane_grid();
        }
        let lines = wheel_lines(delta);
        if let MouseScrollDelta::LineDelta(dx, _) = delta {
            if dx != 0.0 {
                let mouse_mode = self
                    .tabs
                    .get(self.active)
                    .map(|tab| tab.terminal.mouse_mode);
                if mouse_mode.is_some_and(|mode| mode != MouseMode::Off)
                    && !self.modifiers.shift_key()
                {
                    if let Some((col, row)) = self.mouse_report_point(x, y, false) {
                        let button = if dx < 0.0 { 66 } else { 67 };
                        self.send_mouse_report(button, MouseReport::Press, col, row);
                    }
                    return;
                }
            }
        }
        let rows = wheel_scroll_rows(delta, self.last_cell_px.1 as f32);
        if lines == 0.0 && rows == 0.0 {
            return;
        }
        let mouse_mode = self
            .tabs
            .get(self.active)
            .map(|tab| tab.terminal.mouse_mode);
        if mouse_mode.is_some_and(|mode| mode != MouseMode::Off) && !self.modifiers.shift_key() {
            if let Some((col, row)) = self.mouse_report_point(x, y, false) {
                let button = if rows > 0.0 { 64 } else { 65 };
                self.send_mouse_report(button, MouseReport::Press, col, row);
            }
            return;
        }
        if let Some((true, app_keys)) = self.tabs.get(self.active).map(|t| {
            (
                t.terminal.alt_active() && t.terminal.alternate_scroll,
                t.terminal.app_cursor_keys,
            )
        }) {
            // No scrollback on the alternate screen: let the app see arrow keys.
            let key: &[u8] = match (rows > 0.0, app_keys) {
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1b[A",
                (false, true) => b"\x1bOB",
                (false, false) => b"\x1b[B",
            };
            let count = rows.abs().ceil().clamp(1.0, 5.0) as usize;
            let data: Vec<u8> = key
                .iter()
                .copied()
                .cycle()
                .take(key.len() * count)
                .collect();
            self.send_active(&data);
            return;
        }
        if let Some(tab) = self.tabs.get_mut(self.active) {
            let max_scroll = tab.terminal.max_scroll_offset();
            let (next, remainder) = apply_scroll_rows(
                tab.terminal.scroll_offset,
                max_scroll,
                self.scroll_remainder,
                rows,
            );
            self.scroll_remainder = remainder;
            if next != tab.terminal.scroll_offset {
                tab.terminal.scroll_offset = next;
                self.last_input = Instant::now();
                self.request_redraw();
            }
        }
    }
}
