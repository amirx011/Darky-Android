use crate::*;

impl App {
    pub(crate) fn request_redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    pub(crate) fn schedule_save(&mut self) {
        self.save_dirty = true;
        self.save_deadline = Some(Instant::now() + Duration::from_millis(250));
    }

    pub(crate) fn flush_save(&mut self) {
        if !self.save_dirty {
            return;
        }
        self.save_dirty = false;
        self.save_deadline = None;
        let existing = app_config::load_config();
        let json = self.config.to_json_merged(existing.as_deref());
        if let Err(err) = app_config::save_config(&json) {
            eprintln!("darky: could not save config: {err}");
        }
        self.config_stamp = config_stamp();
    }

    /// Pick up edits to `config.json` (manual or from `darky-theme`) without
    /// restarting the app.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn poll_config(&mut self, now: Instant) -> bool {
        if now < self.next_config_poll {
            return false;
        }
        self.next_config_poll = now + Duration::from_millis(500);
        if self.save_dirty {
            return false;
        }
        let stamp = config_stamp();
        if stamp == self.config_stamp {
            return false;
        }
        self.config_stamp = stamp;
        let Some(raw) = app_config::load_config() else {
            return false;
        };
        self.config = Config::from_json(&raw, &self.presets);
        self.apply_config();
        true
    }

    /// Force a reload of `config.json` from disk (used by the Android helper
    /// `reload-settings` command where periodic desktop polling is disabled).
    #[cfg(target_os = "android")]
    pub(crate) fn reload_config_from_disk(&mut self) -> bool {
        let mut reloaded = false;
        if let Some(raw) = app_config::load_config() {
            self.config = Config::from_json(&raw, &self.presets);
            self.config_stamp = config_stamp();
            self.apply_config();
            reloaded = true;
        }
        let keybar_exists = keybar_config_path().is_file();
        self.keybar = load_keybar_layout();
        self.ui.mobile_keybar_page = self.keybar.page_index(self.ui.mobile_keybar_page) as u8;
        self.ui.keybar_scroll = 0.0;
        self.reload_profiles();
        self.request_redraw();
        reloaded || keybar_exists || !self.profiles.is_empty()
    }

    pub(crate) fn blink_on(&self, now: Instant) -> bool {
        let term_blink = self
            .tabs
            .get(self.active)
            .map(|tab| tab.terminal.cursor_blink)
            .unwrap_or(true);
        if !self.config.cursor_blink || !term_blink {
            return true;
        }
        let elapsed = now.saturating_duration_since(self.last_input).as_millis() as u64;
        (elapsed / 530).is_multiple_of(2)
    }

    pub(crate) fn show_toast(&mut self, text: impl Into<String>, is_error: bool) {
        self.ui.toast = Some((text.into(), is_error));
        self.toast_until = Some(Instant::now() + TOAST_DURATION);
        self.request_redraw();
    }

    pub(crate) fn clipboard_store(&mut self, text: String) -> bool {
        if self.clipboard.is_none() {
            self.clipboard = Clipboard::new().ok();
        }
        match &mut self.clipboard {
            Some(clipboard) => match clipboard.set_text(text) {
                Ok(()) => true,
                Err(err) => {
                    eprintln!("darky: clipboard write failed: {err}");
                    false
                }
            },
            None => false,
        }
    }

    pub(crate) fn clipboard_fetch(&mut self) -> Option<String> {
        if self.clipboard.is_none() {
            self.clipboard = Clipboard::new().ok();
        }
        self.clipboard.as_mut().and_then(|cb| cb.get_text().ok())
    }

    /// Reload the PNG background when `backgroundImage` changes. Rendering
    /// lives in the renderer; this only keeps one decoded frame per path.
    pub(crate) fn sync_background(&mut self) {
        let desired = self.config.background_image.trim().to_string();
        if desired == self.background_path {
            return;
        }
        self.background_path = desired.clone();
        self.background_generation = self.background_generation.wrapping_add(1);
        if desired.is_empty() {
            self.background = None;
        } else {
            match load_background_png(&desired) {
                Ok((width, height, pixels)) => {
                    self.background = Some(BackgroundImage {
                        generation: self.background_generation,
                        width,
                        height,
                        pixels: Some(pixels),
                    });
                }
                Err(err) => {
                    eprintln!("darky: background image: {err}");
                    self.background = None;
                }
            }
        }
        if self.background.is_none() {
            if let Some(renderer) = &mut self.renderer {
                renderer.clear_background();
            }
        }
        self.request_redraw();
    }

    pub(crate) fn apply_config(&mut self) {
        let mono = effective_mono(&self.config);
        if let Some(renderer) = &mut self.renderer {
            renderer.mono_family = mono;
        }
        let theme = resolve_theme(
            &self.presets,
            &self.config.theme,
            &self.config.mode,
            self.system_light,
        )
        .cloned();
        if let Some(theme) = theme {
            let fg = theme_rgb(&theme.foreground);
            let bg = theme_rgb(&theme.background);
            let cursor = theme_rgb(&theme.cursor);
            let mut palette = [bg; 16];
            for (i, color) in theme.palette.iter().take(16).enumerate() {
                palette[i] = theme_rgb(color);
            }
            let shape = cursor_shape_from_config(&self.config.cursor_style);
            for tab in &mut self.tabs {
                tab.terminal
                    .set_theme_colors(fg, bg, cursor, palette, theme.light);
                tab.terminal.cursor_shape = shape;
                tab.terminal.default_cursor_shape = shape;
                if tab.profile_name.is_empty() {
                    tab.terminal.set_scrollback_limit(self.config.scrollback_lines);
                }
            }
            self.refresh_window_icons(fg, bg);
        }
        for index in 0..self.tabs.len() {
            self.process_tab_effects(index);
        }
        self.sync_background();
        self.request_redraw();
    }

    pub(crate) fn update_system_light(&mut self, system_light: Option<bool>) {
        if system_light == self.system_light {
            return;
        }
        self.system_light = system_light;
        if self.config.mode == "system" {
            self.apply_config();
        } else {
            self.request_redraw();
        }
    }

    #[cfg(target_os = "android")]
    pub(crate) fn refresh_system_light_from_system(&mut self) {
        let system_light = appearance::detect_system_light();
        self.update_system_light(system_light);
    }

    pub(crate) fn refresh_window_icons(&mut self, fg: [u8; 3], bg: [u8; 3]) {
        if self.window_icon_palette == Some((fg, bg)) {
            return;
        }
        self.window_icon_palette = Some((fg, bg));
        self.window_icon_generation = self.window_icon_generation.wrapping_add(1);
        self.logos.retain(|img| img.id == icons::LOGO_SMALL_ID);
        self.logos.extend(
            self.window_icon_sources
                .images(fg, bg, self.window_icon_generation),
        );
    }
}
