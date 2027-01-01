use crate::*;

impl App {
    /// Drops active composing text without sending it to the PTY (used for
    /// Esc and tab-context changes). Only restarts the Android IME when there
    /// was composing text so repeated keybar actions do not flicker it.
    pub(crate) fn reset_ime_state(&mut self) {
        #[cfg(target_os = "android")]
        let had_preedit = !self.ui.preedit.is_empty();
        self.ui.preedit.clear();
        self.ui.pending_commit = None;
        #[cfg(target_os = "android")]
        if had_preedit {
            crate::android::reset_ime_input();
        }
    }

    /// Commits any active preedit to the active PTY before resetting the IME
    /// buffer. Used by keybar keys other than Esc so underlined composing
    /// text is kept instead of silently dropped.
    pub(crate) fn flush_and_reset_ime_state(&mut self) {
        if self.ui.preedit.is_empty() {
            self.ui.pending_commit = None;
            return;
        }
        let pending = std::mem::take(&mut self.ui.preedit);
        self.ui.pending_commit = None;
        #[cfg(target_os = "android")]
        crate::android::reset_ime_input();
        self.handle_ime_commit(&pending);
        self.request_redraw();
    }

    /// Route IME / keybar special keys (Backspace, Enter, Escape, arrows) to whichever
    /// modal/overlay is currently open so soft-keyboard edits never leak into
    /// the background shell.
    pub(super) fn handle_overlay_ime_key(&mut self, code: u32, mods: u8) -> bool {
        #[cfg(target_os = "android")]
        if crate::android::guest_setup_modal_active() {
            return true;
        }
        if self.storage_prompt_blocking() {
            match code {
                KITTY_KEY_ENTER => self.request_android_storage_grant(),
                KITTY_KEY_ESCAPE => self.decline_android_storage(),
                _ => {}
            }
            return true;
        }
        if self.has_rdp_modal() {
            if self.rdp_credential.is_some() {
                match code {
                    KITTY_KEY_ENTER => self.submit_rdp_credential(),
                    KITTY_KEY_ESCAPE => self.cancel_rdp_credential(),
                    KITTY_KEY_BACKSPACE => self.rdp_credential_backspace(),
                    _ => {}
                }
            } else {
                match code {
                    KITTY_KEY_ENTER => self.confirm_rdp_tofu(),
                    KITTY_KEY_ESCAPE => self.reject_rdp_tofu(),
                    _ => {}
                }
            }
            return true;
        }
        let shift = (mods & KITTY_MOD_SHIFT) != 0;
        if self.ui.android_help {
            if code == KITTY_KEY_ESCAPE {
                self.ui.android_help = false;
                self.request_redraw();
            }
            return true;
        }
        if self.ui.theme_menu_open || self.ui.starship_menu_open {
            if code == KITTY_KEY_ESCAPE {
                self.ui.theme_menu_open = false;
                self.ui.starship_menu_open = false;
                self.request_redraw();
            }
            return true;
        }
        if self.ui.hosts_open {
            if let Some(editor) = self.hosts_editor.as_ref() {
                let focus = editor.focus;
                match code {
                    KITTY_KEY_ESCAPE => self.hosts_cancel_editor(),
                    KITTY_KEY_ENTER => self.hosts_save_editor(),
                    KITTY_KEY_BACKSPACE => self.hosts_backspace(),
                    KITTY_KEY_TAB => self.hosts_cycle_focus(!shift),
                    KITTY_KEY_UP => self.hosts_cycle_focus(false),
                    KITTY_KEY_DOWN => self.hosts_cycle_focus(true),
                    _ if focus.is_toggle() && code == 32 => {
                        self.hosts_toggle_field(focus);
                    }
                    _ => {}
                }
            } else {
                match code {
                    KITTY_KEY_ESCAPE => self.hosts_escape(),
                    KITTY_KEY_BACKSPACE => self.hosts_backspace(),
                    KITTY_KEY_TAB => {
                        let next = self.ui.hosts_tab.other();
                        self.hosts_set_tab(next);
                    }
                    KITTY_KEY_UP => self.hosts_scroll_by_rows(-1.0),
                    KITTY_KEY_DOWN => self.hosts_scroll_by_rows(1.0),
                    _ => {}
                }
            }
            return true;
        }
        if self.ui.settings_open {
            if code == KITTY_KEY_ESCAPE {
                self.close_settings();
            }
            return true;
        }
        if self.pending_paste.is_some() {
            match code {
                KITTY_KEY_ENTER => self.confirm_paste(),
                KITTY_KEY_ESCAPE => self.cancel_paste(),
                _ => {}
            }
            return true;
        }
        if self.pending_clipboard_read.is_some() {
            match code {
                KITTY_KEY_ENTER => self.confirm_clipboard_read(),
                KITTY_KEY_ESCAPE => self.cancel_clipboard_read(),
                _ => {}
            }
            return true;
        }
        if self.pending_zmodem.is_some() {
            match code {
                KITTY_KEY_ENTER => self.confirm_zmodem(),
                KITTY_KEY_ESCAPE => self.cancel_zmodem(),
                _ => {}
            }
            return true;
        }
        if self.ui.tab_list_open {
            match code {
                KITTY_KEY_ESCAPE => {
                    self.ui.tab_list_open = false;
                    self.request_redraw();
                }
                KITTY_KEY_UP => {
                    self.ui.tab_list_scroll = self.ui.tab_list_scroll.saturating_sub(1);
                    self.request_redraw();
                }
                KITTY_KEY_DOWN => {
                    let visible = self.ui.tab_list_visible.max(1);
                    let max_scroll = self.group_count().saturating_sub(visible);
                    self.ui.tab_list_scroll = (self.ui.tab_list_scroll + 1).min(max_scroll);
                    self.request_redraw();
                }
                _ => {}
            }
            return true;
        }
        if self.hints_open {
            match code {
                KITTY_KEY_ESCAPE => self.close_hints(),
                KITTY_KEY_ENTER => {
                    if let Some(index) = self.hint_target_index() {
                        if shift {
                            self.copy_hint(index);
                        } else {
                            self.open_hint(index);
                        }
                    }
                }
                KITTY_KEY_BACKSPACE => {
                    if self.hint_filter.pop().is_some() {
                        self.refresh_hint_pick();
                    }
                    self.request_redraw();
                }
                _ => {}
            }
            return true;
        }
        if self.list_mode.is_some() {
            match code {
                KITTY_KEY_ESCAPE => self.close_list(),
                KITTY_KEY_ENTER => {
                    let index = self.list_selected;
                    let copy = shift && self.list_mode == Some(ListMode::Unicode);
                    self.activate_list_item_with(index, copy);
                }
                KITTY_KEY_BACKSPACE => {
                    if self.list_query.pop().is_some() {
                        self.list_selected = 0;
                        self.refresh_list_entries();
                    }
                    self.request_redraw();
                }
                KITTY_KEY_UP => {
                    let n = self.list_entries.len();
                    self.list_selected = list_selection_step(self.list_selected, n, -1);
                    self.ensure_list_selection_visible();
                    self.request_redraw();
                }
                KITTY_KEY_DOWN => {
                    let n = self.list_entries.len();
                    self.list_selected = list_selection_step(self.list_selected, n, 1);
                    self.ensure_list_selection_visible();
                    self.request_redraw();
                }
                KITTY_KEY_PAGE_UP => {
                    if !self.list_entries.is_empty() {
                        self.list_selected = self.list_selected.saturating_sub(8);
                    }
                    self.ensure_list_selection_visible();
                    self.request_redraw();
                }
                KITTY_KEY_PAGE_DOWN => {
                    let n = self.list_entries.len();
                    if n > 0 {
                        self.list_selected = (self.list_selected + 8).min(n - 1);
                    }
                    self.ensure_list_selection_visible();
                    self.request_redraw();
                }
                KITTY_KEY_HOME => {
                    self.list_selected = 0;
                    self.ensure_list_selection_visible();
                    self.request_redraw();
                }
                KITTY_KEY_END => {
                    self.list_selected = self.list_entries.len().saturating_sub(1);
                    self.ensure_list_selection_visible();
                    self.request_redraw();
                }
                _ => {}
            }
            return true;
        }
        if self.palette_open {
            match code {
                KITTY_KEY_ESCAPE => self.close_palette(),
                KITTY_KEY_ENTER => {
                    if self.palette_rename {
                        let name = std::mem::take(&mut self.palette_query);
                        self.close_palette();
                        self.rename_active_tab(Some(&name));
                    } else if let Some(cmd) =
                        self.palette_filtered.get(self.palette_selected).copied()
                    {
                        self.close_palette();
                        self.execute_palette(cmd.id);
                    }
                }
                KITTY_KEY_BACKSPACE => {
                    if self.palette_query.pop().is_some() {
                        self.palette_selected = 0;
                        self.refresh_palette();
                    }
                    self.request_redraw();
                }
                KITTY_KEY_UP => {
                    let n = self.palette_filtered.len();
                    if n > 0 {
                        self.palette_selected = (self.palette_selected + n - 1) % n;
                        self.ensure_palette_selection_visible();
                    }
                    self.request_redraw();
                }
                KITTY_KEY_DOWN => {
                    let n = self.palette_filtered.len();
                    if n > 0 {
                        self.palette_selected = (self.palette_selected + 1) % n;
                        self.ensure_palette_selection_visible();
                    }
                    self.request_redraw();
                }
                _ => {}
            }
            return true;
        }
        if self.search_open {
            match code {
                KITTY_KEY_ESCAPE => self.toggle_search(),
                KITTY_KEY_ENTER => self.step_search(!shift),
                KITTY_KEY_BACKSPACE => {
                    if self.search_query.pop().is_some() {
                        self.recompute_search();
                    }
                    self.request_redraw();
                }
                _ => {}
            }
            return true;
        }
        false
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(super) fn overlay_text_input_active(&self) -> bool {
        self.ui.android_help
            || self.ui.android_storage_prompt
            || self.ui.theme_menu_open
            || self.ui.starship_menu_open
            || self.ui.settings_open
            || (self.ui.hosts_open && (self.hosts_editor.is_some() || self.ui.hosts_search_focus))
            || self.pending_paste.is_some()
            || self.pending_clipboard_read.is_some()
            || self.pending_zmodem.is_some()
            || self.has_rdp_modal()
            || self.ui.tab_list_open
            || self.hints_open
            || self.list_mode.is_some()
            || self.palette_open
            || self.search_open
    }

    /// Queue-driven IME preedit (composing text) shown without sending it.
    #[cfg(target_os = "android")]
    pub(crate) fn handle_ime_preedit(&mut self, text: &str) {
        if crate::android::guest_setup_modal_active() || self.storage_prompt_blocking() {
            if !self.ui.preedit.is_empty() {
                self.ui.preedit.clear();
                self.request_redraw();
            }
            return;
        }
        let mods = self.mobile_key_mods();
        if !text.is_empty()
            && text.chars().count() == 1
            && (mods & (KITTY_MOD_CTRL | KITTY_MOD_ALT | KITTY_MOD_SUPER)) != 0
        {
            let pending = text.to_string();
            self.ui.preedit.clear();
            self.handle_ime_commit(&pending);
            crate::android::reset_ime_input();
            self.request_redraw();
            return;
        }
        if self.display_active() && !self.overlay_text_input_active() {
            let _ = self.display_ime_preedit(text);
        }
        if self.ui.preedit != text {
            self.ui.preedit = text.to_string();
            self.request_redraw();
        }
    }

    /// Handle `InputConnection.sendKeyEvent` (Enter, Backspace, arrows, F-keys).
    #[cfg(target_os = "android")]
    pub(crate) fn handle_ime_key(&mut self, key_code: i32, meta_state: i32) {
        let Some((code, text, meta_mods)) = ime_key_event(key_code, meta_state) else {
            return;
        };
        let mods = self.mobile_key_mods() | meta_mods;
        if self.handle_overlay_ime_key(code, mods) {
            self.ui.preedit.clear();
            self.clear_mobile_key_mods();
            return;
        }
        self.emit_ime_key(code, text, meta_mods);
    }

    /// Handle `deleteSurroundingText(±)` from predictive keyboards.
    #[cfg(target_os = "android")]
    pub(crate) fn handle_ime_delete(&mut self, before: i32, after: i32) {
        let before = before.clamp(0, 128) as usize;
        let after = after.clamp(0, 128) as usize;
        if before == 0 && after == 0 {
            return;
        }
        if crate::android::guest_setup_modal_active() {
            self.ui.preedit.clear();
            return;
        }
        if self.ui.android_help
            || self.storage_prompt_blocking()
            || self.ui.theme_menu_open
            || self.ui.starship_menu_open
            || self.ui.settings_open
            || self.ui.hosts_open
            || self.pending_paste.is_some()
            || self.pending_clipboard_read.is_some()
            || self.pending_zmodem.is_some()
            || self.has_rdp_modal()
            || self.ui.tab_list_open
            || self.hints_open
            || self.list_mode.is_some()
            || self.palette_open
            || self.search_open
        {
            self.ui.preedit.clear();
            for _ in 0..before {
                let _ = self.handle_overlay_ime_key(KITTY_KEY_BACKSPACE, 0);
            }
            return;
        }
        if self.display_active() {
            self.clear_mobile_key_mods();
            self.display_ime_delete(before as i32, after as i32);
            return;
        }
        let mods = self.mobile_key_mods();
        let bytes = {
            let Some(tab) = self.tabs.get(self.active) else {
                return;
            };
            let mut out = Vec::new();
            for _ in 0..before {
                out.extend_from_slice(&encode_mobile_key_bytes(
                    &tab.terminal,
                    KITTY_KEY_BACKSPACE,
                    Some("\x7f".to_string()),
                    mods,
                ));
            }
            for _ in 0..after {
                out.extend_from_slice(&encode_mobile_key_bytes(
                    &tab.terminal,
                    KITTY_KEY_DELETE,
                    None,
                    mods,
                ));
            }
            out
        };
        self.clear_mobile_key_mods();
        self.submit_terminal_input(&bytes);
    }

    /// IME action button (Done/Send/Go/Search) behaves like Enter in a shell.
    #[cfg(target_os = "android")]
    pub(crate) fn handle_ime_action(&mut self, _action_id: i32) {
        let mods = self.mobile_key_mods();
        if self.handle_overlay_ime_key(KITTY_KEY_ENTER, mods) {
            self.ui.preedit.clear();
            self.clear_mobile_key_mods();
            return;
        }
        self.emit_ime_key(KITTY_KEY_ENTER, Some("\r".to_string()), 0);
    }

    pub(super) fn append_overlay_text(&mut self, text: &str) {
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if filtered.is_empty() {
            return;
        }
        if self.ui.hosts_open {
            self.hosts_append_text(&filtered);
            self.request_redraw();
            return;
        }
        if self.search_open {
            self.search_query.push_str(&filtered);
            self.recompute_search();
        } else if self.palette_open {
            self.palette_query.push_str(&filtered);
            self.palette_selected = 0;
            if !self.palette_rename {
                self.refresh_palette();
            }
        } else if self.list_mode.is_some() {
            self.list_query.push_str(&filtered);
            self.list_selected = 0;
            self.refresh_list_entries();
        } else {
            return;
        }
        self.request_redraw();
    }

    /// Handle a single-letter Ctrl/Alt keybar combo committed through the
    /// IME while a text overlay is open. Returns true when consumed.
    pub(super) fn overlay_ime_shortcut(&mut self, text: &str) -> bool {
        let mods = self.mobile_key_mods();
        let ctrl = (mods & KITTY_MOD_CTRL) != 0;
        let alt = (mods & KITTY_MOD_ALT) != 0;
        if !(ctrl || alt) {
            return false;
        }
        let mut chars = text.chars();
        let Some(letter) = chars.next().filter(|c| c.is_ascii_alphabetic()) else {
            return false;
        };
        if chars.next().is_some() {
            return false;
        }
        let letter = letter.to_ascii_lowercase();
        if ctrl && letter == 'v' {
            if let Some(clip) = self.clipboard_fetch() {
                self.append_overlay_text(&clip);
            }
        } else if ctrl && letter == 'u' && self.ui.hosts_open {
            if self.hosts_editor.is_some() {
                if let Some(editor) = self.hosts_editor.as_mut() {
                    editor.clear_focus();
                }
            } else {
                self.hosts_clear_search();
            }
            self.request_redraw();
        } else if ctrl && letter == 'u' && self.list_mode.is_some() {
            self.list_query.clear();
            self.list_selected = 0;
            self.refresh_list_entries();
            self.request_redraw();
        } else if self.search_open && ctrl && letter == 'f' {
            self.search_case = !self.search_case;
            self.recompute_search();
            self.request_redraw();
        } else if self.search_open && alt && letter == 'r' {
            self.search_regex = !self.search_regex;
            self.recompute_search();
            self.request_redraw();
        } else if self.search_open && alt && letter == 'w' {
            self.search_whole_word = !self.search_whole_word;
            self.recompute_search();
            self.request_redraw();
        }
        true
    }

    pub(crate) fn handle_ime_commit(&mut self, text: &str) {
        self.ui.preedit.clear();
        #[cfg(target_os = "android")]
        if crate::android::guest_setup_modal_active() {
            return;
        }
        if self.rdp_credential.is_some() {
            self.rdp_credential_append(text);
            self.clear_mobile_key_mods();
            return;
        }
        if self.has_rdp_tofu() {
            self.clear_mobile_key_mods();
            return;
        }
        if self.ui.hosts_open {
            if !self.overlay_ime_shortcut(text) {
                self.hosts_append_text(text);
            }
            self.clear_mobile_key_mods();
            return;
        }
        if self.ui.android_help
            || self.storage_prompt_blocking()
            || self.ui.settings_open
            || self.ui.theme_menu_open
            || self.ui.starship_menu_open
            || self.pending_paste.is_some()
            || self.pending_clipboard_read.is_some()
            || self.pending_zmodem.is_some()
        {
            return;
        }
        if self.ui.tab_list_open {
            return;
        }
        if self.hints_open {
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
            return;
        }
        if self.list_mode.is_some() {
            if !self.overlay_ime_shortcut(text) {
                self.append_overlay_text(text);
            }
            self.clear_mobile_key_mods();
            return;
        }
        if self.palette_open {
            if !self.overlay_ime_shortcut(text) {
                self.append_overlay_text(text);
            }
            self.clear_mobile_key_mods();
            return;
        }
        if self.search_open {
            if !self.overlay_ime_shortcut(text) {
                self.append_overlay_text(text);
            }
            self.clear_mobile_key_mods();
            return;
        }
        if text.is_empty() {
            return;
        }
        if self.display_active() {
            if self.mobile_key_mods() != 0 {
                let mut chars = text.chars();
                if let (Some(ch), None) = (chars.next(), chars.next()) {
                    if self.display_mobile_ascii_key(ch) {
                        self.clear_mobile_key_mods();
                        self.sync_display_modifiers();
                        return;
                    }
                }
            }
            self.clear_mobile_key_mods();
            self.display_ime_commit(text);
            return;
        }
        self.last_input = Instant::now();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = None;
        }
        // Soft keyboards usually deliver characters as key events, but some
        // (gesture typing, clipboard suggestions) send an IME commit instead.
        // Honor all mobile keybar latches (Ctrl/Alt/Shift/Super) and preserve
        // sticky modifiers via `clear_mobile_key_mods`.
        let mobile_mods = self.mobile_key_mods();
        let provisional = mobile_mods == 0
            && self.ui.grid.is_some()
            && !text.chars().any(char::is_control);
        let mut pending = None;
        if provisional {
            if let Some(tab) = self.tabs.get(self.active) {
                let (cursor_col, cursor_row) = tab.terminal.cursor_position();
                if tab.terminal.scroll_offset == 0 {
                    if let Some((line_generation, _)) =
                        tab.terminal.view_line_with_generation(cursor_row, 0)
                    {
                        pending = Some((cursor_col, cursor_row, line_generation));
                    }
                }
            }
        }
        if mobile_mods != 0 {
            let mut kitty_mods = mobile_mods;
            if self.modifiers.shift_key() {
                kitty_mods |= KITTY_MOD_SHIFT;
            }
            if self.modifiers.alt_key() {
                kitty_mods |= KITTY_MOD_ALT;
            }
            if self.modifiers.control_key() {
                kitty_mods |= KITTY_MOD_CTRL;
            }
            if self.modifiers.meta_key() {
                kitty_mods |= KITTY_MOD_SUPER;
            }
            self.clear_mobile_key_mods();
            let bytes = self
                .tabs
                .get(self.active)
                .map(|tab| encode_ime_commit(&tab.terminal, text, kitty_mods))
                .unwrap_or_default();
            self.send_active(&bytes);
        } else {
            self.send_active(text.as_bytes());
            if let Some((col, row, line_generation)) = pending {
                let now = Instant::now();
                let (text, col, row, line_generation) =
                    if let Some(previous) = self.ui.pending_commit.as_ref() {
                        if previous.expires > now
                            && previous.row == row
                            && previous.col == col
                            && previous.line_generation == line_generation
                        {
                            (
                                format!("{}{}", previous.text, text),
                                previous.col,
                                previous.row,
                                previous.line_generation,
                            )
                        } else {
                            (text.to_string(), col, row, line_generation)
                        }
                    } else {
                        (text.to_string(), col, row, line_generation)
                    };
                self.ui.pending_commit = Some(crate::ui::PendingCommit {
                    text,
                    row,
                    col,
                    line_generation,
                    expires: now + crate::ui::PENDING_COMMIT_TIMEOUT,
                });
            }
        }
        self.request_redraw();
    }
}
