use crate::*;

impl App {
    pub(crate) fn recompute_search(&mut self) {
        self.search_matches.clear();
        if self.search_query.is_empty() {
            self.search_current = 0;
            return;
        }
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        self.search_matches = search_terminal_with(
            &tab.terminal,
            &self.search_query,
            self.search_case,
            self.search_regex,
            self.search_whole_word,
        );
        // Start at the most recent match (closest to the prompt).
        self.search_current = self.search_matches.len().saturating_sub(1);
        if !self.search_matches.is_empty() {
            self.jump_to_search_match();
        }
    }

    pub(crate) fn jump_to_search_match(&mut self) {
        let Some(m) = self
            .search_matches
            .get(self.search_current)
            .copied()
            .or_else(|| self.search_matches.first().copied())
        else {
            return;
        };
        if let Some(tab) = self.tabs.get_mut(self.active) {
            let term = &mut tab.terminal;
            if term.alt_active() {
                term.scroll_offset = 0;
            } else {
                let rows = term.rows.max(1) as u64;
                let want_top = m.abs_row.saturating_sub(rows / 2);
                let offset = term.scrolled_lines.saturating_sub(want_top);
                let offset = (offset as usize).min(term.max_scroll_offset());
                term.scroll_offset = offset;
            }
        }
        self.request_redraw();
    }

    pub(crate) fn step_search(&mut self, forward: bool) {
        if self.search_matches.is_empty() {
            return;
        }
        let n = self.search_matches.len();
        self.search_current = if forward {
            (self.search_current + 1) % n
        } else {
            (self.search_current + n - 1) % n
        };
        self.jump_to_search_match();
    }

    pub(crate) fn toggle_search(&mut self) {
        self.search_open = !self.search_open;
        self.palette_open = false;
        self.palette_rename = false;
        self.hints_open = false;
        self.hint_matches.clear();
        self.hint_filter.clear();
        self.hint_picked = None;
        self.list_mode = None;
        self.list_entries.clear();
        self.ui.tab_list_open = false;
        self.ui.preedit.clear();
        self.pending_paste = None;
        if !self.search_open {
            self.search_query.clear();
            self.search_matches.clear();
            self.search_current = 0;
        }
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(self.search_open);
        self.request_redraw();
    }

