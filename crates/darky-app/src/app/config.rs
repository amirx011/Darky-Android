use crate::*;

/// Resolve a configured background image path to a host filesystem path.
/// Android configs use guest paths (`/sdcard/...`, `/root/...`, `~/...`),
/// while desktop configs may also use `~/...` relative to the host home.
pub(crate) fn resolve_background_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if cfg!(target_os = "android") {
        let guest = crate::helper_proto::expand_guest_path(trimmed);
        darky_core::pty::guest_to_host(&guest)
            .to_string_lossy()
            .into_owned()
    } else {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        expand_tilde_path(trimmed, home.as_deref())
    }
}

fn expand_tilde_path(raw: &str, home: Option<&std::path::Path>) -> String {
    let Some(home) = home else {
        return raw.to_string();
    };
    if raw == "~" {
        return home.to_string_lossy().into_owned();
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return home.join(rest).to_string_lossy().into_owned();
    }
    raw.to_string()
}

impl App {
    pub(crate) fn request_redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    pub(crate) fn background_suspended(&self) -> bool {
        #[cfg(target_os = "android")]
        {
            self.suspended_background
        }
        #[cfg(not(target_os = "android"))]
        {
            false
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
        self.set_lang(detect_lang());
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
        let stored = self.clipboard_store_local(text.clone());
        if stored {
            self.sync_rdp_clipboard_local(&text);
        }
        stored
    }

    /// Write to the OS clipboard without echoing back into an active RDP
    /// session (used for remote clipboard events).
    pub(crate) fn clipboard_store_local(&mut self, text: String) -> bool {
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
            #[cfg(not(test))]
            {
                self.clipboard = Clipboard::new().ok();
            }
        }
        self.clipboard.as_mut().and_then(|cb| cb.get_text().ok())
    }

    /// Reload the PNG background when `backgroundImage` changes. Rendering
    /// lives in the renderer; this only keeps one decoded frame per path.
    pub(crate) fn sync_background(&mut self) {
        let desired = resolve_background_path(&self.config.background_image);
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
        #[cfg(target_os = "android")]
        crate::android::set_helper_clipboard_policy(&self.config.osc52_read_policy);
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
            #[cfg(target_os = "android")]
            crate::android::set_system_bars_light(theme.light);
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
                    tab.terminal
                        .set_scrollback_limit(self.config.scrollback_lines);
                }
            }
            self.refresh_window_icons(fg, bg);
            if let Err(err) =
                crate::integrations::sync_fastfetch_config_for_theme(&theme.accent, &theme.secondary)
            {
                eprintln!("darky: could not sync fastfetch config: {err}");
            }
        }
        for index in 0..self.tabs.len() {
            self.process_tab_effects(index);
        }
        self.sync_background();
        self.sync_rdp_clipboard_foreground();
        self.request_redraw();
    }

    pub(crate) fn set_lang(&mut self, lang: Lang) {
        if lang == self.lang {
            return;
        }
        self.lang = lang;
        self.selection_extras_key = None;
        if self.palette_open {
            self.refresh_palette();
        }
        self.request_redraw();
    }

    #[cfg(target_os = "android")]
    pub(crate) fn refresh_lang_from_system(&mut self) {
        if let Some(locale) = crate::android::take_locale_change() {
            self.set_lang(crate::i18n::lang_from_locale(&locale));
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn background_paths_expand_tilde_and_trim() {
        let home = Path::new("/tmp/darky-home");
        assert_eq!(
            expand_tilde_path("~/Pictures/wall.png", Some(home)),
            "/tmp/darky-home/Pictures/wall.png"
        );
        assert_eq!(expand_tilde_path("~", Some(home)), "/tmp/darky-home");
        assert_eq!(
            expand_tilde_path("/sdcard/wall.png", Some(home)),
            "/sdcard/wall.png"
        );
        assert_eq!(
            expand_tilde_path("~other/wall.png", Some(home)),
            "~other/wall.png"
        );
        assert_eq!(expand_tilde_path("~/wall.png", None), "~/wall.png");
        assert_eq!(resolve_background_path("   "), "");
        assert_eq!(resolve_background_path(" /tmp/wall.png "), "/tmp/wall.png");
    }
}
