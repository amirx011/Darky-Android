use crate::*;

impl App {
    pub(crate) fn mobile_key_mods(&self) -> u8 {
        let mut mods = 0u8;
        if self.ui.mobile_ctrl {
            mods |= KITTY_MOD_CTRL;
        }
        if self.ui.mobile_alt {
            mods |= KITTY_MOD_ALT;
        }
        if self.ui.mobile_shift {
            mods |= KITTY_MOD_SHIFT;
        }
        if self.ui.mobile_super {
            mods |= KITTY_MOD_SUPER;
        }
        mods
    }

    pub(crate) fn clear_mobile_key_mods(&mut self) {
        if !self.ui.mobile_ctrl_sticky {
            self.ui.mobile_ctrl = false;
        }
        if !self.ui.mobile_alt_sticky {
            self.ui.mobile_alt = false;
        }
        if !self.ui.mobile_shift_sticky {
            self.ui.mobile_shift = false;
        }
        self.ui.mobile_super = false;
        if self.display_active() {
            self.sync_display_modifiers();
        }
    }

    /// Emit a repeatable keybar key without clearing non-sticky modifiers so a
    /// held arrow keeps honouring a latched Ctrl/Alt/Shift.
    pub(crate) fn repeat_mobile_key(&mut self, key: MobileKey) {
        let (code, text) = match mobile_key_event(key) {
            Some(event) => event,
            None => return,
        };
        if key == MobileKey::Esc {
            self.reset_ime_state();
        } else {
            self.flush_and_reset_ime_state();
        }
        let mods = self.mobile_key_mods();
        if self.handle_overlay_ime_key(code, mods) {
            self.ui.preedit.clear();
            return;
        }
        if self.display_active() {
            self.display_mobile_key(code, text, 0);
            self.request_redraw();
            return;
        }
        let bytes = {
            let Some(tab) = self.tabs.get(self.active) else {
                return;
            };
            encode_mobile_key_bytes(&tab.terminal, code, text, mods)
        };
        if !bytes.is_empty() {
            self.last_input = Instant::now();
            if let Some(tab) = self.tabs.get_mut(self.active) {
                tab.selection = None;
            }
            self.send_active(&bytes);
        }
        self.request_redraw();
    }

    pub(crate) fn emit_mobile_key(&mut self, code: u32, text: Option<String>) {
        self.flush_and_reset_ime_state();
        let mods = self.mobile_key_mods();
        if self.handle_overlay_ime_key(code, mods) {
            self.ui.preedit.clear();
            self.clear_mobile_key_mods();
            return;
        }
        if self.display_active() {
            self.display_mobile_key(code, text, 0);
            self.clear_mobile_key_mods();
            self.sync_display_modifiers();
            return;
        }
        let bytes = {
            let Some(tab) = self.tabs.get(self.active) else {
                return;
            };
            encode_mobile_key_bytes(&tab.terminal, code, text, mods)
        };
        self.clear_mobile_key_mods();
        if !bytes.is_empty() {
            self.last_input = Instant::now();
            if let Some(tab) = self.tabs.get_mut(self.active) {
                tab.selection = None;
            }
            self.send_active(&bytes);
        }
        self.request_redraw();
    }