    pub(crate) fn handle_search_key(&mut self, event: &KeyEvent) {
        let pk = match event.physical_key {
            PhysicalKey::Code(code) => Some(code),
            PhysicalKey::Unidentified(_) => None,
        };
        let mods = self.modifiers;
        let binding = shortcut_name(event, mods);
        if self.action_pressed("search", &binding) {
            self.toggle_search();
            return;
        }
        if self.action_pressed("palette", &binding) {
            self.search_open = false;
            self.open_palette();
            return;
        }
        if mods.control_key() && pk == Some(KeyCode::KeyV) {
            if let Some(text) = self.clipboard_fetch() {
                let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
                if !filtered.is_empty() {
                    self.search_query.push_str(&filtered);
                    self.recompute_search();
                    self.request_redraw();
                }
            }
            return;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                self.toggle_search();
                return;
            }
            Key::Named(NamedKey::Enter) => {
                self.step_search(!mods.shift_key());
                return;
            }
            Key::Named(NamedKey::Backspace) => {
                if self.search_query.pop().is_some() {
                    self.recompute_search();
                }
                self.request_redraw();
                return;
            }
            _ => {}
        }
        if mods.control_key() && pk == Some(KeyCode::KeyF) {
            self.search_case = !self.search_case;
            self.recompute_search();
            self.request_redraw();
            return;
        }
        if mods.alt_key() && pk == Some(KeyCode::KeyR) {
            self.search_regex = !self.search_regex;
            self.recompute_search();
            self.request_redraw();
            return;
        }
        if mods.alt_key() && pk == Some(KeyCode::KeyW) {
            self.search_whole_word = !self.search_whole_word;
            self.recompute_search();
            self.request_redraw();
            return;
        }
        let Some(text) = &event.text else {
            return;
        };
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if !filtered.is_empty() {
            self.search_query.push_str(&filtered);
            self.recompute_search();
            self.request_redraw();
        }
    }

    pub(crate) fn ensure_palette_selection_visible(&mut self) {
        let visible = self.ui.palette_visible.max(1);
        self.ui.palette_scroll = scroll_selection_into_view(
            self.ui.palette_scroll,
            self.palette_selected,
            visible,
            self.palette_filtered.len(),
        );
    }

    pub(crate) fn ensure_list_selection_visible(&mut self) {
        let visible = self.ui.list_visible.max(1);
        self.ui.list_scroll = scroll_selection_into_view(
            self.ui.list_scroll,
            self.list_selected,
            visible,
            self.list_entries.len(),
        );
    }

    pub(crate) fn refresh_palette(&mut self) {
        if self.palette_rename {
            self.palette_filtered.clear();
            self.palette_selected = 0;
            self.ui.palette_scroll = 0;
            return;
        }
        let needle = self.palette_query.to_lowercase();
        let lang = self.lang;
        self.palette_filtered = Self::PALETTE_COMMANDS
            .iter()
            .copied()
            .filter(|cmd| !(cfg!(target_os = "android") && cmd.id == "font_next"))
            .map(|mut cmd| {
                if let Some(label) = i18n::palette_label(lang, cmd.id) {
                    cmd.label = label;
                }
                cmd
            })
            .filter(|cmd| {
                needle.is_empty()
                    || cmd.label.to_lowercase().contains(&needle)
                    || cmd.id.contains(&needle)
            })
            .collect();
        if self.palette_filtered.is_empty() {
            self.palette_selected = 0;
        } else {
            self.palette_selected = self.palette_selected.min(self.palette_filtered.len() - 1);
        }
        self.ui.palette_scroll = 0;
        self.ensure_palette_selection_visible();
    }

    pub(crate) fn open_palette(&mut self) {
        self.ui.tab_list_open = false;
        self.palette_open = true;
        self.palette_rename = false;
        self.search_open = false;
        self.pending_paste = None;
        self.hints_open = false;
        self.hint_matches.clear();
        self.hint_filter.clear();
        self.hint_picked = None;
        self.list_mode = None;
        self.list_query.clear();
        self.list_entries.clear();
        self.list_selected = 0;
        self.palette_query.clear();
        self.palette_selected = 0;
        self.ui.palette_scroll = 0;
        self.ui.palette_visible = 0;
        self.refresh_palette();
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(true);
        self.request_redraw();
    }

    pub(crate) fn close_palette(&mut self) {
        self.palette_open = false;
        self.palette_rename = false;
        self.palette_query.clear();
        self.ui.palette_scroll = 0;
        self.ui.palette_visible = 0;
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(false);
        self.request_redraw();
    }

    pub(crate) fn handle_palette_key(&mut self, event: &KeyEvent) {
        let pk = match event.physical_key {
            PhysicalKey::Code(code) => Some(code),
            PhysicalKey::Unidentified(_) => None,
        };
        let binding = shortcut_name(event, self.modifiers);
        if self.action_pressed("palette", &binding) {
            self.close_palette();
            return;
        }
        if self.action_pressed("search", &binding) {
            self.close_palette();
            self.toggle_search();
            return;
        }
        if self.modifiers.control_key() && pk == Some(KeyCode::KeyV) {
            if let Some(text) = self.clipboard_fetch() {
                let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
                if !filtered.is_empty() {
                    self.palette_query.push_str(&filtered);
                    self.palette_selected = 0;
                    self.refresh_palette();
                    self.request_redraw();
                }
            }
            return;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                self.close_palette();
                return;
            }
            Key::Named(NamedKey::Enter) => {
                if self.palette_rename {
                    let name = std::mem::take(&mut self.palette_query);
                    self.close_palette();
                    self.rename_active_tab(Some(&name));
                    return;
                }
                if let Some(cmd) = self.palette_filtered.get(self.palette_selected).copied() {
                    self.close_palette();
                    self.execute_palette(cmd.id);
                }
                return;
            }
            Key::Named(NamedKey::Backspace) => {
                if self.palette_query.pop().is_some() {
                    self.palette_selected = 0;
                    self.refresh_palette();
                }
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::ArrowUp) => {
                let n = self.palette_filtered.len();
                if n > 0 {
                    self.palette_selected = (self.palette_selected + n - 1) % n;
                    self.ensure_palette_selection_visible();
                }
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::ArrowDown) => {
                let n = self.palette_filtered.len();
                if n > 0 {
                    self.palette_selected = (self.palette_selected + 1) % n;
                    self.ensure_palette_selection_visible();
                }
                self.request_redraw();
                return;
            }
            _ => {}
        }
        if pk == Some(KeyCode::KeyN) && self.modifiers.control_key() {
            let n = self.palette_filtered.len();
            if n > 0 {
                self.palette_selected = (self.palette_selected + 1) % n;
                self.ensure_palette_selection_visible();
                self.request_redraw();
            }
            return;
        }
        if pk == Some(KeyCode::KeyP) && self.modifiers.control_key() {
            let n = self.palette_filtered.len();
            if n > 0 {
                self.palette_selected = (self.palette_selected + n - 1) % n;
                self.ensure_palette_selection_visible();
                self.request_redraw();
            }
            return;
        }
        let Some(text) = &event.text else {
            return;
        };
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if !filtered.is_empty() {
            self.palette_query.push_str(&filtered);
            self.palette_selected = 0;
            if !self.palette_rename {
                self.refresh_palette();
            }
            self.request_redraw();
        }
    }

    pub(crate) fn open_hints(&mut self) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let matches = hints::scan_viewport(&tab.terminal);
        self.palette_open = false;
        self.palette_rename = false;
        self.palette_query.clear();
        self.search_open = false;
        self.list_mode = None;
        self.list_entries.clear();
        self.hint_filter.clear();
        self.hint_picked = None;
        self.hint_matches = matches;
        self.hints_open = !self.hint_matches.is_empty();
        if self.hints_open {
            #[cfg(target_os = "android")]
            self.set_soft_keyboard(false);
        } else {
            self.show_toast(messages(self.lang).no_hints, true);
        }
        self.request_redraw();
    }

    pub(crate) fn close_hints(&mut self) {
        if !self.hints_open && self.hint_matches.is_empty() && self.hint_filter.is_empty() {
            return;
        }
        self.hints_open = false;
        self.hint_matches.clear();
        self.hint_filter.clear();
        self.hint_picked = None;
        self.request_redraw();
    }

    pub(crate) fn refresh_hint_pick(&mut self) {
        self.hint_picked = hint_pick_for(&self.hint_matches, &self.hint_filter, self.hint_picked);
    }

    pub(crate) fn hint_target_index(&self) -> Option<usize> {
        hint_target_for(&self.hint_matches, &self.hint_filter, self.hint_picked)
    }

    pub(crate) fn select_hint_range(&mut self, index: usize) {
        let Some(hint) = self.hint_matches.get(index).cloned() else {
            return;
        };
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = Some(hint.selection());
        }
    }

    pub(crate) fn open_hint(&mut self, index: usize) {
        let Some(hint) = self.hint_matches.get(index).cloned() else {
            return;
        };
        self.select_hint_range(index);
        match hint.kind {
            hints::HintKind::Url | hints::HintKind::Hyperlink => open_terminal_url(&hint.value),
            hints::HintKind::Path
            | hints::HintKind::Hash
            | hints::HintKind::Ipv4
            | hints::HintKind::Ipv6
            | hints::HintKind::Line => self.paste_text(&hint.value),
        }
        self.close_hints();
    }

    pub(crate) fn copy_hint(&mut self, index: usize) {
        let Some(hint) = self.hint_matches.get(index).cloned() else {
            return;
        };
        let msg = messages(self.lang);
        self.select_hint_range(index);
        if self.clipboard_store(hint.value.clone()) {
            self.show_toast(msg.copied, false);
        } else {
            self.show_toast(msg.copy_failed, true);
        }
        self.close_hints();
    }

    pub(crate) fn paste_hint(&mut self, index: usize) {
        let Some(hint) = self.hint_matches.get(index).cloned() else {
            return;
        };
        self.select_hint_range(index);
        self.paste_text(&hint.value);
        self.close_hints();
    }

    pub(crate) fn handle_hints_key(&mut self, event: &KeyEvent) {
        let pk = match event.physical_key {
            PhysicalKey::Code(code) => Some(code),
            PhysicalKey::Unidentified(_) => None,
        };
        let binding = shortcut_name(event, self.modifiers);
        if self.action_pressed("hints", &binding) {
            self.close_hints();
            return;
        }
        if self.modifiers.control_key() && pk == Some(KeyCode::KeyV) {
            if let Some(text) = self.clipboard_fetch() {
                let filtered: String = text
                    .chars()
                    .filter(|c| !c.is_control())
                    .flat_map(char::to_lowercase)
                    .collect();
                if !filtered.is_empty() {
                    self.hint_filter.push_str(&filtered);
                    self.refresh_hint_pick();
                    self.request_redraw();
                }
            }
            return;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                self.close_hints();
                return;
            }
            Key::Named(NamedKey::Enter) => {
                if let Some(index) = self.hint_target_index() {
                    if self.modifiers.shift_key() {
                        self.copy_hint(index);
                    } else {
                        self.open_hint(index);
                    }
                }
                return;
            }
            Key::Named(NamedKey::Backspace) => {
                if self.hint_filter.pop().is_some() {
                    self.refresh_hint_pick();
                }
                self.request_redraw();
                return;
            }
            _ => {}
        }
        let Some(text) = &event.text else {
            return;
        };
        let filtered: String = text
            .chars()
            .filter(|c| !c.is_control())
            .flat_map(char::to_lowercase)
            .collect();
        if !filtered.is_empty() {
            self.hint_filter.push_str(&filtered);
            self.refresh_hint_pick();
            self.request_redraw();
        }
    }

    pub(crate) fn open_list(&mut self, mode: ListMode) {
        self.palette_open = false;
        self.palette_rename = false;
        self.palette_query.clear();
        self.search_open = false;
        self.hints_open = false;
        self.hint_matches.clear();
        self.hint_filter.clear();
        self.hint_picked = None;
        self.list_mode = Some(mode);
        self.list_query.clear();
        self.list_selected = 0;
        self.ui.list_scroll = 0;
        self.ui.list_visible = 0;
        self.refresh_list_entries();
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(true);
        self.request_redraw();
    }

    pub(crate) fn close_list(&mut self) {
        if self.list_mode.is_none() {
            return;
        }
        self.list_mode = None;
        self.list_query.clear();
        self.list_entries.clear();
        self.list_selected = 0;
        self.ui.list_scroll = 0;
        self.ui.list_visible = 0;
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(false);
        self.request_redraw();
    }

    pub(crate) fn refresh_list_entries(&mut self) {
        let Some(mode) = self.list_mode else {
            self.list_entries.clear();
            self.ui.list_scroll = 0;
            return;
        };
        let (data, ssh_config_hosts) = match mode {
            ListMode::Snippets => (snippets::load_snippets(), Vec::new()),
            ListMode::SshHosts => (snippets::load_snippets(), snippets::load_ssh_hosts()),
            ListMode::Unicode => (snippets::SnippetsFile::default(), Vec::new()),
        };
        self.list_entries = list_entries_for(mode, &self.list_query, &data, &ssh_config_hosts);
        if self.list_entries.is_empty() {
            self.list_selected = 0;
        } else {
            self.list_selected = self.list_selected.min(self.list_entries.len() - 1);
        }
        self.ui.list_scroll = 0;
        self.ensure_list_selection_visible();
    }

    pub(crate) fn handle_list_key(&mut self, event: &KeyEvent) {
        let pk = match event.physical_key {
            PhysicalKey::Code(code) => Some(code),
            PhysicalKey::Unidentified(_) => None,
        };
        if self.modifiers.control_key() && pk == Some(KeyCode::KeyV) {
            if let Some(text) = self.clipboard_fetch() {
                let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
                if !filtered.is_empty() {
                    self.list_query.push_str(&filtered);
                    self.list_selected = 0;
                    self.refresh_list_entries();
                    self.request_redraw();
                }
            }
            return;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                self.close_list();
                return;
            }
            Key::Named(NamedKey::Enter) => {
                let index = self.list_selected;
                let copy = self.modifiers.shift_key()
                    && self.list_mode == Some(ListMode::Unicode);
                self.activate_list_item_with(index, copy);
                return;
            }
            Key::Named(NamedKey::Backspace) => {
                if self.list_query.pop().is_some() {
                    self.list_selected = 0;
                    self.refresh_list_entries();
                }
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::ArrowUp) => {
                let n = self.list_entries.len();
                self.list_selected = list_selection_step(self.list_selected, n, -1);
                self.ensure_list_selection_visible();
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::ArrowDown) => {
                let n = self.list_entries.len();
                self.list_selected = list_selection_step(self.list_selected, n, 1);
                self.ensure_list_selection_visible();
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::PageUp) => {
                let n = self.list_entries.len();
                if n > 0 {
                    self.list_selected = self.list_selected.saturating_sub(8);
                }
                self.ensure_list_selection_visible();
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::PageDown) => {
                let n = self.list_entries.len();
                if n > 0 {
                    self.list_selected = (self.list_selected + 8).min(n - 1);
                }
                self.ensure_list_selection_visible();
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::Home) => {
                self.list_selected = 0;
                self.ensure_list_selection_visible();
                self.request_redraw();
                return;
            }
            Key::Named(NamedKey::End) => {
                self.list_selected = self.list_entries.len().saturating_sub(1);
                self.ensure_list_selection_visible();
                self.request_redraw();
                return;
            }
            _ => {}
        }
        if pk == Some(KeyCode::KeyU) && self.modifiers.control_key() {
            self.list_query.clear();
            self.list_selected = 0;
            self.refresh_list_entries();
            self.request_redraw();
            return;
        }
        let Some(text) = &event.text else {
            return;
        };
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if !filtered.is_empty() {
            self.list_query.push_str(&filtered);
            self.list_selected = 0;
            self.refresh_list_entries();
            self.request_redraw();
        }
    }

    pub(crate) fn send_command_input(&mut self, text: &str, enter: bool) {
        if text.is_empty() {
            return;
        }
        let mut bytes = text.as_bytes().to_vec();
        if enter {
            bytes.push(b'\r');
        }
        self.last_input = Instant::now();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = None;
        }
        self.send_active(&bytes);
        self.request_redraw();
    }

    pub(crate) fn open_ssh_host(&mut self, label: &str, argv: Vec<String>) {
        let (cols, rows) = new_tab_size(
            self.tabs
                .get(self.active)
                .map(|tab| (tab.terminal.cols, tab.terminal.rows)),
            self.last_cols,
            self.last_rows,
        );
        let group = self.next_group_id;
        self.next_group_id += 1;
        // Keep the SSH host label as display-only tab title; profile_name
        // stays empty so config updates (scrollback_lines, theme, etc.) still
        // apply to this tab like any other non-profile pane.
        let mut profile = Profile::new("");
        profile.command = Some(argv);
        let Some(index) =
            self.add_tab_at_profile(None, cols, rows, group, true, Some(&profile))
        else {
            return;
        };
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.custom_title = Some(label.to_string());
        }
        self.save_session();
        self.request_redraw();
    }

    pub(crate) fn activate_list_item(&mut self, index: usize) {
        self.activate_list_item_with(index, false);
    }

    pub(crate) fn activate_list_item_with(&mut self, index: usize, copy: bool) {
        let Some(mode) = self.list_mode else {
            return;
        };
        let entry = self
            .list_entries
            .get(index)
            .cloned()
            .or_else(|| {
                if mode == ListMode::Unicode && self.list_entries.is_empty() {
                    unicode_picker::resolve_glyph(&self.list_query).map(|glyph| ListEntry {
                        label: glyph.clone(),
                        sub: String::new(),
                        value: glyph,
                        auto_enter: false,
                        argv: None,
                    })
                } else {
                    None
                }
            });
        let Some(entry) = entry else {
            return;
        };
        self.close_list();
        match list_action(mode, &entry, copy) {
            ListAction::Send { text, enter } => self.send_command_input(&text, enter),
            ListAction::Ssh { label, argv } => self.open_ssh_host(&label, argv),
            ListAction::InsertGlyph(glyph) => self.send_glyph_input(&glyph),
            ListAction::CopyGlyph(glyph) => self.copy_glyph_input(&glyph),
        }
    }

    pub(crate) fn send_glyph_input(&mut self, glyph: &str) {
        let bytes = unicode_picker::glyph_bytes(glyph);
        if bytes.is_empty() {
            return;
        }
        self.last_input = Instant::now();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = None;
        }
        self.send_active(&bytes);
        self.request_redraw();
    }

    pub(crate) fn copy_glyph_input(&mut self, glyph: &str) {
        if glyph.is_empty() {
            return;
        }
        let msg = messages(self.lang);
        if self.clipboard_store(glyph.to_string()) {
            self.show_toast(msg.copied, false);
        } else {
            self.show_toast(msg.copy_failed, true);
        }
    }

    pub(crate) fn export_active_scrollback(&mut self, format: ExportFormat) {
        let msg = messages(self.lang);
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let text = export_scrollback(&tab.terminal, format);
        let ext = match format {
            ExportFormat::Txt => "txt",
            ExportFormat::Html => "html",
        };
        let stamp = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0);
        let name = format!("darky-export-{stamp}.{ext}");
        let path = if cfg!(target_os = "android") {
            let dir = if darky_core::pty::android_storage_access() {
                "/sdcard/Download"
            } else {
                "/root/Downloads"
            };
            darky_core::pty::guest_to_host(&format!("{dir}/{name}"))
        } else {
            let dir = std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|home| home.join("Downloads"))
                .filter(|path| path.is_dir())
                .unwrap_or_else(std::env::temp_dir);
            dir.join(name)
        };
        if let Some(parent) = path.parent() {
            if let Err(err) = std::fs::create_dir_all(parent) {
                self.show_toast(fmt_arg(msg.export_failed, &err.to_string()), true);
                return;
            }
        }
        match std::fs::write(&path, text.as_bytes()) {
            Ok(()) => {
                #[cfg(target_os = "android")]
                {
                    let scan_path = path.to_string_lossy();
                    let _ = crate::android::media_scan(&scan_path);
                }
                let shown = if cfg!(target_os = "android") {
                    darky_core::pty::host_to_guest(&path)
                } else {
                    path.display().to_string()
                };
                self.show_toast(fmt_arg(msg.exported_to, &shown), false)
            }
            Err(err) => self.show_toast(fmt_arg(msg.export_failed, &err.to_string()), true),
        }
    }

    /// Refresh the cached selection-metadata actions only when the active
    /// tab's selection key changes. `App::draw()` calls this every frame; the
    /// full `selection_text_for()` scan (which can copy the entire scrollback
    /// on Select All) must not run per frame.
    pub(crate) fn refresh_selection_extras(&mut self) {
        let key = self.tabs.get(self.active).and_then(|tab| {
            selection_extras_cache_key(tab.id, tab.selection, self.lang)
        });
        if key == self.selection_extras_key {
            return;
        }
        let extras = self.compute_selection_extras();
        self.selection_extras = extras;
        self.selection_extras_key = key;
    }

    fn compute_selection_extras(&self) -> Vec<(String, HitAction)> {
        let Some(tab) = self.tabs.get(self.active) else {
            return Vec::new();
        };
        selection_extras_for(&tab.terminal, tab.selection, self.lang)
    }

    pub(crate) fn select_output_block_for_selection(&mut self) {
        let range = {
            let Some(tab) = self.tabs.get(self.active) else {
                return;
            };
            let Some(selection) = tab.selection else {
                return;
            };
            let ((start_row, _), (end_row, _)) = selection.normalized();
            let marks = tab.terminal.shell_marks();
            command_output_range(marks, start_row as i64)
                .or_else(|| command_output_range(marks, end_row as i64))
                .or_else(|| last_command_output_range(marks))
        };
        let Some((start, end)) = range else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let max_col = tab.terminal.cols.saturating_sub(1);
        tab.selection = Some(Selection {
            anchor: (start as usize, 0),
            head: (end.saturating_sub(1) as usize, max_col),
            mode: SelectionMode::Linear,
        });
        self.request_redraw();
    }

    pub(crate) fn share_selection(&mut self) {
        let msg = messages(self.lang);
        let Some(text) = self
            .tabs
            .get(self.active)
            .and_then(|tab| self.selection_text(tab))
        else {
            self.show_toast(msg.nothing_to_copy, true);
            return;
        };
        #[cfg(target_os = "android")]
        if crate::android::share_text(&text) {
            self.show_toast(msg.shared_selection, false);
            return;
        }
        if self.clipboard_store(text) {
            self.show_toast(msg.copied, false);
            self.request_redraw();
        } else {
            self.show_toast(msg.copy_failed, true);
        }
    }
}

