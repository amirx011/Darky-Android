use crate::*;

impl App {
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn clear_active_selection(&mut self) -> bool {
        let had = self
            .tabs
            .get_mut(self.active)
            .is_some_and(|tab| tab.selection.take().is_some());
        if had {
            self.selection_drag = false;
            self.selection_drag_keep = false;
            self.selection_handle_drag = None;
        }
        had
    }

    pub(crate) fn grid_cell(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let grid = self.ui.grid?;
        if !grid.clip.contains(x, y) {
            return None;
        }
        let visual_col = ((x - grid.origin_x) / grid.cell_w)
            .floor()
            .clamp(0.0, grid.cols.saturating_sub(1) as f32) as usize;
        let row = ((y - grid.origin_y) / grid.cell_h)
            .floor()
            .clamp(0.0, grid.rows.saturating_sub(1) as f32) as usize;
        let col = self.visual_to_logical_col(row, visual_col);
        Some((row, col))
    }

    pub(crate) fn visual_to_logical_col(&self, row: usize, visual_col: usize) -> usize {
        self.ui
            .row_maps
            .get(row)
            .map(|map| map.visual_to_logical(visual_col))
            .unwrap_or(visual_col)
    }

    /// Like `grid_cell`, but clamps to the nearest visible cell when the
    /// finger or mouse leaves the grid while extending a selection.
    pub(crate) fn grid_cell_clamped(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let grid = self.ui.grid?;
        if grid.cols == 0 || grid.rows == 0 {
            return None;
        }
        let visual_col = ((x - grid.origin_x) / grid.cell_w)
            .floor()
            .clamp(0.0, grid.cols.saturating_sub(1) as f32) as usize;
        let row = ((y - grid.origin_y) / grid.cell_h)
            .floor()
            .clamp(0.0, grid.rows.saturating_sub(1) as f32) as usize;
        let col = self.visual_to_logical_col(row, visual_col);
        Some((row, col))
    }

    pub(crate) fn selection_handle_at(&self, x: f32, y: f32) -> Option<SelectionHandle> {
        let mut best: Option<(SelectionHandle, f32)> = None;
        for hit in &self.ui.hits {
            if let HitAction::SelectionHandle(kind) = &hit.action {
                if hit.rect.contains(x, y) {
                    let dx = x - hit.rect.center_x();
                    let dy = y - hit.rect.center_y();
                    let dist = dx * dx + dy * dy;
                    if best.is_none_or(|(_, best_dist)| dist < best_dist) {
                        best = Some((*kind, dist));
                    }
                }
            }
        }
        best.map(|(kind, _)| kind)
    }

    pub(crate) fn drag_selection_handle(&mut self, kind: SelectionHandle, x: f32, y: f32) {
        let Some((row, col)) = self.grid_cell_clamped(x, y) else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let Some(selection) = tab.selection else {
            return;
        };
        let ((start_row, _), (end_row, _)) = selection.normalized();
        let endpoint_row = match kind {
            SelectionHandle::Start => start_row,
            SelectionHandle::End => end_row,
        };
        // A handle clamped to the viewport edge represents an off-screen
        // endpoint. Ignore drags on it instead of collapsing the selection to
        // the visible row.
        if !terminal_row_in_viewport(&tab.terminal, endpoint_row) {
            return;
        }
        let abs = tab.terminal.absolute_row(row);
        let next = update_selection_handle(selection, kind, abs, col);
        if tab.selection != Some(next) {
            tab.selection = Some(next);
            self.request_redraw();
        }
    }

    pub(crate) fn link_at(&self, x: f32, y: f32) -> Option<String> {
        let (row, col) = self.grid_cell(x, y)?;
        let tab = self.tabs.get(self.active)?;
        if let Some(url) = url_at_view_cell(&tab.terminal, row, col) {
            return Some(url);
        }
        let cell = tab
            .terminal
            .view_line(row, tab.terminal.scroll_offset)?
            .cells
            .get(col)?;
        let id = cell.hyperlink?;
        tab.terminal.hyperlinks.get(&id).cloned()
    }

