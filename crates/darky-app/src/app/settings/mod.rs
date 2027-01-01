use crate::*;

/// Write XON to the specific pane whose flow-control banner was tapped.
pub(crate) fn resume_flow_on_pane(
    tabs: &mut [Tab],
    tab_id: usize,
    mut write: impl FnMut(u32, &[u8]),
) {
    if let Some(tab) = tabs.iter_mut().find(|tab| tab.id == tab_id) {
        tab.flow_paused = false;
        if let Some(pty_id) = tab.pty {
            write(pty_id, b"\x11");
        }
    }
}

impl App {
    pub(crate) fn toggle_block_selection(&mut self) {
        self.selection_block = !self.selection_block;
        let mode = if self.selection_block {
            SelectionMode::Block
        } else {
            SelectionMode::Linear
        };
        if let Some(tab) = self.tabs.get_mut(self.active) {
            if let Some(selection) = &mut tab.selection {
                selection.mode = mode;
            }
        }
        self.request_redraw();
    }

    #[cfg(target_os = "android")]
    pub(crate) fn refresh_android_rc_state(&mut self) {
        let (enabled, token) = crate::android::rc_intent_state();
        self.ui.android_rc_enabled = enabled;
        self.ui.android_rc_token = token;
    }

    #[cfg(target_os = "android")]
    pub(crate) fn refresh_android_boot_state(&mut self) {
        self.ui.android_boot_enabled = crate::android::boot_enabled();
    }

    pub(crate) fn toggle_settings(&mut self) {
        if self.storage_prompt_blocking() {
            return;
        }
        self.ui.settings_open = !self.ui.settings_open;
        if self.ui.settings_open {
            #[cfg(target_os = "android")]
            {
                self.refresh_android_rc_state();
                self.refresh_android_boot_state();
                self.ui.preedit.clear();
                self.set_soft_keyboard(false);
            }
        }
        self.ui.theme_menu_open = false;
        self.ui.starship_menu_open = false;
        self.ui.android_help = false;
        self.ui.android_reset_confirm = false;
        self.ui.android_restore_confirm = false;
        self.ui.settings_scroll = 0.0;
        self.ui.dropdown_scroll = 0;
        self.ui.settings_notice = None;
        self.ui.shell_notice = None;
        self.ui.drag_slider = None;
        self.request_redraw();
    }

    pub(crate) fn close_settings(&mut self) {
        self.ui.settings_open = false;
        self.ui.theme_menu_open = false;
        self.ui.starship_menu_open = false;
        self.ui.android_help = false;
        self.ui.android_reset_confirm = false;
        self.ui.android_restore_confirm = false;
        self.ui.settings_scroll = 0.0;
        self.ui.dropdown_scroll = 0;
        self.ui.settings_notice = None;
        self.ui.shell_notice = None;
        self.ui.drag_slider = None;
        self.request_redraw();
    }

    pub(crate) fn pick_starship_theme(&mut self, palette: &str) {
        let msg = messages(self.lang);
        let path = integrations::starship_config_path();
        match integrations::apply_starship_palette(&path, palette) {
            Ok(()) => {
                self.config.starship_theme = palette.to_string();
                let short = integrations::palette_short(palette);
                let label = self
                    .presets
                    .themes
                    .get(short)
                    .map(|theme| i18n::theme_label(self.lang, short, &theme.name))
                    .unwrap_or_else(|| palette.to_string());
                if integrations::find_starship().is_some() {
                    match integrations::enable_starship_prompt(&self.config.shell) {
                        Ok(_) => {
                            self.ui.settings_notice =
                                Some((fmt_arg(msg.starship_saved, &label), false));
                        }
                        Err(err) => {
                            self.ui.settings_notice =
                                Some((format!("{}{err}", msg.starship_init_failed), true));
                        }
                    }
                } else {
                    self.start_starship_install();
                }
                self.schedule_save();
            }
            Err(err) => {
                self.ui.settings_notice = Some((format!("{}{err}", msg.starship_failed), true));
            }
        }
        self.request_redraw();
    }

