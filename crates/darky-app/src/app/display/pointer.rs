use super::*;

impl App {
    pub(super) fn display_pointer_position(&self) -> [f32; 2] {
        self.tabs
            .get(self.active)
            .map(|tab| tab.display.pointer)
            .unwrap_or([0.0, 0.0])
    }

    pub(crate) fn display_pointer_motion(&mut self, x: f32, y: f32) -> bool {
        let Some((sx, sy)) = self.display_map_to_source(x, y) else {
            return false;
        };
        self.send_display_pointer_motion(sx, sy)
    }

    pub(crate) fn display_pointer_motion_clamped(&mut self, x: f32, y: f32) -> bool {
        let Some((sx, sy)) = self.display_map_to_source_clamped(x, y) else {
            return false;
        };
        self.send_display_pointer_motion(sx, sy)
    }

    pub(super) fn send_display_pointer_motion(&mut self, sx: f32, sy: f32) -> bool {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return false;
        };
        match tab.kind {
            TabKind::LocalDisplay => {
                let Some(runtime) = crate::display::current() else {
                    return false;
                };
                runtime.handle().pointer_motion(sx, sy);
            }
            TabKind::RdpSession => {
                let Some(session) = tab.rdp.session.as_ref() else {
                    return false;
                };
                let frame = session.frame_store().snapshot();
                let x = rdp_pixel_coord(sx, frame.width);
                let y = rdp_pixel_coord(sy, frame.height);
                session.mouse_move(x, y);
            }
            TabKind::Terminal => return false,
        }
        tab.display.pointer = [sx, sy];
        tab.display.pointer_valid = true;
        true
    }

    pub(crate) fn display_pointer_button(&mut self, button: MouseButton, pressed: bool) -> bool {
        if !self.display_active() {
            return false;
        }
        let tab = self.tabs.get(self.active);
        let Some(tab) = tab else {
            return false;
        };
        match tab.kind {
            TabKind::LocalDisplay => {
                let Some(runtime) = crate::display::current() else {
                    return false;
                };
                let code = match button {
                    MouseButton::Left => 0x110,
                    MouseButton::Right => 0x111,
                    MouseButton::Middle => 0x112,
                    MouseButton::Back => 0x113,
                    MouseButton::Forward => 0x114,
                    _ => return false,
                };
                runtime.handle().pointer_button(code, pressed);
                true
            }
            TabKind::RdpSession => {
                let Some(session) = tab.rdp.session.as_ref() else {
                    return false;
                };
                let Some(btn) = rdp_mouse_button(button) else {
                    return false;
                };
                let frame = session.frame_store().snapshot();
                let x = rdp_pixel_coord(tab.display.pointer[0], frame.width);
                let y = rdp_pixel_coord(tab.display.pointer[1], frame.height);
                session.mouse_button(btn, pressed, x, y);
                true
            }
            TabKind::Terminal => false,
        }
    }

    pub(crate) fn display_wheel(&mut self, delta: MouseScrollDelta, x: f32, y: f32) -> bool {
        if !self.display_active() {
            return false;
        }
        let kind = self.tabs.get(self.active).map(|tab| tab.kind);
        if self.display_contains_point(x, y) {
            self.display_pointer_motion(x, y);
        }
        let (horizontal, vertical) = match delta {
            MouseScrollDelta::LineDelta(dx, dy) => (dx, dy),
            MouseScrollDelta::PixelDelta(pos) => (pos.x as f32 / 32.0, pos.y as f32 / 32.0),
            _ => (0.0, 0.0),
        };
        match kind {
            Some(TabKind::RdpSession) => {
                let Some(tab) = self.tabs.get(self.active) else {
                    return false;
                };
                let Some(session) = tab.rdp.session.as_ref() else {
                    return false;
                };
                let units = if vertical.abs() >= 1.0 {
                    vertical.round() as i16
                } else {
                    vertical.signum() as i16 * i16::from(vertical != 0.0)
                };
                if units != 0 {
                    let frame = session.frame_store().snapshot();
                    let px = rdp_pixel_coord(tab.display.pointer[0], frame.width);
                    let py = rdp_pixel_coord(tab.display.pointer[1], frame.height);
                    session.mouse_wheel(units, px, py);
                }
            }
            Some(TabKind::LocalDisplay) => {
                let Some(runtime) = crate::display::current() else {
                    return false;
                };
                if vertical != 0.0 {
                    runtime.handle().pointer_axis(true, vertical);
                }
                if horizontal != 0.0 {
                    runtime.handle().pointer_axis(false, horizontal);
                }
            }
            _ => return false,
        }
        self.request_redraw();
        true
    }
}
