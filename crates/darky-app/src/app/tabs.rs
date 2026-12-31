use crate::*;

impl App {
    pub(crate) fn add_tab(&mut self) {
        let (cols, rows) = new_tab_size(
            self.tabs
                .get(self.active)
                .map(|tab| (tab.terminal.cols, tab.terminal.rows)),
            self.last_cols,
            self.last_rows,
        );
        let group = self.next_group_id;
        self.next_group_id += 1;
        if self.add_tab_at(None, cols, rows, group, true).is_some() {
            self.save_session();
            self.request_redraw();
        }
    }

    pub(crate) fn add_tab_with_profile(&mut self, profile: &Profile) -> Option<usize> {
        let (cols, rows) = new_tab_size(
            self.tabs
                .get(self.active)
                .map(|tab| (tab.terminal.cols, tab.terminal.rows)),
            self.last_cols,
            self.last_rows,
        );
        let group = self.next_group_id;
        self.next_group_id += 1;
        self.reload_profiles();
        let profile = self
            .profiles
            .iter()
            .find(|p| p.name == profile.name)
            .cloned()
            .unwrap_or_else(|| profile.clone());
        let cwd = profile.initial_cwd.clone();
        self.apply_profile_config(&profile);
        let index =
            self.add_tab_at_profile(cwd.as_deref(), cols, rows, group, true, Some(&profile))?;
        self.save_session();
        self.request_redraw();
        Some(index)
    }

    pub(crate) fn next_profile(&self) -> Option<Profile> {
        if self.profiles.is_empty() {
            return None;
        }
        let current = self
            .tabs
            .get(self.active)
            .map(|tab| tab.profile_name.as_str())
            .unwrap_or("");
        self.profiles
            .iter()
            .find(|profile| profile.name != current)
            .or_else(|| self.profiles.first())
            .cloned()
    }

    pub(crate) fn reload_profiles(&mut self) {
        let loaded = load_profiles();
        if !loaded.is_empty() {
            self.profiles = loaded;
        }
    }

    /// Apply profile-level config options (theme/font/cursor) globally.
    pub(crate) fn apply_profile_config(&mut self, profile: &Profile) {
        let mut changed = false;
        if let Some(theme) = &profile.theme {
            if let Some((base, mode)) = resolve_profile_theme(theme, &self.presets) {
                if self.config.theme != base {
                    self.config.theme = base;
                    changed = true;
                }
                if let Some(mode) = mode {
                    if self.config.mode != mode {
                        self.config.mode = mode.to_string();
                        changed = true;
                    }
                }
            }
        }
        if let Some(size) = profile.font_size {
            let size = size.round().clamp(10.0, 22.0);
            if (self.config.font_size - size).abs() > f32::EPSILON {
                self.config.font_size = size;
                changed = true;
            }
        }
        if let Some(style) = &profile.cursor_style {
            let style = style.trim();
            if matches!(style, "block" | "bar" | "underline") && self.config.cursor_style != style {
                self.config.cursor_style = style.to_string();
                changed = true;
            }
        }
        if changed {
            self.apply_config();
            self.schedule_save();
        }
    }