fn selection_extras_cache_key(
    tab_id: usize,
    selection: Option<Selection>,
    lang: Lang,
) -> Option<(usize, Selection, Lang)> {
    selection.map(|selection| (tab_id, selection, lang))
}

/// Pure selection-action computation: URL/OSC 8 detection plus shell output
/// block selection, using the active UI language for labels.
pub(crate) fn selection_extras_for(
    term: &Terminal,
    selection: Option<Selection>,
    lang: Lang,
) -> Vec<(String, HitAction)> {
    let msg = messages(lang);
    let mut extras = Vec::new();
    let Some(selection) = selection else {
        return extras;
    };
    let ((start_row, start_col), (end_row, _)) = selection.normalized();
    let selected_text = selection_text_for(term, Some(selection));
    let url = selected_text
        .as_deref()
        .map(str::trim)
        .filter(|text| looks_like_url(text))
        .map(str::to_string)
        .or_else(|| {
            let view_row = term.viewport_row(start_row)?;
            url_at_view_cell(term, view_row, start_col)
        })
        .or_else(|| {
            let line = term.absolute_line(start_row)?;
            let id = line.cells.get(start_col)?.hyperlink?;
            term.hyperlinks.get(&id).cloned()
        });
    if let Some(url) = url {
        extras.push((
            msg.open_url.to_string(),
            HitAction::SelectionOpenUrl(url),
        ));
    }
    let marks = term.shell_marks();
    if command_output_range(marks, start_row as i64).is_some()
        || command_output_range(marks, end_row as i64).is_some()
    {
        extras.push((msg.select_output.to_string(), HitAction::SelectionOutputBlock));
    }
    #[cfg(target_os = "android")]
    if selected_text.as_deref().is_some_and(|text| !text.is_empty()) {
        extras.push((msg.share.to_string(), HitAction::SelectionShare));
    }
    extras
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_extras_cache_key_tracks_tab_selection_and_language() {
        let selection = Selection {
            anchor: (1, 0),
            head: (1, 4),
            mode: SelectionMode::Linear,
        };
        let base = selection_extras_cache_key(1, Some(selection), Lang::En);
        assert!(base.is_some());
        assert_ne!(base, selection_extras_cache_key(2, Some(selection), Lang::En));
        assert_ne!(base, selection_extras_cache_key(1, Some(selection), Lang::Fa));
        assert_ne!(
            base,
            selection_extras_cache_key(
                1,
                Some(Selection {
                    anchor: (1, 1),
                    head: (1, 4),
                    mode: SelectionMode::Linear,
                }),
                Lang::En
            )
        );
        assert_eq!(selection_extras_cache_key(1, None, Lang::En), None);
    }

    #[test]
    fn selection_extras_recompute_for_language_and_selection_changes() {
        let mut term = Terminal::new(40, 4, 100);
        term.feed(
            b"\x1b]133;A\x07$ \x1b]133;B\x07cmd\r\n\
              \x1b]133;C\x07https://example.com\r\n\x1b]133;D;0\x07",
        );
        let url_selection = Selection {
            anchor: (1, 0),
            head: (1, 18),
            mode: SelectionMode::Linear,
        };

        let en = selection_extras_for(&term, Some(url_selection), Lang::En);
        let en_url = messages(Lang::En).open_url;
        let en_output = messages(Lang::En).select_output;
        assert!(en.iter().any(|(label, action)| {
            label == en_url
                && matches!(action, HitAction::SelectionOpenUrl(url) if url == "https://example.com")
        }));
        assert!(en.iter().any(|(label, _)| label == en_output));

        // Switching UI language changes the labels but keeps the actions.
        let fa = selection_extras_for(&term, Some(url_selection), Lang::Fa);
        let fa_labels: Vec<&str> = fa.iter().map(|(label, _)| label.as_str()).collect();
        assert!(fa_labels.contains(&messages(Lang::Fa).open_url));
        assert!(fa_labels.contains(&messages(Lang::Fa).select_output));
        assert!(!fa_labels.contains(&en_url));

        // Moving the selection off the URL clears the URL action; selecting
        // the trailing prompt row avoids the "select output" action too.
        let plain = Selection {
            anchor: (2, 0),
            head: (2, 0),
            mode: SelectionMode::Linear,
        };
        let extras = selection_extras_for(&term, Some(plain), Lang::En);
        assert!(
            !extras
                .iter()
                .any(|(_, action)| matches!(action, HitAction::SelectionOpenUrl(_))),
            "{extras:?}"
        );
        assert!(
            !extras.iter().any(|(label, _)| label == en_output),
            "{extras:?}"
        );
        assert!(selection_extras_for(&term, None, Lang::En).is_empty());
    }
}