    pub(super) fn overlay_touch_active(&self) -> bool {
        self.ui.hosts_open
            || self.palette_open
            || self.list_mode.is_some()
            || self.ui.tab_list_open
    }

    pub(crate) fn hosts_scroll_by_rows(&mut self, rows: f32) {
        let step = crate::HOSTS_ROW_HEIGHT * self.ui_scale() * rows;
        let next = (self.ui.hosts_scroll + step).clamp(0.0, self.ui.max_hosts_scroll.max(0.0));
        if (next - self.ui.hosts_scroll).abs() > 0.01 {
            self.ui.hosts_scroll = next;
            self.request_redraw();
        }
    }

    /// Logical row height of the topmost scrollable overlay, scaled to
    /// physical pixels for touch-drag distance conversion.
    pub(super) fn overlay_touch_row_height(&self) -> f32 {
        let logical = if self.ui.hosts_open {
            crate::HOSTS_ROW_HEIGHT
        } else if self.ui.tab_list_open {
            TAB_LIST_ROW_HEIGHT
        } else if self.list_mode.is_some() {
            LIST_OVERLAY_ROW_HEIGHT
        } else {
            PALETTE_ROW_HEIGHT
        };
        (logical * self.ui_scale()).max(1.0)
    }

    pub(crate) fn scroll_overlay_by_rows(&mut self, rows: isize) {
        if rows == 0 {
            return;
        }
        if self.ui.hosts_open {
            self.hosts_scroll_by_rows(rows as f32);
            return;
        }
        if self.ui.tab_list_open {
            let visible = self.ui.tab_list_visible.max(1);
            let next =
                overlay_scroll_offset(self.ui.tab_list_scroll, self.group_count(), visible, rows);
            if next != self.ui.tab_list_scroll {
                self.ui.tab_list_scroll = next;
                self.request_redraw();
            }
            return;
        }
        if self.list_mode.is_some() {
            let visible = self.ui.list_visible.max(1);
            let len = self.list_entries.len();
            let next = overlay_scroll_offset(self.ui.list_scroll, len, visible, rows);
            if next != self.ui.list_scroll {
                self.ui.list_scroll = next;
                self.list_selected =
                    clamp_selection_to_window(self.list_selected, next, visible, len);
                self.request_redraw();
            }
            return;
        }
        if self.palette_open {
            let visible = self.ui.palette_visible.max(1);
            let len = self.palette_filtered.len();
            let next = overlay_scroll_offset(self.ui.palette_scroll, len, visible, rows);
            if next != self.ui.palette_scroll {
                self.ui.palette_scroll = next;
                self.palette_selected =
                    clamp_selection_to_window(self.palette_selected, next, visible, len);
                self.request_redraw();
            }
        }
    }

    pub(crate) fn scroll_dropdown_by_rows(&mut self, rows: isize) {
        if rows == 0 || !(self.ui.theme_menu_open || self.ui.starship_menu_open) {
            return;
        }
        let next = overlay_scroll_offset(
            self.ui.dropdown_scroll,
            self.ui.dropdown_total,
            self.ui.dropdown_visible,
            rows,
        );
        if next != self.ui.dropdown_scroll {
            self.ui.dropdown_scroll = next;
            self.request_redraw();
        }
    }