    /// Create a pane positioned at `cwd` (or the initial directory) with its
    /// own PTY inside `group`. When `select` is false the caller decides
    /// which pane is active.
    pub(crate) fn add_tab_at(
        &mut self,
        cwd: Option<&str>,
        cols: usize,
        rows: usize,
        group: usize,
        select: bool,
    ) -> Option<usize> {
        self.add_tab_at_profile(cwd, cols, rows, group, select, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add_tab_at_profile(
        &mut self,
        cwd: Option<&str>,
        cols: usize,
        rows: usize,
        group: usize,
        select: bool,
        profile: Option<&Profile>,
    ) -> Option<usize> {
        self.add_tab_at_kind(
            cwd,
            cols,
            rows,
            group,
            select,
            profile,
            TabKind::Terminal,
        )
    }

    /// Create a local embedded-display tab (no PTY), starting the compositor.
    pub(crate) fn add_display_tab(&mut self) -> Option<usize> {
        let (cols, rows) = new_tab_size(
            self.tabs
                .get(self.active)
                .map(|tab| (tab.terminal.cols, tab.terminal.rows)),
            self.last_cols,
            self.last_rows,
        );
        let group = self.next_group_id;
        self.next_group_id += 1;
        let index = self.add_tab_at_kind(
            None,
            cols,
            rows,
            group,
            true,
            None,
            TabKind::LocalDisplay,
        )?;
        self.save_session();
        self.request_redraw();
        Some(index)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add_tab_at_kind(
        &mut self,
        cwd: Option<&str>,
        cols: usize,
        rows: usize,
        group: usize,
        select: bool,
        profile: Option<&Profile>,
        kind: TabKind,
    ) -> Option<usize> {
        self.next_tab_id += 1;
        let tab_id = self.next_tab_id;
        let initial_cwd = PtyManager::initial_cwd(cwd);
        let is_display = kind.is_display();
        let title = if is_display {
            "Display".to_string()
        } else {
            directory_title(&initial_cwd)
        };
        let scrollback_limit = profile
            .map(|p| p.scrollback_limit)
            .unwrap_or(self.config.scrollback_lines);
        let mut terminal = Terminal::new(cols, rows, scrollback_limit);
        let cursor_shape = cursor_shape_from_config(&self.config.cursor_style);
        terminal.cursor_shape = cursor_shape;
        terminal.default_cursor_shape = cursor_shape;
        terminal.cwd = Some(initial_cwd.clone());
        terminal.cell_px = self.last_cell_px;
        terminal.graphics.path_resolver =
            Some(Box::new(|path| Some(darky_core::pty::guest_to_host(path))));
        terminal.screen_px = (
            (cols as f32 * self.last_cell_px.0 as f32).round() as u32,
            (rows as f32 * self.last_cell_px.1 as f32).round() as u32,
        );
        let (pixel_w, pixel_h) = terminal.screen_px;

        let shell = {
            let profile_shell = profile.and_then(|p| p.shell.as_deref()).map(str::trim);
            let value = profile_shell
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| self.config.shell.trim());
            if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            }
        };
        let command = profile.and_then(|p| p.command.clone());
        let env: Vec<(String, String)> = profile
            .map(|p| p.env.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();

        let light_theme = resolve_theme(
            &self.presets,
            &self.config.theme,
            &self.config.mode,
            self.system_light,
        )
        .is_some_and(|t| t.light);
        let pty_id = if is_display {
            None
        } else {
            let queued = Arc::new(PtyQueue {
                events: Mutex::new(VecDeque::new()),
                closed: AtomicBool::new(false),
            });
            self.pty_queues.insert(tab_id, Arc::clone(&queued));
            let proxy = self.proxy.clone();
            match self.pty.spawn(
                shell,
                Some(initial_cwd.clone()),
                command,
                env,
                cols as u16,
                rows as u16,
                pixel_w.min(u16::MAX as u32) as u16,
                pixel_h.min(u16::MAX as u32) as u16,
                light_theme,
                move |event| {
                    if queued.closed.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    if let Ok(mut queue) = queued.events.lock() {
                        if queued.closed.load(std::sync::atomic::Ordering::Relaxed) {
                            return;
                        }
                        queue.push_back(event);
                    }
                    // Wake the event loop before back-pressure so the UI can drain
                    // this tab's queue even while another tab is producing heavily.
                    proxy.wake_up();
                    // Back-pressure: let the kernel buffer fill so the child slows down.
                    while !queued.closed.load(std::sync::atomic::Ordering::Relaxed)
                        && queued.events.lock().map(|q| q.len() > 256).unwrap_or(false)
                    {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                },
            ) {
                Ok(id) => Some(id),
                Err(err) => {
                    self.pty_queues.remove(&tab_id);
                    let message = format!(
                        "\r\n\x1b[31m{}{}\x1b[0m\r\n",
                        messages(self.lang).could_not_start_shell,
                        err
                    );
                    terminal.feed(message.as_bytes());
                    None
                }
            }
        };
        // A spawn failure is shown as an in-terminal error and keeps the tab
        // open; only a real shell exit event marks the tab exited (close-on-exit).
        let exited = false;

        let tab = Tab {
            id: tab_id,
            group,
            kind,
            terminal,
            display: DisplayTabState::default(),
            rdp: RdpTabState::default(),
            pty: pty_id,
            exited,
            title,
            cwd: initial_cwd,
            selection: None,
            pty_size: (
                cols as u16,
                rows as u16,
                pixel_w.min(u16::MAX as u32) as u16,
                pixel_h.min(u16::MAX as u32) as u16,
            ),
            pending_resize: None,
            profile_name: profile.map(|p| p.name.clone()).unwrap_or_default(),
            bell_mode: profile.map(|p| p.bell_mode).unwrap_or_default(),
            monitor_activity: false,
            monitor_silence_secs: None,
            monitor_finish: false,
            last_output_at: Instant::now(),
            silence_notified: false,
            has_unread_activity: false,
            has_bell_badge: false,
            read_only: false,
            custom_title: None,
            tab_color: profile
                .and_then(|p| p.tab_color.as_deref())
                .and_then(parse_hex_color),
            flow_paused: false,
            seen_shell_marks: 0,
            zmodem_tail: Vec::new(),
            zmodem_suppress_until: None,
        };
        self.tabs.push(tab);
        let index = self.tabs.len() - 1;
        if select {
            self.active = index;
            self.reset_ime_state();
        }
        self.group_focus.entry(group).or_insert(tab_id);
        if select {
            self.group_focus.insert(group, tab_id);
        }
        if kind.is_local_display() {
            self.ensure_display_started();
            self.sync_display_foreground();
        }
        self.apply_config();
        Some(index)
    }

    pub(crate) fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        if index == self.active || self.tabs.len() <= 1 {
            self.reset_ime_state();
        }
        let closing_id = self.tabs[index].id;
        if self
            .zmodem
            .as_ref()
            .is_some_and(|bridge| bridge.tab_id == closing_id)
        {
            self.finish_zmodem_bridge();
        }
        if self
            .pending_zmodem
            .as_ref()
            .is_some_and(|pending| pending.tab_id == closing_id)
        {
            self.pending_zmodem = None;
        }
        if self
            .zmodem_pick
            .as_ref()
            .is_some_and(|pending| pending.tab_id == closing_id)
        {
            self.zmodem_pick = None;
        }
        let mut tab = self.tabs.remove(index);
        let tab_id = tab.id;
        let group = tab.group;
        crate::app::rdp::close_rdp_tab_state(&mut tab.rdp);
        if let Some(queue) = self.pty_queues.get(&tab_id) {
            queue
                .closed
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        if let Some(id) = tab.pty {
            let _ = self.pty.close(id);
        }
        let group_remaining: Vec<usize> = self
            .tabs
            .iter()
            .filter(|t| t.group == group)
            .map(|t| t.id)
            .collect();
        if let Some(tree) = self.split_trees.remove(&group) {
            match tree.remove_tab(tab_id) {
                Some(node @ SplitNode::Split { .. }) if group_remaining.len() > 1 => {
                    self.split_trees.insert(group, node);
                }
                _ => {}
            }
        }
        if group_remaining.is_empty() {
            self.group_focus.remove(&group);
        }
        self.zoomed_groups.remove(&group);
        if tab.kind.is_local_display()
            && !self.tabs.iter().any(|t| t.kind.is_local_display())
        {
            crate::display::stop();
            if let Some(renderer) = self.renderer.as_mut() {
                renderer.clear_display_surface();
            }
        }
        if self.tabs.is_empty() {
            self.active = 0;
            self.flush_save();
            self.save_session();
            return;
        }
        if index < self.active {
            self.active -= 1;
        } else if index == self.active {
            let remembered = self
                .group_focus
                .get(&group)
                .copied()
                .and_then(|id| self.tabs.iter().position(|t| t.id == id));
            self.active = remembered
                .or_else(|| self.tabs.iter().position(|t| t.group == group))
                .unwrap_or(index.min(self.tabs.len() - 1));
        }
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        if let Some(tab) = self.tabs.get(self.active) {
            self.group_focus.insert(tab.group, tab.id);
        }
        self.selection_drag = false;
        self.selection_drag_keep = false;
        self.selection_handle_drag = None;
        self.split_drag = None;
        if self.search_open {
            self.recompute_search();
        }
        self.sync_display_foreground();
        self.sync_display_output_size();
        self.save_session();
        self.request_redraw();
    }

    /// Finish a close action. Closing the last tab tears down the session and
    /// exits on every platform, including Android.
    pub(crate) fn after_tab_closed(&mut self, event_loop: &dyn ActiveEventLoop) {
        if !self.tabs.is_empty() {
            self.save_session();
            return;
        }
        self.exit_after_last_tab(event_loop);
    }

    /// Flush state, close PTYs and leave the app when no tabs remain.
    pub(crate) fn exit_after_last_tab(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.flush_save();
        self.save_session();
        crate::display::stop();
        for tab in &mut self.tabs {
            crate::app::rdp::close_rdp_tab_state(&mut tab.rdp);
        }
        self.pty.close_all();
        #[cfg(target_os = "android")]
        {
            crate::android::stop_session_service();
            crate::android::request_exit_session();
        }
        event_loop.exit();
    }

    pub(crate) fn select_tab(&mut self, index: usize) {
        if index < self.tabs.len() {
            let group = self.tabs[index].group;
            let id = self.tabs[index].id;
            self.group_focus.insert(group, id);
            if self.active != index {
                self.active = index;
                self.tabs[index].has_unread_activity = false;
                self.tabs[index].has_bell_badge = false;
                self.selection_drag = false;
                self.selection_drag_keep = false;
                self.selection_handle_drag = None;
                self.mouse_button_down = None;
                self.last_input = Instant::now();
                self.reset_ime_state();
                if self.search_open {
                    self.recompute_search();
                }
                self.sync_display_foreground();
                self.sync_display_output_size();
                self.request_redraw();
            }
        }
    }

    /// Number of tab groups (one tab-bar/list entry per group, not per pane).
    pub(crate) fn group_count(&self) -> usize {
        let mut count = 0;
        let mut seen: Vec<usize> = Vec::new();
        for tab in &self.tabs {
            if !seen.contains(&tab.group) {
                seen.push(tab.group);
                count += 1;
            }
        }
        count
    }

    /// Group ids in the order their first pane was opened.
    pub(crate) fn group_ids(&self) -> Vec<usize> {
        let mut out = Vec::new();
        for tab in &self.tabs {
            if !out.contains(&tab.group) {
                out.push(tab.group);
            }
        }
        out
    }

    pub(crate) fn active_group(&self) -> Option<usize> {
        self.tabs.get(self.active).map(|tab| tab.group)
    }

    pub(crate) fn group_rep_index(&self, groups: &[usize], group_pos: usize) -> Option<usize> {
        let group = *groups.get(group_pos)?;
        if self.active_group() == Some(group) {
            return Some(self.active);
        }
        let remembered = self.group_focus.get(&group).copied().and_then(|id| {
            self.tabs
                .iter()
                .position(|t| t.id == id && t.group == group)
        });
        remembered.or_else(|| self.tabs.iter().position(|t| t.group == group))
    }

    pub(crate) fn select_group(&mut self, group_pos: usize) {
        let groups = self.group_ids();
        let Some(index) = self.group_rep_index(&groups, group_pos) else {
            return;
        };
        if index != self.active {
            self.select_tab(index);
        }
    }

    pub(crate) fn close_group_at(&mut self, group_pos: usize) {
        let groups = self.group_ids();
        let Some(group) = groups.get(group_pos).copied() else {
            return;
        };
        let indices: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, tab)| tab.group == group)
            .map(|(index, _)| index)
            .collect();
        for index in indices {
            self.close_tab(index);
        }
    }

    pub(crate) fn apply_profile_change(&mut self, tab_id: usize, change: &str) {
        if let Some(theme) = change.strip_prefix("colors=") {
            let Some((base, mode)) = resolve_profile_theme(theme, &self.presets) else {
                return;
            };
            self.config.theme = base;
            if let Some(mode) = mode {
                self.config.mode = mode.to_string();
            }
            self.apply_config();
            self.schedule_save();
            self.request_redraw();
        } else if let Some(name) = change.strip_prefix("profile=") {
            self.reload_profiles();
            let profile = self.profiles.iter().find(|p| p.name == name).cloned();
            let Some(profile) = profile else {
                return;
            };
            self.apply_profile_config(&profile);
            if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == tab_id) {
                tab.profile_name = profile.name.clone();
                tab.bell_mode = profile.bell_mode;
                tab.terminal.set_scrollback_limit(profile.scrollback_limit);
                tab.tab_color = profile
                    .tab_color
                    .as_deref()
                    .and_then(parse_hex_color)
                    .or(tab.tab_color);
            }
            self.request_redraw();
        }
    }

