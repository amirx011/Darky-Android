use super::*;
use super::protocol::*;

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
            }
        }
    }

    /// Re-send a configure once a toplevel maps with a window geometry that
    /// does not match the output. Nested Weston creates its Wayland output at
    /// 1024x640 and can apply the first configure before that setup finishes,
    /// so it keeps the bootstrap size until another configure arrives.
    pub(super) fn configure_mapped_toplevel(&mut self, surface_id: u32) {
        let Some(surface) = self.surfaces.get(&surface_id) else {
            return;
        };
        let SurfaceRole::XdgSurface {
            xdg_surface_obj,
            role: XdgSurfaceRole::Toplevel { .. },
        } = surface.role
        else {
            return;
        };
        let owner = surface.owner_client;
        let Some(Object::XdgSurface {
            window_geometry: Some(geom),
            ..
        }) = self
            .clients
            .get(&owner)
            .and_then(|client| client.objects.get(&xdg_surface_obj))
        else {
            return;
        };
        let (logical_w, logical_h) = self.logical_size();
        if geom.width != logical_w || geom.height != logical_h {
            self.send_configure(surface_id);
        }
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
        self.update_fractional_scales();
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