    pub(super) fn handle_overlay_touch_tap(&mut self, x: f32, y: f32, event_loop: &dyn ActiveEventLoop) {
        let hit = self.ui.hit_at(x, y).cloned();
        if self.ui.hosts_open {
            if self.hosts_editor.is_some() {
                match hit {
                    Some(hit) => match hit.action {
                        HitAction::HostsEditorField(_)
                        | HitAction::HostsEditorToggle(_)
                        | HitAction::HostsEditorSave
                        | HitAction::HostsEditorCancel
                        | HitAction::HostsEditorDelete
                        | HitAction::HostsClose
                        | HitAction::Dock(_)
                        | HitAction::MobileKey(_) => {
                            self.handle_hit(hit, x, y, event_loop);
                        }
                        HitAction::Noop => {
                            #[cfg(target_os = "android")]
                            if !self.ui.mobile_keyboard {
                                self.set_soft_keyboard(true);
                            }
                        }
                        _ => self.hosts_cancel_editor(),
                    },
                    None => self.hosts_cancel_editor(),
                }
            } else {
                if let Some(hit) = hit {
                    match hit.action {
                        HitAction::HostsClose
                        | HitAction::HostsTab(_)
                        | HitAction::HostsSearchFocus
                        | HitAction::HostsSearchClear
                        | HitAction::HostsAdd
                        | HitAction::HostsConnect(_)
                        | HitAction::HostsEdit(_)
                        | HitAction::HostsDelete(_)
                        | HitAction::Dock(_)
                        | HitAction::MobileKey(_) => {
                            self.handle_hit(hit, x, y, event_loop);
                        }
                        HitAction::Noop => {
                            #[cfg(target_os = "android")]
                            if !self.ui.mobile_keyboard {
                                self.set_soft_keyboard(true);
                            }
                        }
                        _ => {}
                    }
                }
            }
            return;
        }
        if self.ui.tab_list_open {
            match hit {
                Some(hit) => match hit.action {
                    HitAction::TabListSelect(_)
                    | HitAction::TabListCloseTab(_)
                    | HitAction::TabListDismiss
                    | HitAction::TabListToggle
                    | HitAction::TabListScrollUp
                    | HitAction::TabListScrollDown
                    | HitAction::MobileKey(_) => {
                        self.handle_hit(hit, x, y, event_loop);
                    }
                    HitAction::Dock(_) => self.handle_hit(hit, x, y, event_loop),
                    HitAction::Noop => {}
                    _ => {
                        self.ui.tab_list_open = false;
                        self.request_redraw();
                    }
                },
                None => {
                    self.ui.tab_list_open = false;
                    self.request_redraw();
                }
            }
            return;
        }
        if self.list_mode.is_some() {
            match hit {
                Some(hit) => match hit.action {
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
                    HitAction::MobileKey(key) => self.handle_mobile_key(key, event_loop),
                    HitAction::Dock(_) => self.handle_hit(hit, x, y, event_loop),
                    _ => self.close_list(),
                },
                None => self.close_list(),
            }
            return;
        }
        if self.palette_open {
            match hit {
                Some(hit) => match hit.action {
                    HitAction::PaletteItem(_) | HitAction::PaletteClose => {
                        self.handle_hit(hit, x, y, event_loop);
                    }
                    HitAction::Noop =>
                    {
                        #[cfg(target_os = "android")]
                        if !self.ui.mobile_keyboard {
                            self.set_soft_keyboard(true);
                        }
                    }
                    HitAction::MobileKey(key) => self.handle_mobile_key(key, event_loop),
                    HitAction::Dock(_) => self.handle_hit(hit, x, y, event_loop),
                    _ => self.close_palette(),
                },
                None => self.close_palette(),
            }
        }
    }

    pub(crate) fn handle_touch_tap(&mut self, cell: Option<(usize, usize)>, now: Instant) {
        if !self.ui.mobile_keyboard {
            self.set_soft_keyboard(true);
        }
        let Some((row, col)) = cell else {
            return;
        };
        let count = match self.last_click {
            Some((at, clicked, n))
                if now.saturating_duration_since(at) < Duration::from_millis(400)
                    && clicked == (row, col) =>
            {
                n.saturating_add(1).min(3)
            }
            _ => 1,
        };
        self.last_click = Some((now, (row, col), count));
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if count < 2 {
            tab.selection = None;
        } else if count >= 3 {
            tab.selection = line_selection_at(&tab.terminal, row);
        } else {
            let word_chars = self.config.word_chars.clone();
            tab.selection = word_selection_at_with(&tab.terminal, row, col, &word_chars);
        }
        self.request_redraw();
    }
}