    pub(crate) fn rename_active_tab(&mut self, name: Option<&str>) {
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.custom_title = name.map(str::to_string);
        }
        self.save_session();
        self.request_redraw();
    }

    pub(crate) fn cycle_tab_color(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.tab_color = next_tab_color(tab.tab_color);
        }
        self.request_redraw();
    }

    pub(crate) fn toggle_read_only(&mut self) {
        let mut enabled = false;
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.read_only = !tab.read_only;
            enabled = tab.read_only;
        }
        let msg = messages(self.lang);
        if enabled {
            self.show_toast(msg.read_only_toast, false);
        }
        self.request_redraw();
    }

    pub(crate) fn close_other_tabs(&mut self) {
        let active_id = self.tabs.get(self.active).map(|tab| tab.id);
        let Some(active_id) = active_id else {
            return;
        };
        for index in (0..self.tabs.len()).rev() {
            if self.tabs[index].id != active_id {
                self.close_tab(index);
            }
        }
        if let Some(index) = self.tabs.iter().position(|tab| tab.id == active_id) {
            self.active = index;
        }
        self.save_session();
        self.request_redraw();
    }

    pub(crate) fn detach_pane_to_tab(&mut self) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let group = tab.group;
        let tab_id = tab.id;
        let siblings = self.tabs.iter().filter(|t| t.group == group).count();
        if siblings < 2 {
            return;
        }
        if let Some(tree) = self.split_trees.remove(&group) {
            if let Some(node) = tree.remove_tab(tab_id) {
                if matches!(node, SplitNode::Split { .. }) {
                    self.split_trees.insert(group, node);
                }
            }
        }
        let new_group = self.next_group_id;
        self.next_group_id += 1;
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.group = new_group;
        }
        self.group_focus.insert(new_group, tab_id);
        self.zoomed_groups.remove(&group);
        self.zoomed_groups.remove(&new_group);
        self.save_session();
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_inactive_tab_keeps_active_preedit_and_closing_active_clears_it() {
        let mut app = App::new_for_test();
        app.tabs.push(crate::test_tab(1, 1));
        app.tabs.push(crate::test_tab(2, 2));
        app.active = 0;
        app.ui.preedit = "abc".to_string();

        app.close_tab(1);

        assert_eq!(app.ui.preedit, "abc");
        assert_eq!(app.tabs.len(), 1);

        app.close_tab(0);

        assert!(app.ui.preedit.is_empty());
        assert!(app.ui.pending_commit.is_none());
    }

    #[test]
    fn tab_kind_serializes_with_stable_camel_case_names() {
        for (kind, raw) in [
            (TabKind::Terminal, "\"terminal\""),
            (TabKind::LocalDisplay, "\"localDisplay\""),
            (TabKind::RdpSession, "\"rdpSession\""),
        ] {
            assert_eq!(serde_json::to_string(&kind).unwrap(), raw);
            let parsed: TabKind = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed, kind);
        }
        assert!(serde_json::from_str::<TabKind>("\"unknown\"")
            .unwrap_err()
            .to_string()
            .contains("expected one of `terminal`, `localDisplay`, `rdpSession`"));
    }
}
