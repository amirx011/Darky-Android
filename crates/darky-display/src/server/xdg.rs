use super::*;
use super::protocol::*;

const MAX_PENDING_CONFIGURE_SERIALS: usize = 16;

impl ServerState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dispatch_xdg_request(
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
            Object::XdgWmBase => match opcode {
                0 => return Ok(false),
                1 => {
                    let id = r.new_id()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    self.put_object(
                        cid,
                        id,
                        Object::XdgPositioner {
                            width: 0,
                            height: 0,
                        },
                    )?;
                }
                2 => {
                    let id = r.new_id()?;
                    let surface_obj = r.object()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    let surface_id = self.surface_id_for_object(cid, surface_obj)?;
                    {
                        let surface = self
                            .surfaces
                            .get_mut(&surface_id)
                            .ok_or_else(|| "unknown surface".to_string())?;
                        if surface.role != SurfaceRole::None {
                            return Err("surface already has a role".to_string());
                        }
                        surface.role = SurfaceRole::XdgSurface {
                            xdg_surface_obj: id,
                            role: XdgSurfaceRole::None,
                        };
                    }
                    self.put_object(
                        cid,
                        id,
                        Object::XdgSurface {
                            surface_id,
                            initial_configure_sent: false,
                            pending_serials: VecDeque::new(),
                            acked_serial: None,
                            window_geometry: None,
                            role: XdgSurfaceRole::None,
                        },
                    )?;
                }
                3 => {
                    let _serial = r.u32()?;
                    r.expect_end()?;
                }
                _ => return Err(format!("invalid xdg_wm_base method {opcode}")),
            },
            Object::XdgPositioner { width, height } => match opcode {
                0 => return Ok(false),
                1 => {
                    *width = r.i32()?;
                    *height = r.i32()?;
                    r.expect_end()?;
                }
                2 => {
                    let _ = r.i32()?;
                    let _ = r.i32()?;
                    let _ = r.i32()?;
                    let _ = r.i32()?;
                    r.expect_end()?;
                }
                3..=5 => {
                    let _ = r.u32()?;
                    r.expect_end()?;
                }
                6 => {
                    let _ = r.i32()?;
                    let _ = r.i32()?;
                    r.expect_end()?;
                }
                7 => {
                    r.expect_end()?;
                }
                8 => {
                    let _ = r.i32()?;
                    let _ = r.i32()?;
                    r.expect_end()?;
                }
                9 => {
                    let _ = r.u32()?;
                    r.expect_end()?;
                }
                _ => return Err(format!("invalid xdg_positioner method {opcode}")),
            },
            Object::XdgSurface { .. } => {
                let (surface_id, current_role) = match object {
                    Object::XdgSurface {
                        surface_id, role, ..
                    } => (*surface_id, *role),
                    _ => unreachable!(),
                };
                match opcode {
                    0 => {
                        if let Some(surface) = self.surfaces.get_mut(&surface_id) {
                            if matches!(
                                surface.role,
                                SurfaceRole::XdgSurface { xdg_surface_obj, .. }
                                    if xdg_surface_obj == obj_id
                            ) {
                                surface.role = SurfaceRole::None;
                            }
                        }
                        return Ok(false);
                    }
                    1 => {
                        let id = r.new_id()?;
                        r.expect_end()?;
                        self.ensure_new_id(cid, id, obj_id)?;
                        if current_role != XdgSurfaceRole::None {
                            return Err("xdg_surface already has a role".to_string());
                        }
                        let new_role = XdgSurfaceRole::Toplevel { obj: id };
                        if let Object::XdgSurface { role, .. } = object {
                            *role = new_role;
                        }
                        if let Some(surface) = self.surfaces.get_mut(&surface_id) {
                            surface.role = SurfaceRole::XdgSurface {
                                xdg_surface_obj: obj_id,
                                role: new_role,
                            };
                        }
                        self.put_object(
                            cid,
                            id,
                            Object::XdgToplevel {
                                surface_id,
                                title: String::new(),
                                app_id: String::new(),
                                maximized: true,
                                fullscreen: false,
                                closed: false,
                            },
                        )?;
                    }
                    2 => {
                        let id = r.new_id()?;
                        let parent_obj = r.object()?;
                        let positioner_obj = r.object()?;
                        r.expect_end()?;
                        self.ensure_new_id(cid, id, obj_id)?;
                        if current_role != XdgSurfaceRole::None {
                            return Err("xdg_surface already has a role".to_string());
                        }
                        let _parent_surface = self.surface_id_for_object(cid, parent_obj)?;
                        let (popup_w, popup_h) = match self
                            .clients
                            .get(&cid)
                            .and_then(|client| client.objects.get(&positioner_obj))
                        {
                            Some(Object::XdgPositioner { width, height }) => (*width, *height),
                            _ => (0, 0),
                        };
                        let new_role = XdgSurfaceRole::Popup { obj: id };
                        if let Object::XdgSurface { role, .. } = object {
                            *role = new_role;
                        }
                        if let Some(surface) = self.surfaces.get_mut(&surface_id) {
                            surface.role = SurfaceRole::XdgSurface {
                                xdg_surface_obj: obj_id,
                                role: new_role,
                            };
                        }
                        self.put_object(
                            cid,
                            id,
                            Object::XdgPopup,
                        )?;
                        self.send_popup_configure(cid, surface_id, popup_w.max(1), popup_h.max(1));
                    }
                    3 => {
                        let x = r.i32()?;
                        let y = r.i32()?;
                        let width = r.i32()?;
                        let height = r.i32()?;
                        r.expect_end()?;
                        if width <= 0 || height <= 0 {
                            return Err("invalid window geometry".to_string());
                        }
                        if let Object::XdgSurface {
                            window_geometry, ..
                        } = object
                        {
                            *window_geometry = Some(IRect {
                                x,
                                y,
                                width,
                                height,
                            });
                        }
                    }
                    4 => {
                        let serial = r.u32()?;
                        r.expect_end()?;
                        if let Object::XdgSurface {
                            pending_serials,
                            acked_serial,
                            ..
                        } = object
                        {
                            let Some(position) = pending_serials
                                .iter()
                                .position(|pending| serial != 0 && *pending == serial)
                            else {
                                let last = pending_serials.back().copied().unwrap_or(0);
                                return Err(format!(
                                    "invalid configure serial {serial} (last {last})"
                                ));
                            };
                            pending_serials.drain(..=position);
                            *acked_serial = Some(serial);
                        }
                    }
                    _ => return Err(format!("invalid xdg_surface method {opcode}")),
                }
            }
            Object::XdgToplevel { .. } => {
                let surface_id = match object {
                    Object::XdgToplevel { surface_id, .. } => *surface_id,
                    _ => unreachable!(),
                };
                match opcode {
                    0 => return Ok(false),
                    1 => {
                        let _ = r.nullable_object()?;
                        r.expect_end()?;
                    }
                    2 => {
                        let title = r.string()?;
                        r.expect_end()?;
                        if let Object::XdgToplevel { title: t, .. } = object {
                            *t = title;
                        }
                    }
                    3 => {
                        let app_id = r.string()?;
                        r.expect_end()?;
                        if let Object::XdgToplevel { app_id: a, .. } = object {
                            *a = app_id;
                        }
                    }
                    4 => {
                        let _ = r.object()?;
                        let _ = r.u32()?;
                        let _ = r.i32()?;
                        let _ = r.i32()?;
                        r.expect_end()?;
                    }
                    5 => {
                        let _ = r.object()?;
                        let _ = r.u32()?;
                        r.expect_end()?;
                    }
                    6 => {
                        let _ = r.object()?;
                        let _ = r.u32()?;
                        let _ = r.u32()?;
                        r.expect_end()?;
                    }
                    7 | 8 => {
                        let _ = r.i32()?;
                        let _ = r.i32()?;
                        r.expect_end()?;
                    }
                    9 => {
                        r.expect_end()?;
                        if let Object::XdgToplevel { maximized, .. } = object {
                            *maximized = true;
                        }
                        self.send_configure(surface_id);
                    }
                    10 => {
                        r.expect_end()?;
                        if let Object::XdgToplevel { maximized, .. } = object {
                            *maximized = false;
                        }
                        self.send_configure(surface_id);
                    }
                    11 => {
                        let _output = r.nullable_object()?;
                        r.expect_end()?;
                        if let Object::XdgToplevel { fullscreen, .. } = object {
                            *fullscreen = true;
                        }
                        self.send_configure(surface_id);
                    }
                    12 => {
                        r.expect_end()?;
                        if let Object::XdgToplevel { fullscreen, .. } = object {
                            *fullscreen = false;
                        }
                        self.send_configure(surface_id);
                    }
                    13 => {
                        r.expect_end()?;
                    }
                    _ => return Err(format!("invalid xdg_toplevel method {opcode}")),
                }
            }
            Object::XdgPopup => match opcode {
                0 => return Ok(false),
                1 => {
                    let _ = r.object()?;
                    let _ = r.u32()?;
                    r.expect_end()?;
                }
                2 => {
                    let _ = r.object()?;
                    let _ = r.u32()?;
                    r.expect_end()?;
                }
                _ => return Err(format!("invalid xdg_popup method {opcode}")),
            },
            _ => unreachable!("routed protocol object"),
        }
        Ok(true)
    }

    pub(super) fn send_popup_configure(
        &mut self,
        cid: u64,
        surface_id: u32,
        width: i32,
        height: i32,
    ) {
        let Some(surface) = self.surfaces.get(&surface_id) else {
            return;
        };
        let SurfaceRole::XdgSurface {
            xdg_surface_obj,
            role: XdgSurfaceRole::Popup { obj: popup_obj },
        } = surface.role
        else {
            return;
        };
        let serial = self.next_serial();
        let mut w = ArgWriter::new();
        w.i32(0).i32(0).i32(width.max(1)).i32(height.max(1));
        self.client_send(cid, popup_obj, 0, w);
        let mut w = ArgWriter::new();
        w.u32(serial);
        self.client_send(cid, xdg_surface_obj, 0, w);
        if let Some(client) = self.clients.get_mut(&cid) {
            if let Some(Object::XdgSurface {
                initial_configure_sent,
                pending_serials,
                ..
            }) = client.objects.get_mut(&xdg_surface_obj)
            {
                *initial_configure_sent = true;
                pending_serials.push_back(serial);
                while pending_serials.len() > MAX_PENDING_CONFIGURE_SERIALS {
                    pending_serials.pop_front();
                }
            }
        }
    }

    pub(super) fn send_configure(&mut self, surface_id: u32) {
        let Some(surface) = self.surfaces.get(&surface_id) else {
            return;
        };
        let owner = surface.owner_client;
        let SurfaceRole::XdgSurface {
            xdg_surface_obj,
            role,
        } = surface.role
        else {
            return;
        };
        let serial = self.next_serial();
        let (logical_w, logical_h) = self.logical_size();
        match role {
            XdgSurfaceRole::Toplevel { obj } => {
                let (maximized, fullscreen) = match self
                    .clients
                    .get(&owner)
                    .and_then(|client| client.objects.get(&obj))
                {
                    Some(Object::XdgToplevel {
                        maximized,
                        fullscreen,
                        ..
                    }) => (*maximized, *fullscreen),
                    _ => return,
                };
                let mut states = Vec::new();
                if maximized {
                    states.extend_from_slice(&XDG_TOPLEVEL_STATE_MAXIMIZED.to_le_bytes());
                }
                if fullscreen {
                    states.extend_from_slice(&XDG_TOPLEVEL_STATE_FULLSCREEN.to_le_bytes());
                }
                states.extend_from_slice(&XDG_TOPLEVEL_STATE_ACTIVATED.to_le_bytes());
                let mut w = ArgWriter::new();
                w.i32(logical_w).i32(logical_h).array(&states);
                self.client_send(owner, obj, 0, w);
            }
            XdgSurfaceRole::Popup { obj } => {
                let mut w = ArgWriter::new();
                w.i32(0)
                    .i32(0)
                    .i32(logical_w.max(1))
                    .i32(logical_h.max(1));
                self.client_send(owner, obj, 0, w);
            }
            XdgSurfaceRole::None => return,
        }
        let mut w = ArgWriter::new();
        w.u32(serial);
        self.client_send(owner, xdg_surface_obj, 0, w);
        if let Some(client) = self.clients.get_mut(&owner) {
            if let Some(Object::XdgSurface {
                initial_configure_sent,
                pending_serials,
                ..
            }) = client.objects.get_mut(&xdg_surface_obj)
            {
                *initial_configure_sent = true;
                pending_serials.push_back(serial);
                while pending_serials.len() > MAX_PENDING_CONFIGURE_SERIALS {
                    pending_serials.pop_front();
                }
            }
        }
    }

    pub(super) fn surface_commit(&mut self, _cid: u64, surface_id: u32) -> Result<(), String> {
        let Some(surface_snapshot) = self.surfaces.get(&surface_id) else {
            return Err("unknown surface".to_string());
        };
        let owner = surface_snapshot.owner_client;
        let role = surface_snapshot.role;
        let callbacks = std::mem::take(
            &mut self
                .surfaces
                .get_mut(&surface_id)
                .ok_or("unknown surface")?
                .pending_callbacks,
        );

        // Ensure the initial xdg configure is emitted on the initial commit.
        let sent_initial = match role {
            SurfaceRole::XdgSurface {
                xdg_surface_obj, ..
            } => {
                let sent = self
                    .clients
                    .get(&owner)
                    .and_then(|client| match client.objects.get(&xdg_surface_obj) {
                        Some(Object::XdgSurface {
                            initial_configure_sent,
                            ..
                        }) => Some(*initial_configure_sent),
                        _ => None,
                    })
                    .unwrap_or(true);
                if !sent {
                    self.send_configure(surface_id);
                }
                true
            }
            _ => false,
        };
        let _ = sent_initial;

        let pending = std::mem::take(
            &mut self
                .surfaces
                .get_mut(&surface_id)
                .ok_or("unknown surface")?
                .pending,
        );
        if let Some(surface) = self.surfaces.get_mut(&surface_id) {
            // Buffer scale is double-buffered: the committed value persists
            // for the next commit unless the client sets it again.
            surface.pending.scale = pending.scale;
        }
        let old_dims = self
            .surfaces
            .get(&surface_id)
            .and_then(|s| s.committed_buffer.as_ref())
            .map(|b| (b.geometry.width, b.geometry.height));
        let mut frame_damage: Option<Vec<DamageRect>> = None;
        let mut mapped_now = false;

        match pending.buffer {
            Some(None) => {
                let surface = self.surfaces.get_mut(&surface_id).ok_or("unknown surface")?;
                surface.committed_buffer = None;
                surface.mapped = false;
            }
            Some(Some(buffer)) => {
                let geometry = buffer.geometry;
                let pixels_opt: Result<Vec<u8>, String> = {
                    let pool = buffer.pool.borrow();
                    pool.buffer_pixels(&geometry).map(|slice| slice.to_vec())
                };
                match pixels_opt {
                    Ok(pixels) => {
                        let same_size = old_dims == Some((geometry.width, geometry.height));
                        let was_mapped = self
                            .surfaces
                            .get(&surface_id)
                            .is_some_and(|surface| surface.mapped);
                        let changed = !same_size || !was_mapped;
                        let damage = surface_damage_rects(
                            geometry.width,
                            geometry.height,
                            pending.scale,
                            changed,
                            &pending.damage_surface,
                            &pending.damage_buffer,
                        );
                        self.copy_buffer_to_framebuffer(&geometry, &pixels);
                        {
                            let surface =
                                self.surfaces.get_mut(&surface_id).ok_or("unknown surface")?;
                            surface.committed_buffer = Some(buffer.clone());
                            surface.committed_scale = pending.scale;
                            surface.opaque_region = pending.opaque_region.clone();
                            surface.mapped = true;
                        }
                        mapped_now = true;
                        frame_damage = Some(damage);
                        // wl_buffer.release has no arguments.
                        let w = ArgWriter::new();
                        self.client_send(buffer.owner_client, buffer.buffer_obj, 0, w);
                    }
                    Err(err) => {
                        // Truncated or invalid backing pool: keep previous
                        // frame and do not display the buffer.
                        log_error(&format!("rejected shm buffer commit: {err}"));
                    }
                }
            }
            None => {
                if let Some(buffer) = self
                    .surfaces
                    .get(&surface_id)
                    .and_then(|s| s.committed_buffer.clone())
                {
                    let geometry = buffer.geometry;
                    let same = old_dims == Some((geometry.width, geometry.height));
                    if !same {
                        frame_damage = Some(vec![DamageRect::full(geometry.width, geometry.height)]);
                    } else if !pending.damage_surface.is_empty()
                        || !pending.damage_buffer.is_empty()
                    {
                        frame_damage = Some(surface_damage_rects(
                            geometry.width,
                            geometry.height,
                            pending.scale,
                            false,
                            &pending.damage_surface,
                            &pending.damage_buffer,
                        ));
                    }
                }
            }
        }

        if !callbacks.is_empty() {
            self.pending_present_callbacks.extend(callbacks);
        }

        if let Some(damage) = frame_damage {
            let rgba = self.framebuffer.clone();
            self.frames
                .publish(rgba, self.width, self.height, damage);
            if mapped_now {
                self.set_focus(Some(surface_id));
            }
            self.wake();
        } else if mapped_now {
            self.set_focus(Some(surface_id));
        }
        Ok(())
    }

    pub(super) fn copy_buffer_to_framebuffer(&mut self, geometry: &BufferGeometry, pixels: &[u8]) {
        self.framebuffer.fill(0);
        for alpha in self.framebuffer.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
        let frame_w = self.width as usize;
        let frame_h = self.height as usize;
        let buf_w = geometry.width as usize;
        let buf_h = geometry.height as usize;
        for y in 0..buf_h.min(frame_h) {
            let row = &pixels[y * geometry.stride..y * geometry.stride + buf_w * 4];
            for x in 0..buf_w.min(frame_w) {
                let src = &row[x * 4..x * 4 + 4];
                // wl_shm little-endian memory layout is B, G, R, A.
                let b = src[0] as u32;
                let g = src[1] as u32;
                let r = src[2] as u32;
                let a = if geometry.format == shm::FORMAT_XRGB8888 {
                    255
                } else {
                    src[3] as u32
                };
                let dst_offset = (y * frame_w + x) * 4;
                let dst = &mut self.framebuffer[dst_offset..dst_offset + 4];
                if a == 255 {
                    dst[0] = r as u8;
                    dst[1] = g as u8;
                    dst[2] = b as u8;
                    dst[3] = 255;
                } else if a != 0 {
                    // ARGB8888 is premultiplied alpha per wl_shm.
                    let inv = 255 - a;
                    dst[0] = (r + (dst[0] as u32 * inv) / 255).min(255) as u8;
                    dst[1] = (g + (dst[1] as u32 * inv) / 255).min(255) as u8;
                    dst[2] = (b + (dst[2] as u32 * inv) / 255).min(255) as u8;
                    dst[3] = (a + (dst[3] as u32 * inv) / 255).min(255) as u8;
                }
            }
        }
    }

    // ── Input / control handling ────────────────────────────────────────────

    pub(super) fn remove_surface(&mut self, surface_id: u32) {
        if self.focused_surface == Some(surface_id) {
            self.set_focus(None);
        }
        if self.pointer_focus_surface == Some(surface_id) {
            self.pointer_focus_surface = None;
        }
        self.surfaces.remove(&surface_id);
    }

    pub(super) fn set_output(&mut self, width: u32, height: u32, scale: i32) {
        let width = width.max(1);
        let height = height.max(1);
        let scale = scale.max(1);
        if self.width == width && self.height == height && self.scale == scale {
            return;
        }
        self.width = width;
        self.height = height;
        self.scale = scale;
        self.framebuffer = vec![0u8; width as usize * height as usize * 4];
        for pixel in self.framebuffer.chunks_mut(4) {
            pixel[3] = 255;
        }
        let rgba = self.framebuffer.clone();
        self.frames.publish(
            rgba,
            self.width,
            self.height,
            vec![DamageRect::full(self.width, self.height)],
        );
        let outputs: Vec<(u64, u32, u32)> = self
            .clients
            .iter()
            .flat_map(|(&cid, client)| {
                client.objects.iter().filter_map(move |(&obj_id, obj)| match obj {
                    Object::Output { version } => Some((cid, obj_id, *version)),
                    _ => None,
                })
            })
            .collect();
        for (cid, obj, version) in outputs {
            self.send_output_state(cid, obj, version);
        }
        let surfaces: Vec<u32> = self
            .surfaces
            .iter()
            .filter_map(|(&id, surface)| {
                matches!(
                    surface.role,
                    SurfaceRole::XdgSurface {
                        role: XdgSurfaceRole::Toplevel { .. },
                        ..
                    }
                )
                .then_some(id)
            })
            .collect();
        for surface_id in surfaces {
            self.send_configure(surface_id);
        }
        self.wake();
    }

    pub(super) fn close_all_toplevels(&mut self) {
        let targets: Vec<(u64, u32)> = self
            .clients
            .iter()
            .flat_map(|(&cid, client)| {
                client.objects.iter().filter_map(move |(&obj_id, obj)| {
                    matches!(obj, Object::XdgToplevel { .. }).then_some((cid, obj_id))
                })
            })
            .collect();
        for (cid, obj) in targets {
            let w = ArgWriter::new();
            self.client_send(cid, obj, 1, w);
            if let Some(client) = self.clients.get_mut(&cid) {
                if let Some(Object::XdgToplevel { closed, .. }) = client.objects.get_mut(&obj) {
                    *closed = true;
                }
            }
        }
    }
}
