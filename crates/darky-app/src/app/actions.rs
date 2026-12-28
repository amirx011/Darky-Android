use crate::*;
use std::sync::atomic::{AtomicU64, Ordering};

/// Allocate a unique guest-visible `/tmp` file path for the output pager.
pub(crate) fn pager_output_guest_path() -> String {
    static PAGER_OUTPUT_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = PAGER_OUTPUT_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("/tmp/darky-output-{}-{nanos}-{seq}.txt", std::process::id())
}

/// Build the throwaway profile that runs a pager directly in the new pane.
/// `less` is preferred (with ANSI colour passthrough), falling back to `more`
/// or `cat` when the `dev` pack is not installed.
pub(crate) fn pager_profile(guest_path: &str) -> Profile {
    let mut profile = Profile::new("");
    profile.command = Some(vec![
        "/bin/sh".to_string(),
        "-c".to_string(),
        "if command -v less >/dev/null 2>&1; then less -R \"$1\"; \
         elif command -v more >/dev/null 2>&1; then more \"$1\"; \
         else cat \"$1\"; fi; \
         status=$?; rm -f \"$1\"; exit $status"
            .to_string(),
        "darky-pager".to_string(),
        guest_path.to_string(),
    ]);
    profile
}

impl App {
    pub(crate) fn compute_pane_rects(&mut self, term_area: Rect, scale: f32) -> Vec<(usize, Rect)> {
        let gap = 2.0 * scale;
        if let Some(active_tab) = self.tabs.get(self.active) {
            let zoomed = self.zoomed_groups.contains(&active_tab.group);
            if let Some(tree) = self.split_trees.get(&active_tab.group) {
                if tree.contains(active_tab.id) {
                    let (rects, handles) =
                        collect_pane_rects(tree, active_tab.id, term_area, gap, zoomed);
                    self.last_handles = handles;
                    return rects;
                }
            }
        }
        self.last_handles.clear();
        self.tabs
            .get(self.active)
            .map(|tab| vec![(tab.id, term_area)])
            .unwrap_or_default()
    }

    pub(crate) fn toggle_pane_zoom(&mut self) {
        if let Some(group) = self.active_group() {
            if !self.zoomed_groups.remove(&group) {
                self.zoomed_groups.insert(group);
            }
        }
        self.request_redraw();
    }

    pub(crate) fn equalize_splits(&mut self) {
        if let Some(group) = self.active_group() {
            if let Some(tree) = self.split_trees.get_mut(&group) {
                tree.equalize();
                self.save_session();
                self.request_redraw();
            }
        }
    }

    pub(crate) fn rotate_split(&mut self) {
        let Some(group) = self.active_group() else {
            return;
        };
        let Some(tab_id) = self.tabs.get(self.active).map(|tab| tab.id) else {
            return;
        };
        if let Some(tree) = self.split_trees.get_mut(&group) {
            tree.rotate_axis(tab_id);
            self.save_session();
            self.request_redraw();
        }
    }

    pub(crate) fn swap_pane_next(&mut self) {
        let Some(group) = self.active_group() else {
            return;
        };
        let Some(active_id) = self.tabs.get(self.active).map(|tab| tab.id) else {
            return;
        };
        let Some(tree) = self.split_trees.get_mut(&group) else {
            return;
        };
        let mut leaves = Vec::new();
        tree.leaf_tabs(&mut leaves);
        if leaves.len() < 2 {
            return;
        }
        let Some(pos) = leaves.iter().position(|&id| id == active_id) else {
            return;
        };
        let other = leaves[(pos + 1) % leaves.len()];
        tree.swap_tabs(active_id, other);
        self.group_focus.insert(group, active_id);
        self.save_session();
        self.request_redraw();
    }

