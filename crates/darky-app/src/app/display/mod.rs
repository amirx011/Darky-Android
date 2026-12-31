use crate::*;
use darky_display::DisplayFrame;
use darky_rdp::scancodes::MouseButton as RdpMouseButton;

impl App {
    pub(crate) fn display_active(&self) -> bool {
        self.tabs
            .get(self.active)
            .is_some_and(|tab| tab.kind.is_display())
    }

    /// Snapshot the framebuffer for a specific tab's display kind.
    pub(crate) fn display_frame_for(&self, index: usize) -> Option<Arc<DisplayFrame>> {
        let tab = self.tabs.get(index)?;
        match tab.kind {
            TabKind::LocalDisplay => crate::display::snapshot(),
            TabKind::RdpSession => tab
                .rdp
                .session
                .as_ref()
                .map(|session| session.frame_store().snapshot()),
            TabKind::Terminal => None,
        }
    }

    /// Snapshot the active pane only if it owns a display surface.
    pub(crate) fn active_display_frame(&self) -> Option<Arc<DisplayFrame>> {
        self.tabs
            .get(self.active)
            .filter(|tab| tab.kind.is_display())?;
        self.display_frame_for(self.active)
    }

    /// Mark the active pane's frame as presented.
    pub(crate) fn mark_active_display_presented(&self) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        match tab.kind {
            TabKind::LocalDisplay => {
                if let Some(runtime) = crate::display::current() {
                    runtime.handle().mark_presented();
                }
            }
            TabKind::RdpSession => {
                if let Some(session) = tab.rdp.session.as_ref() {
                    session.frame_store().mark_presented();
                }
            }
            TabKind::Terminal => {}
        }
    }

    /// Rows the Android keybar should reserve. The display bar's Keybar chip
    /// hides it while a display pane is focused without hiding it for terminal
    /// panes when the user switches tabs.
    pub(crate) fn effective_keybar_rows(&self) -> usize {
        if self.ui.keybar_hidden && self.display_active() {
            0
        } else if self.active_is_rdp() {
            KeybarLayout::rdp_preset().max_rows()
        } else {
            self.keybar.max_rows()
        }
    }

    pub(crate) fn display_active_pane_rect(&self) -> Option<Rect> {
        let tab = self.tabs.get(self.active)?;
        if !tab.kind.is_display() {
            return None;
        }
        self.last_panes
            .iter()
            .find(|(id, _)| *id == tab.id)
            .map(|(_, rect)| *rect)
    }

    pub(crate) fn display_contains_point(&self, x: f32, y: f32) -> bool {
        self.display_active_pane_rect()
            .is_some_and(|rect| rect.contains(x, y))
    }

    pub(super) fn display_active_geometry(&self) -> Option<(DisplayGeometry, u32, u32)> {
        let tab = self.tabs.get(self.active)?;
        if !tab.kind.is_display() {
            return None;
        }
        let rect = self.display_active_pane_rect()?;
        let (width, height) = match self.active_display_frame() {
            Some(frame) => (frame.width, frame.height),
            None if tab.kind.is_rdp() => tab
                .rdp
                .host
                .as_ref()
                .map(|host| host.desktop_size())
                .map(|(width, height)| (u32::from(width), u32::from(height)))
                .unwrap_or((1024, 768)),
            None => return None,
        };
        if width == 0 || height == 0 {
            return None;
        }
        let geom = display_geometry(
            width,
            height,
            [rect.x, rect.y, rect.w, rect.h],
            tab.display.viewport,
        )?;
        Some((geom, width, height))
    }

    pub(super) fn display_map_to_source(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (geom, width, height) = self.display_active_geometry()?;
        if !geom.contains_clip(x, y) {
            return None;
        }
        let uv = geom.screen_to_source(x, y, width, height);
        Some((
            uv[0].clamp(0.0, 1.0) * width as f32,
            uv[1].clamp(0.0, 1.0) * height as f32,
        ))
    }

    /// Clamp a screen position outside the pane to the nearest display edge.
    /// Used while a pointer button is held or a touch began on the display so
    /// drags keep tracking after leaving the pane.
    pub(super) fn display_map_to_source_clamped(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (geom, width, height) = self.display_active_geometry()?;
        let uv = geom.screen_to_source(x, y, width, height);
        Some((
            uv[0].clamp(0.0, 1.0) * width as f32,
            uv[1].clamp(0.0, 1.0) * height as f32,
        ))
    }

    pub(crate) fn ensure_display_started(&mut self) {
        if crate::display::is_running() {
            return;
        }
        if let Err(err) = crate::display::start_default() {
            let msg = messages(self.lang);
            self.show_toast(fmt_arg(msg.local_display_error, &err), true);
        }
    }

    pub(crate) fn sync_display_foreground(&mut self) {
        self.sync_rdp_clipboard_foreground();
        let Some(runtime) = crate::display::current() else {
            return;
        };
        let active_display = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.kind.is_local_display());
        runtime
            .handle()
            .set_foreground(self.focused && active_display);
        let policy = if self.config.allow_osc52 {
            "on"
        } else {
            "off"
        };
        runtime
            .handle()
            .set_clipboard_policy(policy.to_string());
    }

    pub(crate) fn sync_display_modifiers(&mut self) {
        let Some(runtime) = crate::display::current() else {
            return;
        };
        let mods = self.modifiers;
        let mut depressed = 0u32;
        if mods.shift_key() || self.ui.mobile_shift {
            depressed |= 1;
        }
        if mods.control_key() || self.ui.mobile_ctrl {
            depressed |= 4;
        }
        if mods.alt_key() || self.ui.mobile_alt {
            depressed |= 8;
        }
        if mods.meta_key() || self.ui.mobile_super {
            depressed |= 64;
        }
        runtime.handle().modifiers(depressed, 0, 0, 0);
    }

    pub(crate) fn sync_display_output_size(&mut self) {
        let Some(tab) = self.tabs.get(self.active) else {
            self.pending_display_output = None;
            return;
        };
        if tab.kind.is_rdp() {
            self.pending_display_output = None;
            self.sync_rdp_output_size();
            return;
        }
        let Some(rect) = self.display_active_pane_rect() else {
            self.pending_display_output = None;
            return;
        };
        let Some(runtime) = crate::display::current() else {
            self.pending_display_output = None;
            return;
        };
        let width = rect.w.round().max(1.0) as u32;
        let height = rect.h.round().max(1.0) as u32;
        let frame = runtime.handle().snapshot();
        if frame.width == width && frame.height == height {
            self.pending_display_output = None;
            return;
        }
        // Android animates the IME inset over dozens of frames. Resizing the
        // embedded Wayland output on each frame forces every nested client to
        // rebuild its EGL surface repeatedly; wait for the pane to settle.
        match self.pending_display_output {
            Some((_, pending_w, pending_h)) if pending_w == width && pending_h == height => {}
            _ => {
                self.pending_display_output =
                    Some((Instant::now() + DISPLAY_RESIZE_DEBOUNCE, width, height));
            }
        }
    }

    fn sync_rdp_output_size(&mut self) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let Some(rect) = self.display_active_pane_rect() else {
            return;
        };
        let Some(session) = tab.rdp.session.as_ref() else {
            return;
        };
        let width = rect.w.round().clamp(1.0, u16::MAX as f32) as u16;
        let height = rect.h.round().clamp(1.0, u16::MAX as f32) as u16;
        let frame = session.frame_store().snapshot();
        if frame.width == u32::from(width) && frame.height == u32::from(height) {
            return;
        }
        // RdpSession debounces DISP resize requests internally.
        session.resize(width, height);
    }

    pub(crate) fn flush_pending_display_output(&mut self, now: Instant) {
        let Some((deadline, width, height)) = self.pending_display_output else {
            return;
        };
        if now < deadline {
            return;
        }
        self.pending_display_output = None;
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        if !tab.kind.is_local_display() {
            return;
        }
        let Some(rect) = self.display_active_pane_rect() else {
            return;
        };
        let width_now = rect.w.round().max(1.0) as u32;
        let height_now = rect.h.round().max(1.0) as u32;
        if width_now != width || height_now != height {
            self.pending_display_output =
                Some((now + DISPLAY_RESIZE_DEBOUNCE, width_now, height_now));
            return;
        }
        let Some(runtime) = crate::display::current() else {
            return;
        };
        let frame = runtime.handle().snapshot();
        if frame.width == width && frame.height == height {
            return;
        }
        runtime.handle().set_output_size(width, height, 1);
        self.request_redraw();
    }

    pub(crate) fn toggle_display_bar(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            if tab.kind.is_display() {
                tab.display.bar_collapsed = !tab.display.bar_collapsed;
            }
        }
        self.request_redraw();
    }

    pub(crate) fn toggle_display_trackpad(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            if tab.kind.is_display() {
                tab.display.trackpad = !tab.display.trackpad;
                tab.display.trackpad_touch = None;
                tab.display.trackpad_last = None;
            }
        }
        if let Some(runtime) = crate::display::current() {
            runtime.handle().touch_cancel();
        }
        self.pinch = None;
        self.request_redraw();
    }

    pub(crate) fn reset_display_zoom(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.display.viewport.reset();
        }
        self.request_redraw();
    }

    pub(crate) fn toggle_display_keybar(&mut self) {
        self.ui.keybar_hidden = !self.ui.keybar_hidden;
        self.request_redraw();
    }

    pub(crate) fn send_display_right_click(&mut self) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let pointer = self.display_pointer_position();
        match tab.kind {
            TabKind::LocalDisplay => {
                let Some(runtime) = crate::display::current() else {
                    return;
                };
                runtime.handle().pointer_motion(pointer[0], pointer[1]);
                runtime.handle().pointer_button(0x111, true);
                runtime.handle().pointer_button(0x111, false);
            }
            TabKind::RdpSession => {
                let Some(session) = tab.rdp.session.as_ref() else {
                    return;
                };
                let frame = session.frame_store().snapshot();
                let px = rdp_pixel_coord(pointer[0], frame.width);
                let py = rdp_pixel_coord(pointer[1], frame.height);
                session.mouse_move(px, py);
                session.mouse_button(darky_rdp::scancodes::MouseButton::Right, true, px, py);
                session.mouse_button(darky_rdp::scancodes::MouseButton::Right, false, px, py);
            }
            TabKind::Terminal => return,
        }
        self.request_redraw();
    }
}

mod keys;
mod pointer;
mod touch;

#[cfg(test)]
mod tests;