    pub(crate) fn start_starship_install(&mut self) {
        if self.starship_installing {
            return;
        }
        self.starship_installing = true;
        self.ui.settings_notice =
            Some((messages(self.lang).starship_installing.to_string(), false));
        let slot = Arc::clone(&self.starship_install_slot);
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let outcome = integrations::install_starship_local();
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(outcome);
            }
            proxy.wake_up();
        });
        self.request_redraw();
    }

    pub(crate) fn poll_starship_install(&mut self) {
        let result = self
            .starship_install_slot
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        let Some(outcome) = result else {
            return;
        };
        self.starship_installing = false;
        let msg = messages(self.lang);
        match outcome {
            Ok(_) => match integrations::enable_starship_prompt(&self.config.shell) {
                Ok(_) => {
                    self.ui.settings_notice = Some((msg.starship_installed.to_string(), false));
                }
                Err(err) => {
                    self.ui.settings_notice =
                        Some((format!("{}{err}", msg.starship_init_failed), true));
                }
            },
            Err(err) => {
                self.ui.settings_notice =
                    Some((format!("{}{err}", msg.starship_install_failed), true));
            }
        }
        self.request_redraw();
    }

    fn shell_label(msg: &i18n::Msg, id: &str) -> &'static str {
        match id {
            "zsh" => msg.shell_zsh,
            "fish" => msg.shell_fish,
            _ => msg.shell_bash,
        }
    }

    fn apply_guest_shell_choice(&mut self, id: &str) {
        let msg = messages(self.lang);
        let label = Self::shell_label(msg, id);
        self.config.shell = id.to_string();
        #[cfg_attr(not(target_os = "android"), allow(unused_mut))]
        let mut notice = (fmt_arg(msg.shell_set, label), false);
        #[cfg(target_os = "android")]
        {
            darky_core::pty::set_android_guest_shell(Some(id));
            if integrations::find_starship().is_some() {
                if let Err(err) = integrations::enable_starship_prompt(&self.config.shell) {
                    notice = (format!("{}{err}", msg.starship_init_failed), true);
                }
            }
        }
        self.ui.shell_notice = Some(notice);
        self.apply_config();
        self.schedule_save();
        self.request_redraw();
    }

    pub(crate) fn select_shell(&mut self, id: &str) {
        #[cfg(target_os = "android")]
        {
            let msg = messages(self.lang);
            if !integrations::SHELL_IDS.contains(&id) {
                return;
            }
            if darky_core::pty::android_guest_shell(id).is_some() {
                self.apply_guest_shell_choice(id);
                return;
            }
            if self.ui.shell_installing {
                return;
            }
            self.ui.shell_installing = true;
            self.ui.shell_notice = Some((msg.shell_installing.to_string(), false));
            let slot = Arc::clone(&self.shell_install_slot);
            let proxy = self.proxy.clone();
            let target = id.to_string();
            std::thread::spawn(move || {
                let outcome = integrations::install_guest_shell(&target).map(|_| ());
                if let Ok(mut guard) = slot.lock() {
                    *guard = Some((target, outcome));
                }
                proxy.wake_up();
            });
            self.request_redraw();
        }
        #[cfg(not(target_os = "android"))]
        let _ = id;
    }

    pub(crate) fn poll_shell_install(&mut self) {
        let result = self
            .shell_install_slot
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        let Some((id, outcome)) = result else {
            return;
        };
        self.ui.shell_installing = false;
        let msg = messages(self.lang);
        match outcome {
            Ok(_) => self.apply_guest_shell_choice(&id),
            Err(err) => {
                self.ui.shell_notice = Some((format!("{}{err}", msg.shell_install_failed), true));
            }
        }
        self.request_redraw();
    }

    #[cfg(target_os = "android")]
    pub(crate) fn poll_android_shared_files(&mut self) {
        let msg = messages(self.lang);
        for guest_path in crate::android::take_shared_files() {
            let text = fmt_arg(msg.android_shared_saved, &guest_path);
            self.show_toast(text, false);
        }
    }

    #[cfg(target_os = "android")]
    pub(crate) fn poll_android_rootfs_task(&mut self) {
        let msg = messages(self.lang);
        while let Some(outcome) = crate::android::poll_rootfs_task() {
            match outcome {
                crate::android::RootfsTaskOutcome::Backup(Ok(bytes)) => {
                    self.ui.android_backup_running = false;
                    self.ui.android_rootfs_usage = Some(bytes);
                    self.ui.settings_notice = Some((msg.android_backup_done.to_string(), false));
                    self.show_toast(msg.android_backup_done, false);
                }
                crate::android::RootfsTaskOutcome::Backup(Err(err)) => {
                    self.ui.android_backup_running = false;
                    log::warn!("Android rootfs backup failed: {err}");
                    self.ui.settings_notice =
                        Some((format!("{}: {err}", msg.android_backup_failed), true));
                    self.show_toast(msg.android_backup_failed, true);
                }
                crate::android::RootfsTaskOutcome::Usage(Ok(bytes)) => {
                    self.ui.android_rootfs_usage = Some(bytes);
                    self.request_redraw();
                }
                crate::android::RootfsTaskOutcome::Usage(Err(err)) => {
                    log::warn!("Android rootfs usage failed: {err}");
                    self.show_toast(msg.android_rootfs_usage_unavailable, true);
                }
            }
        }
    }

    pub(crate) fn update_slider(&mut self, kind: SliderKind, rect: Rect, x: f32) {
        let t = if rect.w > 0.0 {
            ((x - rect.x) / rect.w).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (min, max) = kind.range();
        let raw = min + (max - min) * t;
        match kind {
            SliderKind::FontSize => {
                self.config.font_size = raw.round().clamp(10.0, 22.0);
            }
            SliderKind::LineHeight => {
                self.config.line_height = ((raw * 100.0).round() / 100.0).clamp(1.0, 1.6);
            }
            SliderKind::Padding => {
                self.config.padding = raw.round().clamp(0.0, 28.0);
            }
        }
        self.apply_config();
        self.schedule_save();
    }

    pub(crate) fn toggle_settings_section(&mut self, section: SettingsSection) {
        let open = &mut self.ui.settings_sections_open[section.index()];
        *open = !*open;
        self.request_redraw();
    }

    pub(crate) fn reset_configuration_defaults(&mut self) {
        self.config = Config::defaults(&self.presets);
        darky_core::pty::set_android_guest_shell(None);
        self.ui.theme_menu_open = false;
        self.ui.starship_menu_open = false;
        self.ui.settings_sections_open = SettingsSection::DEFAULT_OPEN;
        self.ui.settings_notice = None;
        self.ui.shell_notice = None;
        self.ui.android_reset_confirm = false;
        self.ui.android_restore_confirm = false;
        self.ui.drag_slider = None;
        self.ui.settings_scroll = 0.0;
        self.ui.dropdown_scroll = 0;
        self.apply_config();
        self.schedule_save();
    }

    pub(crate) fn handle_hit(
        &mut self,
        hit: HitBox,
        _x: f32,
        _y: f32,
        event_loop: &dyn ActiveEventLoop,
    ) {
        let keep_menu = matches!(
            hit.action,
            HitAction::ThemeMenuToggle
                | HitAction::Theme(_)
                | HitAction::StarshipMenuToggle
                | HitAction::StarshipPick(_)
        );
        if !keep_menu {
            self.ui.theme_menu_open = false;
            self.ui.starship_menu_open = false;
        }
        match hit.action {
            HitAction::PaletteItem(index) => {
                if self.palette_open {
                    if let Some(cmd) = self.palette_filtered.get(index).copied() {
                        self.close_palette();
                        self.execute_palette(cmd.id);
                    }
                }
            }
            HitAction::PasteConfirm => self.confirm_paste(),
            HitAction::PasteCancel => self.cancel_paste(),
            HitAction::ClipboardReadConfirm => self.confirm_clipboard_read(),
            HitAction::ClipboardReadCancel => self.cancel_clipboard_read(),
            HitAction::ZmodemConfirm => self.confirm_zmodem(),
            HitAction::ZmodemCancel => self.cancel_zmodem(),
            HitAction::RdpTofuAccept => self.confirm_rdp_tofu(),
            HitAction::RdpTofuReject => self.reject_rdp_tofu(),
            HitAction::RdpCredentialField(field) => self.focus_rdp_credential_field(field),
            HitAction::RdpCredentialConnect => self.submit_rdp_credential(),
            HitAction::RdpCredentialCancel => self.cancel_rdp_credential(),
            HitAction::Osc52ReadPolicyToggle => {
                self.config.osc52_read_policy =
                    next_osc52_read_policy(&self.config.osc52_read_policy).to_string();
                self.apply_config();
                self.schedule_save();
            }
            HitAction::SearchBar =>
            {
                #[cfg(target_os = "android")]
                if self.search_open && !self.ui.mobile_keyboard {
                    self.set_soft_keyboard(true);
                }
            }
            HitAction::SearchCase => {
                self.search_case = !self.search_case;
                self.recompute_search();
                self.request_redraw();
            }
            HitAction::SearchRegex => {
                self.search_regex = !self.search_regex;
                self.recompute_search();
                self.request_redraw();
            }
            HitAction::SearchWholeWord => {
                self.search_whole_word = !self.search_whole_word;
                self.recompute_search();
                self.request_redraw();
            }
            HitAction::SearchPrev => self.step_search(false),
            HitAction::SearchNext => self.step_search(true),
            HitAction::SearchClose => {
                if self.search_open {
                    self.toggle_search();
                }
            }
            HitAction::CursorStyle(style) => {
                self.config.cursor_style = style;
                self.apply_config();
                self.schedule_save();
            }
            HitAction::CursorBlinkToggle => {
                self.config.cursor_blink = !self.config.cursor_blink;
                self.apply_config();
                self.schedule_save();
            }
            HitAction::CloseOnExitToggle => {
                self.config.close_on_exit = !self.config.close_on_exit;
                self.apply_config();
                self.schedule_save();
            }
            HitAction::ConfirmPasteToggle => {
                self.config.confirm_paste = !self.config.confirm_paste;
                self.apply_config();
                self.schedule_save();
            }
            HitAction::AllowOsc52Toggle => {
                self.config.allow_osc52 = !self.config.allow_osc52;
                self.apply_config();
                self.schedule_save();
            }
            HitAction::RdpClipboardToggle => {
                self.config.rdp_clipboard_enabled = !self.config.rdp_clipboard_enabled;
                self.apply_config();
                self.schedule_save();
            }
            HitAction::DisplayBarCollapse => self.toggle_display_bar(),
            HitAction::DisplayModeToggle => self.toggle_display_trackpad(),
            HitAction::DisplayKeyboardToggle => {
                let show = !self.ui.mobile_keyboard;
                self.set_soft_keyboard(show);
            }
            HitAction::DisplayKeybarToggle => self.toggle_display_keybar(),
            HitAction::DisplayRightClick => self.send_display_right_click(),
            HitAction::DisplayZoomReset => self.reset_display_zoom(),
            HitAction::DisplayClose => {
                let local_display_running = self
                    .tabs
                    .get(self.active)
                    .is_some_and(|tab| tab.kind.is_local_display())
                    && crate::display::is_running();
                if local_display_running {
                    let msg = messages(self.lang);
                    crate::display::stop();
                    if let Some(renderer) = self.renderer.as_mut() {
                        renderer.clear_display_surface();
                    }
                    self.show_toast(msg.local_display_stopped_toast, false);
                    self.request_redraw();
                } else if self.display_active() {
                    self.close_tab(self.active);
                    self.after_tab_closed(event_loop);
                }
            }
            HitAction::LocalDisplayAutoStartToggle => {
                self.config.local_display_auto_start = !self.config.local_display_auto_start;
                self.schedule_save();
                self.request_redraw();
            }
            HitAction::LocalDisplayStartStop => {
                let msg = messages(self.lang);
                if crate::display::is_running() {
                    crate::display::stop();
                    if let Some(renderer) = self.renderer.as_mut() {
                        renderer.clear_display_surface();
                    }
                    self.show_toast(msg.local_display_stopped_toast, false);
                } else if crate::display::start_default().is_ok() {
                    self.sync_display_foreground();
                    self.show_toast(msg.local_display_started, false);
                } else {
                    self.show_toast(msg.local_display_error, true);
                }
                self.request_redraw();
            }
            HitAction::RdpPaneReconnect => {
                let current = self
                    .tabs
                    .get(self.active)
                    .filter(|tab| tab.kind.is_rdp())
                    .and_then(|tab| tab.rdp.host.clone().map(|host| (tab.id, host)));
                if let Some((tab_id, host)) = current {
                    self.open_rdp_credential_modal_at(host, Some(tab_id));
                } else {
                    self.open_hosts(HostsTab::Rdp);
                }
                self.request_redraw();
            }
            HitAction::AndroidGuide => {
                self.ui.android_help = true;
                self.request_redraw();
            }
            HitAction::AndroidGuideClose => {
                self.ui.android_help = false;
                self.request_redraw();
            }
            HitAction::AndroidOpenAppSettings => {
                #[cfg(target_os = "android")]
                crate::android::open_app_settings();
            }
            HitAction::AndroidOpenDeveloperSettings => {
                #[cfg(target_os = "android")]
                crate::android::open_developer_settings();
            }
            HitAction::AndroidGrantStorage => {
                self.request_android_storage_grant();
            }
            HitAction::AndroidStorageGrant => {
                self.request_android_storage_grant();
            }
            HitAction::AndroidStorageContinue => {
                self.decline_android_storage();
            }
            HitAction::AndroidResetRootfs => {
                #[cfg(target_os = "android")]
                {
                    if self.ui.android_reset_confirm {
                        self.ui.android_reset_confirm = false;
                        self.ui.android_restore_confirm = false;
                        if crate::android::request_guest_reset() {
                            self.show_toast(messages(self.lang).android_reset_requested, false);
                        }
                    } else {
                        self.ui.android_reset_confirm = true;
                        self.ui.android_restore_confirm = false;
                        self.request_redraw();
                    }
                }
            }
            HitAction::AndroidRootfsUsage => {
                #[cfg(target_os = "android")]
                {
                    let _ = crate::android::start_rootfs_usage();
                    self.request_redraw();
                }
            }
            HitAction::AndroidBackupRootfs => {
                #[cfg(target_os = "android")]
                {
                    if !self.ui.android_backup_running {
                        let msg = messages(self.lang);
                        if crate::android::start_rootfs_backup() {
                            self.ui.android_backup_running = true;
                            self.show_toast(msg.android_backup_running, false);
                        } else if !crate::android::rootfs_backup_running() {
                            self.show_toast(msg.android_backup_failed, true);
                        }
                    }
                    self.request_redraw();
                }
            }
            HitAction::AndroidRestoreRootfs => {
                #[cfg(target_os = "android")]
                {
                    let msg = messages(self.lang);
                    if !crate::android::rootfs_backup_available() {
                        self.ui.android_restore_confirm = false;
                        self.show_toast(msg.android_restore_missing, true);
                    } else if self.ui.android_restore_confirm {
                        self.ui.android_restore_confirm = false;
                        self.ui.android_reset_confirm = false;
                        if crate::android::request_guest_restore() {
                            self.show_toast(msg.android_restore_requested, false);
                        } else {
                            self.show_toast(msg.android_restore_missing, true);
                        }
                    } else {
                        self.ui.android_reset_confirm = false;
                        self.ui.android_restore_confirm = true;
                        self.request_redraw();
                    }
                }
            }
            HitAction::AndroidBootToggle => {
                #[cfg(target_os = "android")]
                {
                    let msg = messages(self.lang);
                    let next = !self.ui.android_boot_enabled;
                    if crate::android::set_boot_enabled(next) {
                        self.ui.android_boot_enabled = next;
                        self.show_toast(
                            if next {
                                msg.android_boot_enabled
                            } else {
                                msg.android_boot_disabled
                            },
                            false,
                        );
                    }
                    self.request_redraw();
                }
            }
            HitAction::AndroidDiagnostics => {
                #[cfg(target_os = "android")]
                {
                    let msg = messages(self.lang);
                    match crate::android::diagnostics_report() {
                        Some(report) => {
                            crate::android::show_dialog(msg.android_diagnostics, &report);
                        }
                        None => {
                            self.show_toast(msg.android_rootfs_usage_unavailable, true);
                        }
                    }
                }
            }
            HitAction::AndroidIgnoreBattery => {
                #[cfg(target_os = "android")]
                crate::android::open_battery_settings();
            }
            HitAction::AndroidAllowNotifications => {
                #[cfg(target_os = "android")]
                crate::android::request_notification_permission();
            }
            HitAction::AndroidRcEnable | HitAction::AndroidRcRegenerate => {
                #[cfg(target_os = "android")]
                {
                    let msg = messages(self.lang);
                    if let Some(token) = crate::android::enable_rc_intent(true) {
                        self.ui.android_rc_enabled = true;
                        self.ui.android_rc_token = token;
                        self.show_toast(msg.android_rc_enabled, false);
                    } else {
                        self.show_toast(msg.android_rc_failed, true);
                    }
                    self.request_redraw();
                }
            }
            HitAction::AndroidRcCopy => {
                #[cfg(target_os = "android")]
                {
                    let msg = messages(self.lang);
                    if self.ui.android_rc_token.is_empty() {
                        let (enabled, token) = crate::android::rc_intent_state();
                        self.ui.android_rc_enabled = enabled;
                        self.ui.android_rc_token = token;
                    }
                    if !self.ui.android_rc_token.is_empty()
                        && self.clipboard_store(self.ui.android_rc_token.clone())
                    {
                        self.show_toast(msg.android_rc_copied, false);
                    } else {
                        self.show_toast(msg.copy_failed, true);
                    }
                    self.request_redraw();
                }
            }
            HitAction::AndroidRcDisable => {
                #[cfg(target_os = "android")]
                {
                    let msg = messages(self.lang);
                    if crate::android::disable_rc_intent() {
                        self.ui.android_rc_enabled = false;
                        self.ui.android_rc_token.clear();
                        self.show_toast(msg.android_rc_disabled, false);
                    } else {
                        self.show_toast(msg.android_rc_failed, true);
                    }
                    self.request_redraw();
                }
            }
            HitAction::GuestSetupRetry => {
                #[cfg(target_os = "android")]
                {
                    crate::android::retry_guest_setup();
                    self.request_redraw();
                }
            }
            HitAction::GuestSetupCancelRestore => {
                #[cfg(target_os = "android")]
                {
                    crate::android::cancel_guest_restore();
                    self.request_redraw();
                }
            }
            HitAction::NewTab => {
                self.add_tab();
                self.request_redraw();
            }
            HitAction::CloseTab(index) => {
                self.close_group_at(index);
                self.after_tab_closed(event_loop);
            }
            HitAction::SelectTab(index) => self.select_group(index),
            HitAction::SettingsToggle => self.toggle_settings(),
            HitAction::SettingsClose => self.close_settings(),
            HitAction::SettingsTab(tab) => {
                self.ui.settings_tab = tab;
                self.ui.settings_scroll = 0.0;
                self.ui.dropdown_scroll = 0;
                self.ui.theme_menu_open = false;
                self.ui.starship_menu_open = false;
                self.ui.drag_slider = None;
                self.request_redraw();
            }
            HitAction::SettingsSectionToggle(section) => {
                self.toggle_settings_section(section);
            }
            HitAction::WinMin => {
                if let Some(window) = &self.window {
                    window.set_minimized(true);
                }
            }
            HitAction::WinMax => {
                if let Some(window) = &self.window {
                    window.set_maximized(!window.is_maximized());
                }
            }
            HitAction::WinClose => {
                self.flush_save();
                self.save_session();
                #[cfg(target_os = "android")]
                crate::android::move_task_to_back();
                #[cfg(not(target_os = "android"))]
                event_loop.exit();
            }
            HitAction::ThemeMenuToggle => {
                self.ui.theme_menu_open = !self.ui.theme_menu_open;
                self.ui.starship_menu_open = false;
                self.ui.dropdown_scroll = 0;
                self.request_redraw();
            }
            HitAction::StarshipMenuToggle => {
                self.ui.starship_menu_open = !self.ui.starship_menu_open;
                self.ui.theme_menu_open = false;
                self.ui.dropdown_scroll = 0;
                self.request_redraw();
            }
            HitAction::Theme(id) => {
                if COLOR_THEMES.contains(&id.as_str()) {
                    self.config.theme = id;
                    self.ui.theme_menu_open = false;
                    self.apply_config();
                    self.schedule_save();
                }
            }
            HitAction::Mode(id) => {
                if is_valid_mode(&id) {
                    self.config.mode = id;
                    self.ui.theme_menu_open = false;
                    self.ui.starship_menu_open = false;
                    self.apply_config();
                    self.schedule_save();
                }
            }
            HitAction::ShellPick(id) => self.select_shell(&id),
            HitAction::StarshipPick(palette) => {
                self.ui.starship_menu_open = false;
                self.pick_starship_theme(&palette);
            }
            HitAction::Slider(kind) => {
                self.ui.drag_slider = Some(kind);
                self.update_slider(kind, hit.rect, _x);
            }
            HitAction::Noop => {}
            HitAction::RestoreSessionToggle => {
                self.config.restore_session = !self.config.restore_session;
                if !self.config.restore_session {
                    if let Err(err) = app_config::remove_session() {
                        eprintln!("darky: could not clear session: {err}");
                    }
                } else {
                    self.save_session();
                }
                self.schedule_save();
                self.request_redraw();
            }
            HitAction::Reset => {
                if let Err(err) = app_config::remove_session() {
                    eprintln!("darky: could not clear session: {err}");
                }
                self.reset_configuration_defaults();
                // Reset also restores the active Starship palette on disk.
                let _ = integrations::apply_starship_palette(
                    &integrations::starship_config_path(),
                    &self.config.starship_theme,
                );
                self.request_redraw();
            }
            HitAction::CopySelection => self.copy_selection(),
            HitAction::PasteClipboard => self.paste_into_terminal(),
            HitAction::SelectAll => self.select_all(),
            HitAction::SearchToggle => self.toggle_search(),
            HitAction::PaletteToggle => {
                if self.palette_open {
                    self.close_palette();
                } else {
                    self.open_palette();
                }
            }
            HitAction::SelectionHandle(_) => {}
            HitAction::SelectionBlockToggle => self.toggle_block_selection(),
            HitAction::MobileKey(key) => self.handle_mobile_key(key, event_loop),
            HitAction::ScrollToBottom => {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.terminal.scroll_offset = 0;
                }
                self.selection_drag = false;
                self.request_redraw();
            }
            HitAction::BroadcastToggle => {
                self.broadcast = BroadcastMode::Off;
                self.save_session();
                self.request_redraw();
            }
            HitAction::ZoomToggle => self.toggle_pane_zoom(),
            HitAction::FlowResume(tab_id) => {
                let pty = Arc::clone(&self.pty);
                resume_flow_on_pane(&mut self.tabs, tab_id, |id, data| {
                    let _ = pty.write_bytes(id, data);
                });
                self.request_redraw();
            }
            HitAction::Dock(dest) => self.handle_dock(dest),
            HitAction::HostsClose => self.close_hosts(),
            HitAction::HostsTab(tab) => self.hosts_set_tab(tab),
            HitAction::HostsSearchFocus => self.hosts_focus_search(),
            HitAction::HostsSearchClear => self.hosts_clear_search(),
            HitAction::HostsAdd => self.hosts_open_add(),
            HitAction::HostsConnect(index) => self.hosts_connect(index),
            HitAction::HostsEdit(index) => self.hosts_open_edit(index),
            HitAction::HostsDelete(index) => self.hosts_delete(index),
            HitAction::HostsEditorField(field) => self.hosts_focus_field(field),
            HitAction::HostsEditorToggle(field) => self.hosts_toggle_field(field),
            HitAction::HostsEditorSave => self.hosts_save_editor(),
            HitAction::HostsEditorCancel => self.hosts_cancel_editor(),
            HitAction::HostsEditorDelete => self.hosts_editor_delete(),
            HitAction::HintPick(index) => {
                if self.hints_open && index < self.hint_matches.len() {
                    self.hint_picked = Some(index);
                    self.request_redraw();
                }
            }
            HitAction::HintOpen(index) => self.open_hint(index),
            HitAction::HintCopy(index) => self.copy_hint(index),
            HitAction::HintPaste(index) => self.paste_hint(index),
            HitAction::HintClose => self.close_hints(),
            HitAction::OverlayItem(index) => self.activate_list_item(index),
            HitAction::OverlayClose => {
                if self.list_mode.is_some() {
                    self.close_list();
                }
            }
            HitAction::PaletteClose => self.close_palette(),
            HitAction::TabListToggle => {
                self.ui.tab_list_open = !self.ui.tab_list_open;
                self.ui.tab_list_scroll = 0;
                self.request_redraw();
            }
            HitAction::TabListDismiss => {
                self.ui.tab_list_open = false;
                self.request_redraw();
            }
            HitAction::TabListSelect(index) => {
                self.ui.tab_list_open = false;
                self.select_group(index);
            }
            HitAction::TabListCloseTab(index) => {
                self.close_group_at(index);
                self.after_tab_closed(event_loop);
                let visible = self.ui.tab_list_visible.max(1);
                let max_scroll = self.group_count().saturating_sub(visible);
                self.ui.tab_list_scroll = self.ui.tab_list_scroll.min(max_scroll);
                self.request_redraw();
            }
            HitAction::TabListScrollUp => {
                let step = self.ui.tab_list_visible.max(1);
                self.ui.tab_list_scroll = self.ui.tab_list_scroll.saturating_sub(step);
                self.request_redraw();
            }
            HitAction::TabListScrollDown => {
                let visible = self.ui.tab_list_visible.max(1);
                let max_scroll = self.group_count().saturating_sub(visible);
                self.ui.tab_list_scroll = (self.ui.tab_list_scroll + visible).min(max_scroll);
                self.request_redraw();
            }
            HitAction::SelectionOpenUrl(url) => open_terminal_url(&url),
            HitAction::SelectionOutputBlock => self.select_output_block_for_selection(),
            HitAction::SelectionShare => self.share_selection(),
        }
    }
}
#[cfg(test)]
mod tests;