    #[cfg(target_os = "android")]
    pub(super) fn submit_terminal_input(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.last_input = Instant::now();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = None;
        }
        self.send_active(bytes);
        self.request_redraw();
    }

    #[cfg(target_os = "android")]
    pub(super) fn emit_ime_key(&mut self, code: u32, text: Option<String>, extra_mods: u8) {
        if self.display_active() {
            self.display_mobile_key(code, text, extra_mods);
            self.clear_mobile_key_mods();
            self.sync_display_modifiers();
            return;
        }
        let mods = self.mobile_key_mods()
            | (extra_mods & (KITTY_MOD_SHIFT | KITTY_MOD_ALT | KITTY_MOD_CTRL | KITTY_MOD_SUPER));
        let bytes = {
            let Some(tab) = self.tabs.get(self.active) else {
                return;
            };
            encode_mobile_key_bytes(&tab.terminal, code, text, mods)
        };
        self.clear_mobile_key_mods();
        self.submit_terminal_input(&bytes);
    }

    pub(crate) fn toggle_mobile_modifier(&mut self, ctrl: bool, now: Instant) {
        let double_tap = Duration::from_millis(400);
        if ctrl {
            if self.ui.mobile_ctrl_sticky {
                self.ui.mobile_ctrl_sticky = false;
                self.ui.mobile_ctrl = false;
                self.last_ctrl_tap = None;
            } else if self.ui.mobile_ctrl
                && self
                    .last_ctrl_tap
                    .is_some_and(|at| now.saturating_duration_since(at) < double_tap)
            {
                self.ui.mobile_ctrl_sticky = true;
                self.ui.mobile_ctrl = true;
                self.last_ctrl_tap = None;
            } else {
                self.ui.mobile_ctrl = !self.ui.mobile_ctrl;
                self.ui.mobile_ctrl_sticky = false;
                self.last_ctrl_tap = self.ui.mobile_ctrl.then_some(now);
            }
        } else if self.ui.mobile_alt_sticky {
            self.ui.mobile_alt_sticky = false;
            self.ui.mobile_alt = false;
            self.last_alt_tap = None;
        } else if self.ui.mobile_alt
            && self
                .last_alt_tap
                .is_some_and(|at| now.saturating_duration_since(at) < double_tap)
        {
            self.ui.mobile_alt_sticky = true;
            self.ui.mobile_alt = true;
            self.last_alt_tap = None;
        } else {
            self.ui.mobile_alt = !self.ui.mobile_alt;
            self.ui.mobile_alt_sticky = false;
            self.last_alt_tap = self.ui.mobile_alt.then_some(now);
        }
        self.request_redraw();
        self.sync_display_modifiers();
    }

    pub(crate) fn toggle_mobile_shift(&mut self, now: Instant) {
        let double_tap = Duration::from_millis(400);
        if self.ui.mobile_shift_sticky {
            self.ui.mobile_shift_sticky = false;
            self.ui.mobile_shift = false;
            self.last_shift_tap = None;
        } else if self.ui.mobile_shift
            && self
                .last_shift_tap
                .is_some_and(|at| now.saturating_duration_since(at) < double_tap)
        {
            self.ui.mobile_shift_sticky = true;
            self.ui.mobile_shift = true;
            self.last_shift_tap = None;
        } else {
            self.ui.mobile_shift = !self.ui.mobile_shift;
            self.ui.mobile_shift_sticky = false;
            self.last_shift_tap = self.ui.mobile_shift.then_some(now);
        }
        self.request_redraw();
        self.sync_display_modifiers();
    }

    pub(crate) fn handle_mobile_key(&mut self, key: MobileKey, event_loop: &dyn ActiveEventLoop) {
        let _ = event_loop;
        self.handle_mobile_key_action(key);
    }

    pub(crate) fn handle_mobile_key_action(&mut self, key: MobileKey) {
        if key == MobileKey::Esc {
            self.reset_ime_state();
        } else if !self.ui.preedit.is_empty() {
            self.flush_and_reset_ime_state();
        }
        match key {
            MobileKey::Ctrl => self.toggle_mobile_modifier(true, Instant::now()),
            MobileKey::Alt => self.toggle_mobile_modifier(false, Instant::now()),
            MobileKey::Shift => self.toggle_mobile_shift(Instant::now()),
            MobileKey::Super => {
                self.ui.mobile_super = !self.ui.mobile_super;
                self.sync_display_modifiers();
                self.request_redraw();
            }
            MobileKey::Copy => {
                self.clear_mobile_key_mods();
                self.copy_selection();
            }
            MobileKey::Paste => {
                self.clear_mobile_key_mods();
                self.flush_and_reset_ime_state();
                self.paste_into_terminal();
            }
            MobileKey::Keyboard => {
                self.clear_mobile_key_mods();
                let show = !self.ui.mobile_keyboard;
                self.set_soft_keyboard(show);
            }
            MobileKey::Pipe => self.emit_mobile_key('|' as u32, Some("|".to_string())),
            MobileKey::Slash => self.emit_mobile_key('/' as u32, Some("/".to_string())),
            MobileKey::Tilde => self.emit_mobile_key('~' as u32, Some("~".to_string())),
            MobileKey::Minus => self.emit_mobile_key('-' as u32, Some("-".to_string())),
            MobileKey::Backslash => self.emit_mobile_key('\\' as u32, Some("\\".to_string())),
            MobileKey::BraceOpen => self.emit_mobile_key('{' as u32, Some("{".to_string())),
            MobileKey::BraceClose => self.emit_mobile_key('}' as u32, Some("}".to_string())),
            MobileKey::Colon => self.emit_mobile_key(':' as u32, Some(":".to_string())),
            MobileKey::Char(ch) => self.emit_mobile_key(ch as u32, Some(ch.to_string())),
            MobileKey::More => {
                self.clear_mobile_key_mods();
                if self.palette_open {
                    self.close_palette();
                } else {
                    self.open_palette();
                }
            }
            MobileKey::Hints => {
                self.clear_mobile_key_mods();
                self.open_hints();
            }
            MobileKey::Zoom => {
                self.clear_mobile_key_mods();
                self.toggle_pane_zoom();
            }
            MobileKey::Broadcast => {
                self.clear_mobile_key_mods();
                self.broadcast = match self.broadcast {
                    BroadcastMode::Off => BroadcastMode::AllTabs,
                    _ => BroadcastMode::Off,
                };
                self.request_redraw();
            }
            MobileKey::ReadOnly => {
                self.clear_mobile_key_mods();
                self.toggle_read_only();
            }
            MobileKey::AltTab | MobileKey::CtrlAltDel => {
                self.clear_mobile_key_mods();
                self.display_mobile_combo(key);
            }
            MobileKey::Esc => {
                self.reset_ime_state();
                if let Some((code, text)) = mobile_key_event(key) {
                    self.emit_mobile_key(code, text);
                }
            }
            MobileKey::Tab
            | MobileKey::Left
            | MobileKey::Up
            | MobileKey::Down
            | MobileKey::Right
            | MobileKey::Home
            | MobileKey::End
            | MobileKey::PgUp
            | MobileKey::PgDn
            | MobileKey::Delete
            | MobileKey::Insert
            | MobileKey::F1
            | MobileKey::F2
            | MobileKey::F3
            | MobileKey::F4
            | MobileKey::F5
            | MobileKey::F6
            | MobileKey::F7
            | MobileKey::F8
            | MobileKey::F9
            | MobileKey::F10
            | MobileKey::F11
            | MobileKey::F12 => {
                if let Some((code, text)) = mobile_key_event(key) {
                    self.emit_mobile_key(code, text);
                }
            }
        }
    }

    pub(super) fn combined_hardware_mods(&self) -> ModifiersState {
        #[cfg(target_os = "android")]
        {
            merge_hardware_mods(self.modifiers, crate::android::hardware_meta_state())
        }
        #[cfg(not(target_os = "android"))]
        {
            self.modifiers
        }
    }

    pub(crate) fn handle_shortcut(
        &mut self,
        event: &KeyEvent,
        event_loop: &dyn ActiveEventLoop,
    ) -> bool {
        let mods = self.combined_hardware_mods();
        let ctrl = mods.control_key();
        let shift = mods.shift_key();
        let alt = mods.alt_key();
        let pk = match event.physical_key {
            PhysicalKey::Code(code) => Some(code),
            PhysicalKey::Unidentified(_) => None,
        };

        if ctrl && !alt && !mods.meta_key() && pk == Some(KeyCode::Tab) && !self.tabs.is_empty() {
            let groups = self.group_ids();
            let n = groups.len();
            let current = self
                .active_group()
                .and_then(|g| groups.iter().position(|x| *x == g))
                .unwrap_or(0);
            let next = if shift {
                (current + n - 1) % n
            } else {
                (current + 1) % n
            };
            self.select_group(next);
            return true;
        }

        if shift && !ctrl && !alt && !mods.meta_key() {
            let dir: isize = match pk {
                Some(KeyCode::PageUp) => 1,
                Some(KeyCode::PageDown) => -1,
                _ => 0,
            };
            if dir != 0 {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    if !tab.terminal.alt_active() {
                        let page = tab.terminal.rows.saturating_sub(1).max(1) as isize;
                        let max = tab.terminal.max_scroll_offset() as isize;
                        let next = (tab.terminal.scroll_offset as isize + dir * page).clamp(0, max);
                        tab.terminal.scroll_offset = next as usize;
                    }
                }
                self.request_redraw();
                return true;
            }
        }

        let binding = shortcut_name(event, mods);
        if binding.is_empty() {
            return false;
        }

        if self.action_pressed("new_tab", &binding) {
            self.add_tab();
            return true;
        }
        if self.action_pressed("close_tab", &binding) {
            self.close_tab(self.active);
            self.after_tab_closed(event_loop);
            return true;
        }
        if self.action_pressed("copy", &binding) {
            self.copy_selection();
            return true;
        }
        if self.action_pressed("paste", &binding) {
            self.paste_into_terminal();
            return true;
        }
        if self.action_pressed("search", &binding) {
            self.toggle_search();
            return true;
        }
        if self.action_pressed("palette", &binding) {
            self.open_palette();
            return true;
        }
        if self.action_pressed("split_right", &binding) {
            self.split_pane(SplitAxis::Columns);
            return true;
        }
        if self.action_pressed("split_down", &binding) {
            self.split_pane(SplitAxis::Rows);
            return true;
        }
        if self.action_pressed("settings", &binding) {
            self.toggle_settings();
            return true;
        }
        if self.action_pressed("clear_scrollback", &binding) {
            self.clear_scrollback();
            return true;
        }
        if self.action_pressed("zoom_in", &binding) {
            self.zoom_font(1.0);
            return true;
        }
        if self.action_pressed("zoom_out", &binding) {
            self.zoom_font(-1.0);
            return true;
        }
        if self.action_pressed("zoom_reset", &binding) {
            self.set_font_size(self.presets.defaults.font_size);
            return true;
        }
        if self.action_pressed("focus_left", &binding) {
            self.focus_pane_dir(-1, 0);
            return true;
        }
        if self.action_pressed("focus_right", &binding) {
            self.focus_pane_dir(1, 0);
            return true;
        }
        if self.action_pressed("focus_up", &binding) {
            self.focus_pane_dir(0, -1);
            return true;
        }
        if self.action_pressed("focus_down", &binding) {
            self.focus_pane_dir(0, 1);
            return true;
        }
        if self.action_pressed("prompt_prev", &binding) {
            self.jump_prompt(-1);
            return true;
        }
        if self.action_pressed("prompt_next", &binding) {
            self.jump_prompt(1);
            return true;
        }
        if self.action_pressed("copy_last_output", &binding) {
            self.copy_last_output();
            return true;
        }
        if self.action_pressed("jump_prev_error", &binding) {
            self.jump_error(-1);
            return true;
        }
        if self.action_pressed("jump_next_error", &binding) {
            self.jump_error(1);
            return true;
        }
        if self.action_pressed("open_last_output_pager", &binding) {
            self.open_last_output_pager();
            return true;
        }
        if self.action_pressed("toggle_pane_zoom", &binding) {
            self.toggle_pane_zoom();
            return true;
        }
        if self.action_pressed("equalize_splits", &binding) {
            self.equalize_splits();
            return true;
        }
        if self.action_pressed("rotate_split", &binding) {
            self.rotate_split();
            return true;
        }
        if self.action_pressed("swap_pane_next", &binding) {
            self.swap_pane_next();
            return true;
        }
        if self.action_pressed("hints", &binding) {
            self.open_hints();
            return true;
        }
        false
    }

    pub(crate) fn handle_key(&mut self, event: KeyEvent, event_loop: &dyn ActiveEventLoop) {
        #[cfg(target_os = "android")]
        if crate::android::guest_setup_modal_active() {
            return;
        }
        if self.storage_prompt_blocking() {
            if event.state == ElementState::Pressed {
                match &event.logical_key {
                    Key::Named(NamedKey::Escape) | Key::Named(NamedKey::BrowserBack) => {
                        self.decline_android_storage();
                    }
                    Key::Named(NamedKey::Enter) => self.request_android_storage_grant(),
                    _ => {}
                }
            }
            return;
        }
        if self.has_rdp_modal() {
            self.handle_rdp_modal_key(&event);
            return;
        }
        let kitty_flags = match self.tabs.get(self.active) {
            Some(tab) => tab.terminal.kitty_keyboard_flags(),
            None => 0,
        };
        #[cfg(target_os = "android")]
        if event.state == ElementState::Pressed {
            let volume_down =
                matches!(
                    event.physical_key,
                    PhysicalKey::Code(KeyCode::AudioVolumeDown)
                ) || matches!(event.logical_key, Key::Named(NamedKey::AudioVolumeDown));
            let volume_up = matches!(
                event.physical_key,
                PhysicalKey::Code(KeyCode::AudioVolumeUp)
            ) || matches!(event.logical_key, Key::Named(NamedKey::AudioVolumeUp));
            if volume_down {
                self.toggle_mobile_modifier(true, Instant::now());
                return;
            }
            if volume_up {
                self.toggle_mobile_modifier(false, Instant::now());
                return;
            }
        }
        let modifier_only = is_modifier_key(&event.logical_key);
        // Modifier keys never produce legacy terminal input on their own, but
        // under Kitty's "report all keys" mode apps such as Neovim/Kakoune
        // expect their press/release events. Display panes also track them.
        if modifier_only && (kitty_flags & KITTY_KB_ALL_KEYS) == 0 && !self.display_active() {
            return;
        }
        if self.ui.hosts_open {
            self.handle_hosts_key(&event);
            return;
        }
        #[cfg(target_os = "android")]
        if event.state == ElementState::Pressed
            && matches!(event.logical_key, Key::Named(NamedKey::BrowserBack))
        {
            if self.pending_zmodem.is_some() {
                self.cancel_zmodem();
            } else if self.pending_paste.is_some() {
                self.cancel_paste();
                self.set_soft_keyboard(false);
            } else if self.pending_clipboard_read.is_some() {
                self.cancel_clipboard_read();
            } else if self.ui.android_help {
                self.ui.android_help = false;
                self.request_redraw();
            } else if self.ui.tab_list_open {
                self.ui.tab_list_open = false;
                self.request_redraw();
            } else if self.list_mode.is_some() {
                self.close_list();
            } else if self.hints_open {
                self.close_hints();
            } else if self.palette_open {
                self.close_palette();
            } else if self.search_open {
                self.toggle_search();
            } else if self.ui.theme_menu_open || self.ui.starship_menu_open {
                self.ui.theme_menu_open = false;
                self.ui.starship_menu_open = false;
                self.request_redraw();
            } else if self.ui.settings_open {
                self.close_settings();
            } else {
                self.browser_back_final_step();
            }
            return;
        }
        if self.ui.android_help {
            if event.state == ElementState::Pressed
                && matches!(event.logical_key, Key::Named(NamedKey::Escape))
            {
                self.ui.android_help = false;
                self.request_redraw();
            }
            return;
        }
        if self.ui.theme_menu_open || self.ui.starship_menu_open {
            if event.state == ElementState::Pressed
                && matches!(event.logical_key, Key::Named(NamedKey::Escape))
            {
                self.ui.theme_menu_open = false;
                self.ui.starship_menu_open = false;
                self.request_redraw();
            }
            return;
        }
        if self.ui.settings_open {
            if event.state == ElementState::Pressed
                && matches!(event.logical_key, Key::Named(NamedKey::Escape))
            {
                self.close_settings();
            }
            return;
        }
        if self.pending_paste.is_some() {
            if event.state == ElementState::Pressed {
                match &event.logical_key {
                    Key::Named(NamedKey::Enter) => self.confirm_paste(),
                    Key::Named(NamedKey::Escape) => self.cancel_paste(),
                    _ => {}
                }
            }
            return;
        }
        if self.pending_clipboard_read.is_some() {
            if event.state == ElementState::Pressed {
                match &event.logical_key {
                    Key::Named(NamedKey::Enter) => self.confirm_clipboard_read(),
                    Key::Named(NamedKey::Escape) => self.cancel_clipboard_read(),
                    _ => {}
                }
            }
            return;
        }
        if self.pending_zmodem.is_some() {
            if event.state == ElementState::Pressed {
                match &event.logical_key {
                    Key::Named(NamedKey::Enter) => self.confirm_zmodem(),
                    Key::Named(NamedKey::Escape) => self.cancel_zmodem(),
                    _ => {}
                }
            }
            return;
        }
        if self.ui.tab_list_open {
            if event.state == ElementState::Pressed {
                match &event.logical_key {
                    Key::Named(NamedKey::Escape) | Key::Named(NamedKey::BrowserBack) => {
                        self.ui.tab_list_open = false;
                        self.request_redraw();
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        self.ui.tab_list_scroll = self.ui.tab_list_scroll.saturating_sub(1);
                        self.request_redraw();
                    }
                    Key::Named(NamedKey::ArrowDown) => {
                        let visible = self.ui.tab_list_visible.max(1);
                        let max_scroll = self.group_count().saturating_sub(visible);
                        self.ui.tab_list_scroll = (self.ui.tab_list_scroll + 1).min(max_scroll);
                        self.request_redraw();
                    }
                    _ => {}
                }
            }
            return;
        }
        if self.hints_open {
            if event.state == ElementState::Pressed {
                self.handle_hints_key(&event);
            }
            return;
        }
        if self.list_mode.is_some() {
            if event.state == ElementState::Pressed {
                self.handle_list_key(&event);
            }
            return;
        }
        if self.palette_open {
            if event.state == ElementState::Pressed {
                self.handle_palette_key(&event);
            }
            return;
        }
        if self.search_open {
            if event.state == ElementState::Pressed {
                self.handle_search_key(&event);
            }
            return;
        }
        if event.state == ElementState::Pressed && self.handle_shortcut(&event, event_loop) {
            return;
        }
        if self.display_active() {
            self.display_key_event(&event);
            return;
        }
        let kitty_active = kitty_flags != 0;
        if event.state == ElementState::Released && (kitty_flags & KITTY_KB_REPORT_EVENTS) == 0 {
            return;
        }
        let mut effective_mods = self.combined_hardware_mods();
        if self.ui.mobile_ctrl {
            effective_mods |= ModifiersState::CONTROL;
        }
        if self.ui.mobile_alt {
            effective_mods |= ModifiersState::ALT;
        }
        if self.ui.mobile_shift {
            effective_mods |= ModifiersState::SHIFT;
        }
        if self.ui.mobile_super {
            effective_mods |= ModifiersState::META;
        }
        let input = build_key_input(&event, effective_mods, kitty_active);
        let bytes = {
            let Some(tab) = self.tabs.get(self.active) else {
                return;
            };
            if !kitty_active
                && input.code == KITTY_KEY_TAB
                && effective_mods.shift_key()
                && !effective_mods.control_key()
                && !effective_mods.alt_key()
            {
                vec![0x1b, b'[', b'Z']
            } else {
                tab.terminal.encode_key(&input)
            }
        };
        if bytes.is_empty() {
            return;
        }
        if event.state.is_pressed() {
            self.last_input = Instant::now();
            if !modifier_only {
                self.clear_mobile_key_mods();
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.selection = None;
                }
            }
        }
        self.send_active(&bytes);
        self.request_redraw();
    }
}