    pub(crate) fn resize_panes(
        &mut self,
        panes: &[(usize, Rect)],
        layout: &Layout,
    ) -> Option<(Rect, usize, usize)> {
        let cell_w = layout.cell_w.max(1.0);
        let cell_h = layout.cell_h.max(1.0);
        let pad = layout.pad;
        let cell_px = (
            layout.cell_w.round().max(1.0) as u32,
            layout.cell_h.round().max(1.0) as u32,
        );
        let mut active_geom = None;
        let mut active_dims_changed = false;
        for &(tab_id, rect) in panes {
            let cols = (((rect.w - 2.0 * pad).max(cell_w)) / cell_w)
                .floor()
                .max(1.0) as usize;
            let rows = (((rect.h - 2.0 * pad).max(cell_h)) / cell_h)
                .floor()
                .max(1.0) as usize;
            let screen_px = (
                (cols as f32 * cell_w).round() as u32,
                (rows as f32 * cell_h).round() as u32,
            );
            let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
                continue;
            };
            let tab = &mut self.tabs[index];
            let dims_changed = tab.terminal.cols != cols || tab.terminal.rows != rows;
            tab.terminal.cell_px = cell_px;
            tab.terminal.screen_px = screen_px;
            if dims_changed {
                tab.terminal.resize(cols, rows);
                tab.selection = None;
                if index == self.active {
                    active_dims_changed = true;
                }
            }
            let desired = (
                cols as u16,
                rows as u16,
                screen_px.0.min(u16::MAX as u32) as u16,
                screen_px.1.min(u16::MAX as u32) as u16,
            );
            if let Some(pty_id) = tab.pty {
                if tab.pty_size != desired {
                    #[cfg(target_os = "android")]
                    {
                        let _ = pty_id;
                        let pending_dims =
                            tab.pending_resize.map(|(_, c, r, pw, ph)| (c, r, pw, ph));
                        if pending_dims != Some(desired) {
                            tab.pending_resize = Some((
                                Instant::now() + RESIZE_DEBOUNCE,
                                desired.0,
                                desired.1,
                                desired.2,
                                desired.3,
                            ));
                        }
                    }
                    #[cfg(not(target_os = "android"))]
                    {
                        let _ = self
                            .pty
                            .resize(pty_id, desired.0, desired.1, desired.2, desired.3);
                        tab.pty_size = desired;
                    }
                }
            }
            if index == self.active {
                active_geom = Some((rect, cols, rows));
            }
        }
        if active_dims_changed {
            self.selection_drag = false;
            self.selection_drag_keep = false;
            self.selection_handle_drag = None;
            if self.search_open {
                self.recompute_search();
            }
            if self.hints_open {
                let matches = self
                    .tabs
                    .get(self.active)
                    .map(|tab| hints::scan_viewport(&tab.terminal))
                    .unwrap_or_default();
                self.hint_matches = matches;
                self.hint_picked = None;
                if self.hint_matches.is_empty() {
                    self.hints_open = false;
                    self.hint_filter.clear();
                }
            }
        }
        active_geom
    }

    pub(crate) fn flush_pending_resizes(&mut self, now: Instant) {
        let pty = &self.pty;
        for tab in &mut self.tabs {
            let Some((deadline, cols, rows, pw, ph)) = tab.pending_resize else {
                continue;
            };
            if now < deadline {
                continue;
            }
            tab.pending_resize = None;
            let Some(pty_id) = tab.pty else {
                continue;
            };
            let desired = (cols, rows, pw, ph);
            if tab.pty_size != desired {
                let _ = pty.resize(pty_id, cols, rows, pw, ph);
                tab.pty_size = desired;
            }
        }
    }

    pub(crate) fn selection_text(&self, tab: &Tab) -> Option<String> {
        selection_text_for(&tab.terminal, tab.selection)
    }

    pub(crate) fn copy_selection(&mut self) {
        let msg = messages(self.lang);
        let text = self
            .tabs
            .get(self.active)
            .and_then(|tab| self.selection_text(tab));
        if let Some(text) = text {
            if self.clipboard_store(text) {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.selection = None;
                }
                self.show_toast(msg.copied, false);
                self.request_redraw();
            } else {
                self.show_toast(msg.copy_failed, true);
            }
        } else {
            self.show_toast(msg.nothing_to_copy, true);
        }
    }

    pub(crate) fn select_all(&mut self) {
        let range = self
            .tabs
            .get(self.active)
            .and_then(|tab| select_all_range(&tab.terminal));
        if let Some(selection) = range {
            if let Some(tab) = self.tabs.get_mut(self.active) {
                tab.selection = Some(selection);
            }
            self.request_redraw();
        }
    }

    pub(crate) fn paste_into_terminal(&mut self) {
        let msg = messages(self.lang);
        let Some(text) = self.clipboard_fetch() else {
            self.show_toast(msg.clipboard_empty, true);
            return;
        };
        if text.is_empty() {
            self.show_toast(msg.clipboard_empty, true);
            return;
        }
        let bracketed = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.terminal.bracketed_paste);
        if self.config.confirm_paste && is_unsafe_paste(&text, bracketed) {
            self.pending_paste = Some(text);
            self.set_soft_keyboard(false);
            self.request_redraw();
            return;
        }
        self.paste_text(&text);
    }

    pub(crate) fn paste_text(&mut self, text: &str) {
        let normalized = normalize_paste(text);
        let bracketed = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.terminal.bracketed_paste);
        let mut bytes = Vec::new();
        if bracketed {
            bytes.extend_from_slice(b"\x1b[200~");
        }
        bytes.extend_from_slice(normalized.as_bytes());
        if bracketed {
            bytes.extend_from_slice(b"\x1b[201~");
        }
        self.send_active(&bytes);
        self.last_input = Instant::now();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = None;
        }
        self.request_redraw();
    }

    pub(crate) fn confirm_paste(&mut self) {
        if let Some(text) = self.pending_paste.take() {
            self.paste_text(&text);
        }
        self.request_redraw();
    }

    pub(crate) fn cancel_paste(&mut self) {
        self.pending_paste = None;
        self.request_redraw();
    }

    pub(crate) fn action_pressed(&self, action: &str, binding: &str) -> bool {
        if binding.is_empty() {
            return false;
        }
        let Some(value) = self.config.keybindings.get(action) else {
            return false;
        };
        let configured = normalize_shortcut(value);
        if configured.is_empty() {
            return false;
        }
        if configured == binding {
            return true;
        }
        // Classic terminal copy/paste bindings for hardware keyboards.
        if matches!(
            (action, binding),
            ("copy", "ctrl+insert") | ("paste", "shift+insert")
        ) {
            return true;
        }
        // Ctrl++ is typed as Ctrl+Shift+= on most layouts; treat it as the
        // same zoom shortcut as Ctrl+=.
        action == "zoom_in" && canonical_plus(&configured) == canonical_plus(binding)
    }

    pub(crate) fn set_font_size(&mut self, size: f32) {
        let next = size.round().clamp(10.0, 22.0);
        if (self.config.font_size - next).abs() > f32::EPSILON {
            self.config.font_size = next;
            self.apply_config();
            self.schedule_save();
        }
    }

    pub(crate) fn zoom_font(&mut self, delta: f32) {
        self.set_font_size(self.config.font_size + delta);
    }

    pub(crate) fn drop_paths(&mut self, paths: Vec<String>) {
        let paths: Vec<String> = paths
            .into_iter()
            .filter(|path| !path.is_empty() && !path.contains('\0'))
            .collect();
        if paths.is_empty() {
            return;
        }
        let mut text = String::new();
        for path in paths {
            text.push_str(&shell_quote_path(std::path::Path::new(&path)));
            text.push(' ');
        }
        self.paste_text(&text);
    }

    pub(crate) fn clear_scrollback(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.terminal.feed(b"\x1b[3J");
            tab.terminal.scroll_offset = 0;
            tab.selection = None;
        }
        if self.search_open {
            self.recompute_search();
        }
        self.request_redraw();
    }

    pub(crate) fn execute_palette(&mut self, id: &str) {
        match id {
            "new_tab" => self.add_tab(),
            "close_pane" => {
                if self.tabs.len() > 1
                    || self
                        .active_group()
                        .is_some_and(|g| self.split_trees.contains_key(&g))
                {
                    self.close_tab(self.active);
                }
            }
            "split_right" => self.split_pane(SplitAxis::Columns),
            "split_down" => self.split_pane(SplitAxis::Rows),
            "search" => self.toggle_search(),
            "palette" => self.open_palette(),
            "settings" => self.toggle_settings(),
            "clear" => self.clear_scrollback(),
            "theme_next" => self.cycle_theme(1),
            "theme_prev" => self.cycle_theme(-1),
            "zoom_in" => self.zoom_font(1.0),
            "zoom_out" => self.zoom_font(-1.0),
            "zoom_reset" => self.set_font_size(self.presets.defaults.font_size),
            "font_next" => {
                if !cfg!(target_os = "android") {
                    const FONTS: [&str; 3] =
                        ["JetBrainsMono Nerd Font", "JetBrains Mono", "monospace"];
                    let current = self.config.font_family.as_str();
                    let next = match FONTS.iter().position(|f| *f == current) {
                        Some(i) => FONTS[(i + 1) % FONTS.len()],
                        None => "JetBrainsMono Nerd Font",
                    };
                    self.config.font_family = next.to_string();
                    self.apply_config();
                    self.schedule_save();
                }
            }
            "paste" => self.paste_into_terminal(),
            "copy" => self.copy_selection(),
            "select_all" => self.select_all(),
            "focus_left" => self.focus_pane_dir(-1, 0),
            "focus_right" => self.focus_pane_dir(1, 0),
            "focus_up" => self.focus_pane_dir(0, -1),
            "focus_down" => self.focus_pane_dir(0, 1),
            "prompt_prev" => self.jump_prompt(-1),
            "prompt_next" => self.jump_prompt(1),
            "copy_last_output" => self.copy_last_output(),
            "jump_prev_error" => self.jump_error(-1),
            "jump_next_error" => self.jump_error(1),
            "open_last_output_pager" => self.open_last_output_pager(),
            "new_tab_profile" => {
                self.reload_profiles();
                if let Some(profile) = self.next_profile() {
                    self.add_tab_with_profile(&profile);
                } else {
                    self.show_toast(messages(self.lang).no_profiles, true);
                }
            }
            "switch_profile" => {
                self.reload_profiles();
                if let Some(profile) = self.next_profile() {
                    if let Some(id) = self.tabs.get(self.active).map(|tab| tab.id) {
                        self.apply_profile_config(&profile);
                        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                            tab.profile_name = profile.name.clone();
                            tab.bell_mode = profile.bell_mode;
                            tab.terminal.set_scrollback_limit(profile.scrollback_limit);
                            tab.tab_color = profile
                                .tab_color
                                .as_deref()
                                .and_then(parse_hex_color)
                                .or(tab.tab_color);
                        }
                        self.show_toast(
                            fmt_arg(messages(self.lang).profile_switched, &profile.name),
                            false,
                        );
                    }
                } else {
                    self.show_toast(messages(self.lang).no_profiles, true);
                }
            }
            "toggle_read_only" => self.toggle_read_only(),
            "rename_tab" => {
                self.palette_open = true;
                self.palette_rename = true;
                self.palette_query.clear();
                self.palette_filtered.clear();
                self.palette_selected = 0;
                self.ui.palette_scroll = 0;
                #[cfg(target_os = "android")]
                self.set_soft_keyboard(true);
            }
            "set_tab_color" => self.cycle_tab_color(),
            "close_other_tabs" => self.close_other_tabs(),
            "detach_pane_to_tab" => self.detach_pane_to_tab(),
            "monitor_activity" => {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.monitor_activity = !tab.monitor_activity;
                    if !tab.monitor_activity {
                        tab.has_unread_activity = false;
                    }
                }
            }
            "monitor_finish" => {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.monitor_finish = !tab.monitor_finish;
                }
            }
            "monitor_silence" => {
                let next = self
                    .tabs
                    .get(self.active)
                    .and_then(|tab| next_silence_monitor(tab.monitor_silence_secs));
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.monitor_silence_secs = next;
                    tab.silence_notified = false;
                    if next.is_some() {
                        tab.last_output_at = Instant::now();
                    }
                }
                let msg = messages(self.lang);
                let message = match next {
                    Some(secs) => fmt_arg(
                        msg.silence_monitor_on,
                        &fmt_num(self.lang, &secs.to_string()),
                    ),
                    None => msg.silence_monitor_off.to_string(),
                };
                self.show_toast(&message, false);
            }
            "toggle_broadcast" => {
                self.broadcast = match self.broadcast {
                    BroadcastMode::Off => BroadcastMode::AllTabs,
                    _ => BroadcastMode::Off,
                };
            }
            "toggle_pane_zoom" => self.toggle_pane_zoom(),
            "equalize_splits" => self.equalize_splits(),
            "rotate_split" => self.rotate_split(),
            "swap_pane_next" => self.swap_pane_next(),
            "toggle_block_selection" => self.toggle_block_selection(),
            "hints" => self.open_hints(),
            "export_txt" => self.export_active_scrollback(ExportFormat::Txt),
            "export_html" => self.export_active_scrollback(ExportFormat::Html),
            "snippets" => self.open_list(ListMode::Snippets),
            "ssh_manager" => self.open_list(ListMode::SshHosts),
            "unicode_picker" => self.open_list(ListMode::Unicode),
            _ => {}
        }
        self.request_redraw();
    }

    pub(crate) fn cycle_theme(&mut self, dir: i32) {
        if COLOR_THEMES.is_empty() {
            return;
        }
        let current = COLOR_THEMES
            .iter()
            .position(|t| *t == self.config.theme)
            .unwrap_or(0) as i32;
        let next = (current + dir).rem_euclid(COLOR_THEMES.len() as i32) as usize;
        self.config.theme = COLOR_THEMES[next].to_string();
        self.apply_config();
        self.schedule_save();
    }

    pub(crate) fn split_pane(&mut self, axis: SplitAxis) {
        let _ = self.split_pane_with_profile(axis, None);
    }

    pub(crate) fn split_pane_with_profile(
        &mut self,
        axis: SplitAxis,
        profile: Option<&Profile>,
    ) -> Option<usize> {
        let active_tab = self.tabs.get(self.active)?;
        let active_id = active_tab.id;
        let group = active_tab.group;
        let cwd = active_tab.cwd.clone();
        let (cols, rows) =
            split_pane_size(active_tab.terminal.cols, active_tab.terminal.rows, axis);
        let cwd_opt = if darky_core::pty::cwd_exists(&cwd) {
            Some(cwd)
        } else {
            None
        };
        // Create a new pane in the same tab group with the same directory.
        let new_index = match profile {
            Some(profile) => self.add_tab_at_profile(
                cwd_opt.as_deref(),
                cols.max(2),
                rows.max(2),
                group,
                false,
                Some(profile),
            )?,
            None => self.add_tab_at(cwd_opt.as_deref(), cols.max(2), rows.max(2), group, false)?,
        };
        let new_id = self.tabs[new_index].id;
        let replacement = SplitNode::Split {
            axis,
            ratio: 0.5,
            first: Box::new(SplitNode::Leaf { tab: active_id }),
            second: Box::new(SplitNode::Leaf { tab: new_id }),
        };
        match self.split_trees.get_mut(&group) {
            Some(tree) if tree.contains(active_id) => {
                tree.replace_leaf(active_id, replacement);
            }
            _ => {
                self.split_trees.insert(group, replacement);
            }
        }
        self.active = new_index;
        self.group_focus.insert(group, new_id);
        self.zoomed_groups.remove(&group);
        self.save_session();
        self.request_redraw();
        Some(new_index)
    }

    pub(crate) fn focus_pane_dir(&mut self, dx: i32, dy: i32) {
        if self.last_panes.len() < 2 {
            return;
        }
        let Some(&(active_id, active_rect)) = self
            .tabs
            .get(self.active)
            .and_then(|tab| self.last_panes.iter().find(|(id, _)| *id == tab.id))
        else {
            return;
        };
        let (acx, acy) = (active_rect.center_x(), active_rect.center_y());
        let mut best: Option<(usize, f32)> = None;
        for &(tab_id, rect) in &self.last_panes {
            if tab_id == active_id {
                continue;
            }
            let (cx, cy) = (rect.center_x(), rect.center_y());
            let ok = match (dx, dy) {
                (1, 0) => cx > acx + 4.0 && (cy - acy).abs() < rect.h * 0.75,
                (-1, 0) => cx < acx - 4.0 && (cy - acy).abs() < rect.h * 0.75,
                (0, 1) => cy > acy + 4.0 && (cx - acx).abs() < rect.w * 0.75,
                (0, -1) => cy < acy - 4.0 && (cx - acx).abs() < rect.w * 0.75,
                _ => false,
            };
            if ok {
                let dist = (cx - acx).abs() + (cy - acy).abs();
                if best.is_none_or(|(_, d)| dist < d) {
                    best = Some((tab_id, dist));
                }
            }
        }
        if let Some((tab_id, _)) = best {
            if let Some(index) = self.tabs.iter().position(|t| t.id == tab_id) {
                self.select_tab(index);
            }
        }
    }

    pub(crate) fn jump_prompt(&mut self, dir: i32) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let term = &mut tab.terminal;
        if term.alt_active() {
            return;
        }
        let top_abs = term
            .scrolled_lines
            .saturating_sub(term.scroll_offset as u64);
        // At scroll offset 0 any marker past the live-screen base maps to
        // offset 0 again; capping the forward search prevents re-selecting
        // the same marker forever.
        let max_forward = if term.scroll_offset == 0 {
            term.scrolled_lines
        } else {
            u64::MAX
        };
        let Some(target) = select_jump_target(
            term.prompt_markers.iter().copied(),
            top_abs,
            max_forward,
            dir,
        ) else {
            return;
        };
        let offset = term.scrolled_lines.saturating_sub(target) as usize;
        term.scroll_offset = offset.min(term.max_scroll_offset());
        self.request_redraw();
    }

    pub(crate) fn jump_error(&mut self, dir: i32) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let term = &mut tab.terminal;
        if term.alt_active() {
            return;
        }
        let top_abs = term
            .scrolled_lines
            .saturating_sub(term.scroll_offset as u64);
        let max_forward = if term.scroll_offset == 0 {
            term.scrolled_lines
        } else {
            u64::MAX
        };
        let Some(target) = error_jump_target(term.shell_marks(), top_abs, max_forward, dir) else {
            self.show_toast(messages(self.lang).no_error_mark, true);
            return;
        };
        let offset = term.scrolled_lines.saturating_sub(target) as usize;
        term.scroll_offset = offset.min(term.max_scroll_offset());
        self.request_redraw();
    }

    pub(crate) fn copy_last_output(&mut self) {
        let msg = messages(self.lang);
        let text = self
            .tabs
            .get(self.active)
            .and_then(|tab| last_output_text(&tab.terminal));
        let Some(text) = text else {
            self.show_toast(msg.no_last_output, true);
            return;
        };
        if self.clipboard_store(text) {
            self.show_toast(msg.last_output_copied, false);
        } else {
            self.show_toast(msg.copy_failed, true);
        }
    }

    pub(crate) fn open_last_output_pager(&mut self) {
        let msg = messages(self.lang);
        let Some(text) = self
            .tabs
            .get(self.active)
            .and_then(|tab| last_output_text(&tab.terminal))
        else {
            self.show_toast(msg.no_last_output, true);
            return;
        };
        let guest_path = pager_output_guest_path();
        let host_path = darky_core::pty::guest_to_host(&guest_path);
        if let Some(parent) = host_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(err) = std::fs::write(&host_path, text.as_bytes()) {
            eprintln!("darky: could not write pager output: {err}");
            self.show_toast(msg.pager_failed, true);
            return;
        }
        let profile = pager_profile(&guest_path);
        if self
            .split_pane_with_profile(SplitAxis::Columns, Some(&profile))
            .is_none()
        {
            let _ = std::fs::remove_file(&host_path);
        }
    }

    pub(crate) fn select_command_output_at(&mut self, x: f32, y: f32) -> bool {
        let Some((view_row, col)) = self.grid_cell(x, y) else {
            return false;
        };
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return false;
        };
        let clicked = tab.terminal.absolute_row(view_row) as i64;
        let Some((start, end)) = command_output_range(tab.terminal.shell_marks(), clicked) else {
            return false;
        };
        let max_col = tab.terminal.cols.saturating_sub(1);
        tab.selection = Some(Selection {
            anchor: (start as usize, 0),
            head: (end.saturating_sub(1) as usize, max_col),
            mode: SelectionMode::Linear,
        });
        let _ = col;
        self.request_redraw();
        true
    }

    pub(crate) fn split_handle_at(&self, x: f32, y: f32) -> Option<SplitHandleUi> {
        let tol = 4.0 * self.ui_scale();
        self.last_handles.iter().find_map(|handle| {
            let r = handle.rect;
            let inside = if handle.columns {
                x >= r.x - tol && x <= r.right() + tol && y >= r.y && y <= r.bottom()
            } else {
                y >= r.y - tol && y <= r.bottom() + tol && x >= r.x && x <= r.right()
            };
            inside.then(|| handle.clone())
        })
    }

    pub(crate) fn apply_split_drag(&mut self, x: f32, y: f32) {
        let Some(drag) = self.split_drag.clone() else {
            return;
        };
        let gap = 2.0 * self.ui_scale();
        let ratio = match drag.axis {
            SplitAxis::Columns => (x - drag.area.x - gap * 0.5) / (drag.area.w - gap).max(1.0),
            SplitAxis::Rows => (y - drag.area.y - gap * 0.5) / (drag.area.h - gap).max(1.0),
        };
        if let Some(group) = self.active_group() {
            if let Some(tree) = self.split_trees.get_mut(&group) {
                tree.set_ratio(&drag.path, ratio);
                self.request_redraw();
            }
        }
    }

    /// Build the grid geometry of the currently active pane from the last
    /// rendered pane rects, so wheel/mouse events handled right after a focus
    /// switch (before the next frame rebuilds `ui.grid`) map to the right cell.
    pub(crate) fn active_pane_grid(&self) -> Option<GridGeom> {
        let tab = self.tabs.get(self.active)?;
        let (_, rect) = self.last_panes.iter().find(|(id, _)| *id == tab.id)?;
        Some(GridGeom {
            origin_x: rect.x + self.last_pad,
            origin_y: rect.y + self.last_pad,
            cell_w: self.last_cell_w.max(1.0),
            cell_h: self.last_cell_h.max(1.0),
            cols: tab.terminal.cols,
            rows: tab.terminal.rows,
            clip: *rect,
        })
    }

    pub(crate) fn focus_pane_at(&mut self, x: f32, y: f32) -> bool {
        if self.last_panes.len() < 2 {
            return false;
        }
        let Some((tab_id, _)) = self
            .last_panes
            .iter()
            .find(|(_, rect)| rect.contains(x, y))
            .copied()
        else {
            return false;
        };
        let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
            return false;
        };
        if index == self.active {
            return false;
        }
        self.select_tab(index);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resizing_refreshes_open_hints_and_clears_stale_pick() {
        let mut app = App::new_for_test();
        let mut tab = crate::test_tab(1, 1);
        tab.terminal = Terminal::new(20, 10, 100);
        let urls: String = (1..=12)
            .map(|i| format!("https://e.co/{i}"))
            .collect::<Vec<_>>()
            .join("\r\n");
        tab.terminal.feed(urls.as_bytes());
        app.tabs.push(tab);
        app.active = 0;
        app.open_hints();
        assert!(app.hints_open);
        assert_eq!(app.hint_matches.len(), 10);
        app.hint_filter = "a".to_string();
        app.hint_picked = Some(0);

        let layout = crate::Layout {
            scale: 1.0,
            width: 160.0,
            height: 320.0,
            insets: Insets::default(),
            topbar_h: 40.0,
            titlebar_h: 20.0,
            toolbar_h: 20.0,
            settings_overlay: false,
            panel: None,
            term: Rect::new(0.0, 40.0, 160.0, 280.0),
            font_px: 14.0,
            pad: 0.0,
            cell_w: 8.0,
            cell_h: 8.0,
            rtl: false,
            corner_radius: 0.0,
            bg_alpha: 1.0,
            mobile: false,
            keybar: Rect::new(0.0, 320.0, 160.0, 0.0),
        };
        app.resize_panes(
            &[(app.tabs[0].id, Rect::new(0.0, 0.0, 160.0, 280.0))],
            &layout,
        );
        assert_eq!(app.tabs[0].terminal.rows, 35);
        assert_eq!(app.hint_filter, "a");
        assert!(app.hint_picked.is_none());
        assert_eq!(app.hint_matches.len(), 12);
    }

    #[test]
    fn pager_profile_uses_unique_file_and_fallback_shell() {
        let first = pager_output_guest_path();
        let second = pager_output_guest_path();
        assert_ne!(first, second);
        assert!(first.starts_with("/tmp/darky-output-"));
        assert!(first.ends_with(".txt"));

        let profile = pager_profile(&first);
        assert!(profile.name.is_empty());
        let argv = profile.command.expect("pager command");
        assert_eq!(argv[0], "/bin/sh");
        assert_eq!(argv[1], "-c");
        assert!(argv[2].contains("less -R"));
        assert!(argv[2].contains("more"));
        assert!(argv[2].contains("cat"));
        assert_eq!(argv.last().map(String::as_str), Some(first.as_str()));
    }
}
