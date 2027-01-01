use super::*;
use super::protocol::*;

/// Resolved surface geometry derived from the committed buffer, buffer scale
/// and viewporter crop/scale state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ViewportGeometry {
    /// Surface-local width after crop and destination scaling.
    pub(super) width: u32,
    /// Surface-local height after crop and destination scaling.
    pub(super) height: u32,
    /// Source rectangle in buffer pixels, stored as 24.8 fixed point.
    pub(super) src_x: i64,
    pub(super) src_y: i64,
    pub(super) src_w: i64,
    pub(super) src_h: i64,
}

/// Resolve the effective surface size and source crop for a committed buffer.
///
/// The viewporter source and destination rectangles are expressed in
/// surface-local coordinates (after buffer scale). Out-of-bounds and
/// non-integral values that the protocol would reject at commit time are
/// clamped instead so a slightly inaccurate client never tears down its
/// connection.
pub(super) fn resolve_viewport(
    image_width: u32,
    image_height: u32,
    buffer_scale: i32,
    source: Option<ViewportSource>,
    destination: Option<(i32, i32)>,
) -> ViewportGeometry {
    let scale = buffer_scale.max(1) as i64;
    let avail_w = (image_width as i64 * 256) / scale;
    let avail_h = (image_height as i64 * 256) / scale;

    let source = source.map(|s| {
        let avail_w = avail_w.max(1);
        let avail_h = avail_h.max(1);
        let mut x = (s.x as i64).clamp(0, avail_w - 1);
        let mut y = (s.y as i64).clamp(0, avail_h - 1);
        let mut w = (s.width as i64).max(1);
        let mut h = (s.height as i64).max(1);
        if x + w > avail_w {
            if x >= avail_w {
                x = avail_w - 1;
            }
            w = (avail_w - x).max(1);
        }
        if y + h > avail_h {
            if y >= avail_h {
                y = avail_h - 1;
            }
            h = (avail_h - y).max(1);
        }
        (x, y, w, h)
    });

    let (src_x, src_y, src_w, src_h) = match source {
        Some((x, y, w, h)) => (x * scale, y * scale, w * scale, h * scale),
        None => (0, 0, image_width as i64 * 256, image_height as i64 * 256),
    };

    let (width, height) = match (destination, source) {
        (Some((w, h)), _) => (w.max(1) as u32, h.max(1) as u32),
        (None, Some((_, _, w, h))) => {
            (((w + 128) >> 8).max(1) as u32, ((h + 128) >> 8).max(1) as u32)
        }
        (None, None) => (
            ((image_width as i64 + scale - 1) / scale).max(1) as u32,
            ((image_height as i64 + scale - 1) / scale).max(1) as u32,
        ),
    };

    ViewportGeometry {
        width,
        height,
        src_x,
        src_y,
        src_w: src_w.max(256),
        src_h: src_h.max(256),
    }
}

impl ServerState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dispatch_viewporter_request(
        &mut self,
        cid: u64,
        obj_id: u32,
        object: &mut Object,
        opcode: u16,
        payload: &[u8],
        _fds: Vec<OwnedFd>,
    ) -> Result<bool, String> {
        let mut r = ArgReader::new(payload);
        match object {
            Object::Viewporter => match opcode {
                0 => return Ok(false),
                1 => {
                    let id = r.new_id()?;
                    let surface_obj = r.object()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    let surface_id = self.surface_id_for_object(cid, surface_obj)?;
                    let exists = self.clients.get(&cid).is_some_and(|client| {
                        client.objects.values().any(|existing| {
                            matches!(existing, Object::Viewport { surface_id: id } if *id == surface_id)
                        })
                    });
                    if exists {
                        return Err("surface already has a wp_viewport".to_string());
                    }
                    self.put_object(cid, id, Object::Viewport { surface_id })?;
                }
                _ => return Err(format!("invalid wp_viewporter method {opcode}")),
            },
            Object::Viewport { surface_id } => {
                let surface_id = *surface_id;
                match opcode {
                    0 => {
                        if let Some(surface) = self.surfaces.get_mut(&surface_id) {
                            surface.pending.viewport_source = None;
                            surface.pending.viewport_destination = None;
                        }
                        return Ok(false);
                    }
                    1 => {
                        // Source rectangle is 24.8 fixed point.
                        let x = r.i32()?;
                        let y = r.i32()?;
                        let width = r.i32()?;
                        let height = r.i32()?;
                        r.expect_end()?;
                        let unset = x == -256 && y == -256 && width == -256 && height == -256;
                        if !unset && (x < 0 || y < 0 || width <= 0 || height <= 0) {
                            return Err("invalid wp_viewport source rectangle".to_string());
                        }
                        let Some(surface) = self.surfaces.get_mut(&surface_id) else {
                            return Err("wp_viewport surface was destroyed".to_string());
                        };
                        surface.pending.viewport_source = if unset {
                            None
                        } else {
                            Some(ViewportSource {
                                x,
                                y,
                                width,
                                height,
                            })
                        };
                    }
                    2 => {
                        let width = r.i32()?;
                        let height = r.i32()?;
                        r.expect_end()?;
                        let unset = width == -1 && height == -1;
                        if !unset && (width <= 0 || height <= 0) {
                            return Err("invalid wp_viewport destination size".to_string());
                        }
                        let Some(surface) = self.surfaces.get_mut(&surface_id) else {
                            return Err("wp_viewport surface was destroyed".to_string());
                        };
                        surface.pending.viewport_destination =
                            if unset { None } else { Some((width, height)) };
                    }
                    _ => return Err(format!("invalid wp_viewport method {opcode}")),
                }
            }
            _ => unreachable!("routed protocol object"),
        }
        Ok(true)
    }
}