impl App {
    pub(crate) fn handle_hosts_key(&mut self, event: &winit::event::KeyEvent) {
        if event.state != ElementState::Pressed {
            return;
        }
        let shift = self.modifiers.shift_key();
        let ctrl = self.modifiers.control_key();
        let alt = self.modifiers.alt_key();
        if let Some(editor) = self.hosts_editor.as_ref() {
            let focus = editor.focus;
            match &event.logical_key {
                Key::Named(NamedKey::Escape) | Key::Named(NamedKey::BrowserBack) => {
                    self.hosts_cancel_editor();
                }
                Key::Named(NamedKey::Tab) => self.hosts_cycle_focus(!shift),
                Key::Named(NamedKey::ArrowDown) => self.hosts_cycle_focus(true),
                Key::Named(NamedKey::ArrowUp) => self.hosts_cycle_focus(false),
                Key::Named(NamedKey::Backspace) => self.hosts_backspace(),
                Key::Named(NamedKey::Enter) => self.hosts_save_editor(),
                Key::Character(s) => {
                    if ctrl && s.eq_ignore_ascii_case("u") {
                        if let Some(editor) = self.hosts_editor.as_mut() {
                            editor.clear_focus();
                        }
                        self.request_redraw();
                    } else if !ctrl && !alt {
                        if s == " " && focus.is_toggle() {
                            self.hosts_toggle_field(focus);
                        } else {
                            self.hosts_append_text(s);
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) | Key::Named(NamedKey::BrowserBack) => {
                self.hosts_escape();
            }
            Key::Named(NamedKey::Tab) => {
                let next = self.ui.hosts_tab.other();
                self.hosts_set_tab(next);
            }
            Key::Named(NamedKey::ArrowUp) => self.hosts_scroll_by_rows(-1.0),
            Key::Named(NamedKey::ArrowDown) => self.hosts_scroll_by_rows(1.0),
            Key::Named(NamedKey::Backspace) => self.hosts_backspace(),
            Key::Character(s) => {
                if ctrl && s.eq_ignore_ascii_case("u") {
                    self.hosts_clear_search();
                } else if !ctrl && !alt {
                    if !self.ui.hosts_search_focus {
                        self.hosts_focus_search();
                    }
                    self.hosts_append_text(s);
                }
            }
            _ => {}
        }
    }
}
