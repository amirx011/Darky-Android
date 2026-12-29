use crate::*;

/// Result of the final step when Android's Back button is not dismissed by
/// an open overlay.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BrowserBackStep {
    CloseKeyboard,
    ClearSelection,
    Exit,
}

/// Back dismisses one layer at a time: the soft keyboard first, then any
/// text selection, and only then leaves the task.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn browser_back_step(mobile_keyboard: bool, has_selection: bool) -> BrowserBackStep {
    if mobile_keyboard {
        BrowserBackStep::CloseKeyboard
    } else if has_selection {
        BrowserBackStep::ClearSelection
    } else {
        BrowserBackStep::Exit
    }
}

impl App {
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn browser_back_final_step(&mut self) {
        let has_selection = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.selection.is_some());
        match browser_back_step(self.ui.mobile_keyboard, has_selection) {
            BrowserBackStep::CloseKeyboard => self.set_soft_keyboard(false),
            BrowserBackStep::ClearSelection => {
                self.clear_active_selection();
                self.request_redraw();
            }
            BrowserBackStep::Exit => {
                self.flush_save();
                self.save_session();
                #[cfg(target_os = "android")]
                crate::android::move_task_to_back();
            }
        }
    }

    pub(crate) fn set_soft_keyboard(&mut self, show: bool) {
        #[cfg(target_os = "android")]
        {
            if show {
                crate::android::show_soft_keyboard();
            } else {
                crate::android::hide_soft_keyboard();
            }
            log::info!(
                "soft keyboard show={show} document={:?}",
                crate::android::content_rect()
            );
        }
        self.ui.mobile_keyboard = show;
        self.ui.ime_request_grace_until = Some(Instant::now() + Duration::from_millis(350));
        self.request_redraw();
    }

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
    fn touch_contact_press(&mut self, finger: FingerId, x: f32, y: f32) {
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

    fn touch_contact_move(&mut self, finger: FingerId, x: f32, y: f32) {
        if let Some(contact) = self.touches.iter_mut().find(|c| c.finger == finger) {
            contact.pos = (x, y);
        }
    }

    fn touch_contact_release(&mut self, finger: FingerId) {
        self.touches.retain(|c| c.finger != finger);
        if self.touches.len() < 2 {
            self.pinch = None;
        }
    }

    /// Pinch zoom is only allowed on the terminal viewport itself; touches
    /// that begin on the keybar, settings, dropdown or an overlay must remain
    /// ordinary multi-touch controls.
    fn touch_allows_pinch(&self, touch: &TouchGesture) -> bool {
        !touch.keybar
            && !touch.panel
            && !touch.dropdown
            && !self.ui.settings_open
            && !self.ui.tab_list_open
            && !self.palette_open
            && self.list_mode.is_none()
            && self.pending_paste.is_none()
            && self.pending_clipboard_read.is_none()
            && self.pending_zmodem.is_none()
    }

    fn pinch_second_finger_in_terminal(&self) -> bool {
        self.touches
            .iter()
            .skip(1)
            .all(|contact| self.pointer_in_terminal(contact.start.0, contact.start.1))
    }

    /// Update two-finger pinch zoom from the first two active contacts.
    fn update_pinch(&mut self) {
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
    }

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
        self.last_input = Instant::now();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.selection = None;
        }
        self.send_active(pending.as_bytes());
        #[cfg(target_os = "android")]
        crate::android::reset_ime_input();
        self.request_redraw();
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
    fn submit_terminal_input(&mut self, bytes: &[u8]) {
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
    fn emit_ime_key(&mut self, code: u32, text: Option<String>, extra_mods: u8) {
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

    /// Route IME / keybar special keys (Backspace, Enter, Escape, arrows) to whichever
    /// modal/overlay is currently open so soft-keyboard edits never leak into
    /// the background shell.
    fn handle_overlay_ime_key(&mut self, code: u32, mods: u8) -> bool {
        #[cfg(target_os = "android")]
        if crate::android::guest_setup_modal_active() {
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

    /// Queue-driven IME preedit (composing text) shown without sending it.
    #[cfg(target_os = "android")]
    pub(crate) fn handle_ime_preedit(&mut self, text: &str) {
        if crate::android::guest_setup_modal_active() {
            if !self.ui.preedit.is_empty() {
                self.ui.preedit.clear();
                self.request_redraw();
            }
            return;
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
            || self.ui.theme_menu_open
            || self.ui.starship_menu_open
            || self.ui.settings_open
            || self.pending_paste.is_some()
            || self.pending_clipboard_read.is_some()
            || self.pending_zmodem.is_some()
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

    fn combined_hardware_mods(&self) -> ModifiersState {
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
        // expect their press/release events.
        if modifier_only && (kitty_flags & KITTY_KB_ALL_KEYS) == 0 {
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

    fn append_overlay_text(&mut self, text: &str) {
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if filtered.is_empty() {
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
    fn overlay_ime_shortcut(&mut self, text: &str) -> bool {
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
        if self.ui.android_help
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
                if self.ui.settings_open
                    && !self.ui.panel_rect.is_some_and(|r| r.contains(x, y))
                    && !self.ui.android_help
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
                    if pinch_ok {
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
                // A tap outside the settings panel dismisses it without
                // activating the control underneath.
                if self.ui.settings_open
                    && !self.ui.panel_rect.is_some_and(|r| r.contains(x, y))
                    && !self.ui.android_help
                {
                    self.close_settings();
                    return true;
                }
                // Touch controls defer activation to release so a drag
                // anywhere on the settings panel scrolls it. Sliders are the
                // exception: they need immediate press-and-drag adjustment.
                if self.ui.settings_open && self.ui.panel_rect.is_some_and(|r| r.contains(x, y)) {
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

    fn overlay_touch_active(&self) -> bool {
        self.palette_open || self.list_mode.is_some() || self.ui.tab_list_open
    }

    /// Logical row height of the topmost scrollable overlay, scaled to
    /// physical pixels for touch-drag distance conversion.
    fn overlay_touch_row_height(&self) -> f32 {
        let logical = if self.ui.tab_list_open {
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

    fn handle_overlay_touch_tap(&mut self, x: f32, y: f32, event_loop: &dyn ActiveEventLoop) {
        let hit = self.ui.hit_at(x, y).cloned();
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

    /// Turn a stationary press on the terminal into word selection. Runs from
    /// `about_to_wait` once the finger has been held for `TOUCH_LONG_PRESS`.
    pub(crate) fn trigger_touch_long_press(&mut self) {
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
                        if touch.dropdown {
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
        {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn keybar_touch(finger: FingerId) -> TouchGesture {
        TouchGesture {
            finger,
            start: (80.0, 700.0),
            last: (80.0, 700.0),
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
        }
    }

    #[test]
    fn keybar_multi_touch_pinch_is_ignored_and_font_size_stays() {
        let mut app = App::new_for_test();
        let initial_font = app.config.font_size;
        let primary = FingerId::from_raw(1);
        let second = FingerId::from_raw(2);

        app.touch = Some(keybar_touch(primary));
        app.touch_contact_press(primary, 80.0, 700.0);
        // Second finger touchdown while the primary gesture is on the keybar.
        app.touch_contact_press(second, 220.0, 560.0);

        assert!(
            !app.touch_allows_pinch(app.touch.as_ref().expect("primary touch")),
            "keybar gestures must not start pinch zoom"
        );
        app.update_pinch();
        assert!(app.pinch.is_none());
        assert_eq!(app.config.font_size, initial_font);

        // Even moving both fingers apart must not change the font size.
        app.handle_touch_moved(second, 380.0, 420.0);
        assert!(app.pinch.is_none());
        assert_eq!(app.config.font_size, initial_font);
    }

    #[test]
    fn ime_grace_window_ignores_stale_not_visible_report() {
        let mut app = App::new_for_test();
        app.set_soft_keyboard(true);
        assert!(app.ui.mobile_keyboard);
        let deadline = app
            .ui
            .ime_request_grace_until
            .expect("set_soft_keyboard must arm grace window");

        app.apply_reported_keyboard_visibility(
            false,
            deadline
                .checked_sub(Duration::from_millis(100))
                .expect("grace deadline is in the future"),
        );
        assert!(
            app.ui.mobile_keyboard,
            "stale IME hidden report inside grace window must be ignored"
        );

        app.apply_reported_keyboard_visibility(false, deadline + Duration::from_millis(1));
        assert!(
            !app.ui.mobile_keyboard,
            "IME hidden report after grace window must update state"
        );
    }

    #[test]
    fn overlay_ctrl_v_clears_modifier_and_does_not_insert_v() {
        let mut app = App::new_for_test();
        app.ui.mobile_ctrl = true;
        app.search_open = true;
        app.search_query.clear();
        assert_eq!(app.mobile_key_mods() & KITTY_MOD_CTRL, KITTY_MOD_CTRL);

        app.handle_ime_commit("v");

        assert!(
            !app.ui.mobile_ctrl,
            "Ctrl must be consumed by the paste shortcut"
        );
        assert_eq!(app.mobile_key_mods(), 0);
        assert!(
            app.search_query.is_empty(),
            "Ctrl+V must not append a literal 'v' to the search query"
        );
    }

    struct CapturePty {
        dir: std::path::PathBuf,
        file: std::path::PathBuf,
        _rx: std::sync::mpsc::Receiver<PtyEvent>,
    }

    fn spawn_capture_pty(app: &mut App, tag: &str, count: usize) -> (u32, CapturePty) {
        let dir = std::env::temp_dir().join(format!(
            "darky-ime-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("capture.bin");
        let script = format!(
            "stty raw -echo && printf 'DARKY_PTY_READY\\n' && dd bs=1 count={} of={} 2>/dev/null",
            count,
            file.display()
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let pty_id = app
            .pty
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                Some(vec!["/bin/sh".to_string(), "-c".to_string(), script]),
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn capture shell");
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut ready = false;
        while Instant::now() < deadline && !ready {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(PtyEvent::Data { data }) => {
                    ready = String::from_utf8_lossy(&data).contains("DARKY_PTY_READY");
                }
                Ok(_) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        assert!(ready, "capture shell did not become ready");
        (
            pty_id,
            CapturePty {
                dir,
                file,
                _rx: rx,
            },
        )
    }

    fn wait_for_capture(capture: &CapturePty, expected: &[u8]) {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut captured = Vec::new();
        while Instant::now() < deadline {
            captured = std::fs::read(&capture.file).unwrap_or_default();
            if captured.len() >= expected.len() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(captured, expected);
    }

    fn attach_test_tab(app: &mut App, pty_id: u32) {
        let mut tab = crate::test_tab(1, 1);
        tab.pty = Some(pty_id);
        app.tabs.push(tab);
        app.active = 0;
    }

    #[test]
    fn flush_and_reset_ime_state_commits_preedit_before_clearing() {
        let mut app = App::new_for_test();
        let (pty_id, capture) = spawn_capture_pty(&mut app, "flush", 4);
        attach_test_tab(&mut app, pty_id);
        app.ui.preedit = "docu".to_string();
        app.ui.pending_commit = Some(crate::ui::PendingCommit {
            text: "old".to_string(),
            row: 0,
            col: 0,
            line_generation: 0,
            expires: Instant::now() + Duration::from_secs(10),
        });

        app.flush_and_reset_ime_state();

        assert!(app.ui.preedit.is_empty());
        assert!(app.ui.pending_commit.is_none());
        wait_for_capture(&capture, b"docu");
        let _ = app.pty.close(pty_id);
        let _ = std::fs::remove_dir_all(&capture.dir);
    }

    #[test]
    fn reset_ime_state_drops_preedit_without_committing() {
        let mut app = App::new_for_test();
        let (pty_id, capture) = spawn_capture_pty(&mut app, "reset", 3);
        attach_test_tab(&mut app, pty_id);
        app.ui.preedit = "abc".to_string();

        app.reset_ime_state();

        assert!(app.ui.preedit.is_empty());
        assert!(app.ui.pending_commit.is_none());
        std::thread::sleep(Duration::from_millis(250));
        let captured = std::fs::read(&capture.file).unwrap_or_default();
        assert!(
            captured.is_empty(),
            "reset_ime_state must not commit preedit, got {captured:?}"
        );
        let _ = app.pty.close(pty_id);
        let _ = std::fs::remove_dir_all(&capture.dir);
    }

    #[test]
    fn activating_ctrl_or_alt_flushes_preedit() {
        for (key, tag) in [(MobileKey::Ctrl, "ctrl"), (MobileKey::Alt, "alt")] {
            let mut app = App::new_for_test();
            let (pty_id, capture) = spawn_capture_pty(&mut app, tag, 3);
            attach_test_tab(&mut app, pty_id);
            app.ui.preedit = "abc".to_string();

            app.handle_mobile_key_action(key);

            assert!(app.ui.preedit.is_empty(), "{key:?} must clear preedit");
            if key == MobileKey::Ctrl {
                assert!(app.ui.mobile_ctrl, "Ctrl must remain armed");
            } else {
                assert!(app.ui.mobile_alt, "Alt must remain armed");
            }
            wait_for_capture(&capture, b"abc");
            let _ = app.pty.close(pty_id);
            let _ = std::fs::remove_dir_all(&capture.dir);
        }
    }

    #[test]
    fn keybar_tab_flushes_preedit_before_tab_key() {
        let mut app = App::new_for_test();
        let (pty_id, capture) = spawn_capture_pty(&mut app, "tab", 5);
        attach_test_tab(&mut app, pty_id);
        app.ui.preedit = "Docu".to_string();

        app.handle_mobile_key_action(MobileKey::Tab);

        assert!(app.ui.preedit.is_empty());
        wait_for_capture(&capture, b"Docu\t");
        let _ = app.pty.close(pty_id);
        let _ = std::fs::remove_dir_all(&capture.dir);
    }

    #[test]
    fn browser_back_dismisses_keyboard_before_selection() {
        let mut app = App::new_for_test();
        let mut tab = crate::test_tab(1, 1);
        tab.selection = Some(Selection {
            anchor: (0, 0),
            head: (0, 2),
            mode: SelectionMode::Linear,
        });
        app.tabs.push(tab);
        app.active = 0;
        app.ui.mobile_keyboard = true;

        app.browser_back_final_step();
        assert!(!app.ui.mobile_keyboard, "first Back closes the keyboard");
        assert!(
            app.tabs[0].selection.is_some(),
            "first Back must keep the active selection"
        );

        app.browser_back_final_step();
        assert!(
            app.tabs[0].selection.is_none(),
            "second Back clears the active selection"
        );
    }
}
