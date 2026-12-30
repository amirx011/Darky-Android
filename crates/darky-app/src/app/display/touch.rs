use super::*;

impl App {
    pub(crate) fn display_input_touch_press(
        &mut self,
        finger: FingerId,
        id: i32,
        x: f32,
        y: f32,
    ) -> bool {
        let Some((sx, sy)) = self.display_map_to_source(x, y) else {
            return false;
        };
        if self.active_is_rdp() {
            let trackpad = self
                .tabs
                .get(self.active)
                .is_some_and(|tab| tab.display.trackpad);
            if let Some(tab) = self.tabs.get_mut(self.active) {
                tab.display.trackpad_touch = Some(DisplayTrackpadTouch {
                    fingers: 1,
                    start: (x, y),
                    last: (x, y),
                    moved: false,
                    scroll_accum: 0.0,
                });
                tab.display.trackpad_last = Some((x, y));
                if !trackpad || !tab.display.pointer_valid {
                    tab.display.pointer = [sx, sy];
                    tab.display.pointer_valid = true;
                }
            }
            let Some(tab) = self.tabs.get(self.active) else {
                return false;
            };
            let Some(session) = tab.rdp.session.as_ref() else {
                return false;
            };
            if !trackpad {
                let frame = session.frame_store().snapshot();
                let px = rdp_pixel_coord(sx, frame.width);
                let py = rdp_pixel_coord(sy, frame.height);
                session.mouse_move(px, py);
                session.mouse_button(RdpMouseButton::Left, true, px, py);
            }
            return true;
        }
        let Some(runtime) = crate::display::current() else {
            return false;
        };
        let trackpad = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.display.trackpad);
        let _ = finger;
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.display.trackpad_touch = Some(DisplayTrackpadTouch {
                fingers: 1,
                start: (x, y),
                last: (x, y),
                moved: false,
                scroll_accum: 0.0,
            });
            tab.display.trackpad_last = Some((x, y));
            if trackpad {
                if !tab.display.pointer_valid {
                    tab.display.pointer = [sx, sy];
                    tab.display.pointer_valid = true;
                }
            } else {
                tab.display.pointer = [sx, sy];
                tab.display.pointer_valid = true;
            }
        }
        if !trackpad {
            runtime.handle().touch_down(id, sx, sy);
        }
        true
    }

    pub(crate) fn display_input_touch_second_press(&mut self, x: f32, y: f32) {
        let trackpad = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.display.trackpad);
        let mid = if self.touches.len() >= 2 {
            let mut sx = 0.0;
            let mut sy = 0.0;
            for contact in &self.touches {
                sx += contact.pos.0;
                sy += contact.pos.1;
            }
            let n = self.touches.len() as f32;
            (sx / n, sy / n)
        } else {
            (x, y)
        };
        if let Some(tab) = self.tabs.get_mut(self.active) {
            if let Some(touch) = tab.display.trackpad_touch.as_mut() {
                touch.fingers = 2;
                touch.last = mid;
            }
            tab.display.trackpad_last = Some(mid);
        }
        if !trackpad {
            if let Some(runtime) = crate::display::current() {
                runtime.handle().touch_cancel();
            }
            if self.active_is_rdp() {
                let pointer = self.display_pointer_position();
                if let Some(tab) = self.tabs.get(self.active) {
                    if let Some(session) = tab.rdp.session.as_ref() {
                        let frame = session.frame_store().snapshot();
                        let px = rdp_pixel_coord(pointer[0], frame.width);
                        let py = rdp_pixel_coord(pointer[1], frame.height);
                        session.mouse_button(RdpMouseButton::Left, false, px, py);
                    }
                }
            }
        }
    }

    pub(crate) fn display_input_touch_move(&mut self, finger: FingerId, x: f32, y: f32) -> bool {
        if self.active_is_rdp() {
            return self.display_rdp_touch_move(finger, x, y);
        }
        let Some(runtime) = crate::display::current() else {
            return false;
        };
        let trackpad = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.display.trackpad);
        if trackpad {
            let fingers = self.touches.len().max(1);
            let (px, py) = if fingers >= 2 {
                let mut sx = 0.0;
                let mut sy = 0.0;
                for contact in &self.touches {
                    sx += contact.pos.0;
                    sy += contact.pos.1;
                }
                (sx / fingers as f32, sy / fingers as f32)
            } else {
                (x, y)
            };
            let ui_scale = self.ui_scale();
            let last = self
                .tabs
                .get(self.active)
                .and_then(|tab| tab.display.trackpad_touch.as_ref())
                .map(|touch| touch.last)
                .unwrap_or((px, py));
            let dx = px - last.0;
            let dy = py - last.1;
            let slop = 6.0 * ui_scale;
            if let Some(tab) = self.tabs.get_mut(self.active) {
                if let Some(touch) = tab.display.trackpad_touch.as_mut() {
                    if (px - touch.start.0).abs() > slop || (py - touch.start.1).abs() > slop {
                        touch.moved = true;
                    }
                    touch.last = (px, py);
                    if fingers < 2 {
                        touch.scroll_accum += dy;
                    }
                }
                tab.display.trackpad_last = Some((px, py));
            }
            if fingers >= 2 {
                let scale = (ui_scale * 18.0).max(1.0);
                if dy.abs() > 0.01 {
                    runtime.handle().pointer_axis(true, -dy / scale);
                }
                if dx.abs() > 0.01 {
                    runtime.handle().pointer_axis(false, dx / scale);
                }
            } else {
                let geometry = self.display_active_geometry();
                let ratio = geometry
                    .map(|(geom, _, _)| {
                        if geom.scale > 0.0 {
                            1.5 / geom.scale
                        } else {
                            1.0
                        }
                    })
                    .unwrap_or(1.0);
                let mut pointer = self.display_pointer_position();
                let pointer_valid = self
                    .tabs
                    .get(self.active)
                    .is_some_and(|tab| tab.display.pointer_valid);
                if !pointer_valid {
                    if let Some((sx, sy)) = self.display_map_to_source(px, py) {
                        pointer = [sx, sy];
                    }
                }
                pointer[0] += dx * ratio;
                pointer[1] += dy * ratio;
                if let Some((_, width, height)) = geometry {
                    pointer[0] = pointer[0].clamp(0.0, width as f32);
                    pointer[1] = pointer[1].clamp(0.0, height as f32);
                }
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.display.pointer = pointer;
                    tab.display.pointer_valid = true;
                }
                runtime.handle().pointer_motion(pointer[0], pointer[1]);
            }
            return true;
        }
        if self.touches.len() >= 2 {
            return false;
        }
        let Some((sx, sy)) = self.display_map_to_source_clamped(x, y) else {
            return false;
        };
        let id = self
            .touches
            .iter()
            .position(|contact| contact.finger == finger)
            .unwrap_or(0) as i32;
        runtime.handle().touch_motion(id, sx, sy);
        let slop = 4.0 * self.ui_scale();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.display.pointer = [sx, sy];
            tab.display.pointer_valid = true;
            if let Some(touch) = tab.display.trackpad_touch.as_mut() {
                if (x - touch.start.0).abs() > slop || (y - touch.start.1).abs() > slop {
                    touch.moved = true;
                }
                touch.last = (x, y);
            }
        }
        self.request_redraw();
        true
    }

    /// Finish a display touch. Returns `true` when the whole gesture ended.
    pub(crate) fn display_input_touch_release(
        &mut self,
        finger: FingerId,
        _x: f32,
        _y: f32,
        primary: bool,
    ) -> bool {
        if self.active_is_rdp() {
            return self.display_rdp_touch_release(finger, primary);
        }
        self.touches.retain(|contact| contact.finger != finger);
        let Some(runtime) = crate::display::current() else {
            self.tabs
                .get_mut(self.active)
                .into_iter()
                .for_each(|tab| tab.display.trackpad_touch = None);
            return self.touches.is_empty();
        };
        let trackpad = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.display.trackpad);
        if !trackpad {
            let had_two = self
                .tabs
                .get(self.active)
                .and_then(|tab| tab.display.trackpad_touch.as_ref())
                .is_some_and(|touch| touch.fingers >= 2);
            if had_two {
                if self.touches.is_empty() {
                    runtime.handle().touch_cancel();
                    if let Some(tab) = self.tabs.get_mut(self.active) {
                        tab.display.trackpad_touch = None;
                    }
                    return true;
                }
                return false;
            }
            if primary {
                runtime.handle().touch_up(0);
            }
            if self.touches.is_empty() {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.display.trackpad_touch = None;
                }
                return true;
            }
            return false;
        }
        let remaining = self.touches.is_empty();
        let mut finish: Option<(u8, bool)> = None;
        if let Some(tab) = self.tabs.get_mut(self.active) {
            if remaining {
                if let Some(touch) = tab.display.trackpad_touch.take() {
                    finish = Some((touch.fingers, touch.moved));
                }
                tab.display.trackpad_last = None;
            } else if let Some(touch) = tab.display.trackpad_touch.as_mut() {
                touch.fingers = touch
                    .fingers
                    .max(self.touches.len().clamp(1, 3) as u8);
            }
        }
        let Some((fingers, moved)) = finish else {
            return false;
        };
        if !moved {
            let pointer = self.display_pointer_position();
            runtime.handle().pointer_motion(pointer[0], pointer[1]);
            let button = if fingers >= 2 { 0x111 } else { 0x110 };
            runtime.handle().pointer_button(button, true);
            runtime.handle().pointer_button(button, false);
            self.request_redraw();
        }
        true
    }

    pub(super) fn display_rdp_touch_move(&mut self, _finger: FingerId, x: f32, y: f32) -> bool {
        if self.active_rdp_session().is_none() {
            return false;
        }
        let trackpad = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.display.trackpad);
        if trackpad {
            let fingers = self.touches.len().max(1);
            let (px, py) = if fingers >= 2 {
                let mut sx = 0.0;
                let mut sy = 0.0;
                for contact in &self.touches {
                    sx += contact.pos.0;
                    sy += contact.pos.1;
                }
                (sx / fingers as f32, sy / fingers as f32)
            } else {
                (x, y)
            };
            let ui_scale = self.ui_scale();
            let last = self
                .tabs
                .get(self.active)
                .and_then(|tab| tab.display.trackpad_touch.as_ref())
                .map(|touch| touch.last)
                .unwrap_or((px, py));
            let dx = px - last.0;
            let dy = py - last.1;
            let slop = 6.0 * ui_scale;
            let mut wheel = 0i16;
            if let Some(tab) = self.tabs.get_mut(self.active) {
                if let Some(touch) = tab.display.trackpad_touch.as_mut() {
                    if (px - touch.start.0).abs() > slop || (py - touch.start.1).abs() > slop {
                        touch.moved = true;
                    }
                    touch.last = (px, py);
                    if fingers >= 2 {
                        touch.scroll_accum += dy;
                        let threshold = (20.0 * ui_scale).max(1.0);
                        if touch.scroll_accum.abs() >= threshold {
                            let units = (touch.scroll_accum / threshold).trunc() as i16;
                            touch.scroll_accum -= units as f32 * threshold;
                            wheel = -units;
                        }
                    }
                }
                tab.display.trackpad_last = Some((px, py));
            }
            if fingers >= 2 {
                if wheel != 0 {
                    self.rdp_send_wheel_at_current(wheel);
                }
                self.request_redraw();
                return true;
            }
            let geometry = self.display_active_geometry();
            let ratio = geometry
                .map(|(geom, _, _)| {
                    if geom.scale > 0.0 {
                        1.5 / geom.scale
                    } else {
                        1.0
                    }
                })
                .unwrap_or(1.0);
            let mut pointer = self.display_pointer_position();
            let pointer_valid = self
                .tabs
                .get(self.active)
                .is_some_and(|tab| tab.display.pointer_valid);
            if !pointer_valid {
                if let Some((sx, sy)) = self.display_map_to_source(px, py) {
                    pointer = [sx, sy];
                }
            }
            pointer[0] += dx * ratio;
            pointer[1] += dy * ratio;
            if let Some((_, width, height)) = geometry {
                pointer[0] = pointer[0].clamp(0.0, width as f32);
                pointer[1] = pointer[1].clamp(0.0, height as f32);
            }
            if let Some(tab) = self.tabs.get_mut(self.active) {
                tab.display.pointer = pointer;
                tab.display.pointer_valid = true;
            }
            let frame = self
                .active_rdp_session()
                .map(|session| session.frame_store().snapshot());
            if let (Some(frame), Some(session)) = (frame, self.active_rdp_session()) {
                session.mouse_move(
                    rdp_pixel_coord(pointer[0], frame.width),
                    rdp_pixel_coord(pointer[1], frame.height),
                );
            }
            self.request_redraw();
            return true;
        }
        if self.touches.len() >= 2 {
            return false;
        }
        let Some((sx, sy)) = self.display_map_to_source_clamped(x, y) else {
            return false;
        };
        let slop = 4.0 * self.ui_scale();
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.display.pointer = [sx, sy];
            tab.display.pointer_valid = true;
            if let Some(touch) = tab.display.trackpad_touch.as_mut() {
                if (x - touch.start.0).abs() > slop || (y - touch.start.1).abs() > slop {
                    touch.moved = true;
                }
                touch.last = (x, y);
            }
        }
        let Some(tab) = self.tabs.get(self.active) else {
            return false;
        };
        let Some(session) = tab.rdp.session.as_ref() else {
            return false;
        };
        let frame = session.frame_store().snapshot();
        session.mouse_move(
            rdp_pixel_coord(sx, frame.width),
            rdp_pixel_coord(sy, frame.height),
        );
        self.request_redraw();
        true
    }

    pub(super) fn display_rdp_touch_release(&mut self, finger: FingerId, primary: bool) -> bool {
        self.touches.retain(|contact| contact.finger != finger);
        let trackpad = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.display.trackpad);
        if !trackpad {
            let had_two = self
                .tabs
                .get(self.active)
                .and_then(|tab| tab.display.trackpad_touch.as_ref())
                .is_some_and(|touch| touch.fingers >= 2);
            if had_two {
                if self.touches.is_empty() {
                    self.rdp_send_pointer_at_current(RdpMouseButton::Left, false);
                    if let Some(tab) = self.tabs.get_mut(self.active) {
                        tab.display.trackpad_touch = None;
                    }
                    return true;
                }
                return false;
            }
            if primary {
                self.rdp_send_pointer_at_current(RdpMouseButton::Left, false);
            }
            if self.touches.is_empty() {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.display.trackpad_touch = None;
                }
                return true;
            }
            return false;
        }
        let remaining = self.touches.is_empty();
        let mut finish: Option<(u8, bool)> = None;
        if let Some(tab) = self.tabs.get_mut(self.active) {
            if remaining {
                if let Some(touch) = tab.display.trackpad_touch.take() {
                    finish = Some((touch.fingers, touch.moved));
                }
                tab.display.trackpad_last = None;
            } else if let Some(touch) = tab.display.trackpad_touch.as_mut() {
                touch.fingers = touch
                    .fingers
                    .max(self.touches.len().clamp(1, 3) as u8);
            }
        }
        let Some((fingers, moved)) = finish else {
            return false;
        };
        if !moved {
            let button = if fingers >= 2 {
                RdpMouseButton::Right
            } else {
                RdpMouseButton::Left
            };
            self.rdp_send_pointer_at_current(button, true);
            self.rdp_send_pointer_at_current(button, false);
            self.request_redraw();
        }
        true
    }

    /// Update display pinch zoom/pan from the two active touches.
    pub(crate) fn update_display_pinch(&mut self) {
        if self.touches.len() < 2 {
            return;
        }
        let a = self.touches[0].pos;
        let b = self.touches[1].pos;
        let dist = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
        if dist < 1.0 {
            return;
        }
        let mid = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
        let Some((_, width, height)) = self.display_active_geometry() else {
            return;
        };
        let Some(rect) = self.display_active_pane_rect() else {
            return;
        };
        let pane = [rect.x, rect.y, rect.w, rect.h];
        let trackpad = self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.display.trackpad);
        if trackpad {
            return;
        }
        let state = match self.pinch {
            Some(state) if state.start_viewport.is_some() => state,
            _ => {
                let viewport = self
                    .tabs
                    .get(self.active)
                    .map(|tab| tab.display.viewport)
                    .unwrap_or_default();
                self.pinch = Some(PinchState {
                    start_distance: dist,
                    start_font: self.config.font_size,
                    applied_font: self.config.font_size,
                    start_viewport: Some(viewport),
                    last_mid: mid,
                });
                return;
            }
        };
        let Some(start_viewport) = state.start_viewport else {
            return;
        };
        if state.start_distance <= 0.0 {
            return;
        }
        let ratio = dist / state.start_distance;
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        tab.display.viewport = start_viewport;
        tab.display
            .viewport
            .zoom_around(ratio, [mid.0, mid.1], width, height, pane);
        tab.display.viewport.pan_screen(
            mid.0 - state.last_mid.0,
            mid.1 - state.last_mid.1,
            width,
            height,
            pane,
        );
        self.pinch = Some(PinchState {
            last_mid: mid,
            ..state
        });
        self.request_redraw();
    }
}
