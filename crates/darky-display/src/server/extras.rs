use super::*;
use super::protocol::*;

const DECORATION_MODE_SERVER_SIDE: u32 = 2;
const FRACTIONAL_SCALE_BASE: u32 = 120;
const CURSOR_SHAPE_MAX: u32 = 36;
const XDG_ACTIVATION_DONE: u16 = 0;

impl ServerState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dispatch_extra_request(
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
            Object::SinglePixelBufferManager => match opcode {
                0 => return Ok(false),
                1 => {
                    let id = r.new_id()?;
                    let red = r.u32()?;
                    let green = r.u32()?;
                    let blue = r.u32()?;
                    let alpha = r.u32()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    let rgba = [
                        (red >> 24) as u8,
                        (green >> 24) as u8,
                        (blue >> 24) as u8,
                        (alpha >> 24) as u8,
                    ];
                    self.put_object(cid, id, Object::SolidBuffer { rgba })?;
                }
                _ => return Err(format!("invalid single-pixel-buffer method {opcode}")),
            },
            Object::SolidBuffer { .. } => match opcode {
                0 => return Ok(false),
                _ => return Err(format!("invalid wl_buffer method {opcode}")),
            },
            Object::DecorationManager => match opcode {
                0 => return Ok(false),
                1 => {
                    let id = r.new_id()?;
                    let toplevel = r.object()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    let surface_id = match self
                        .clients
                        .get(&cid)
                        .and_then(|client| client.objects.get(&toplevel))
                    {
                        Some(Object::XdgToplevel { surface_id, .. }) => *surface_id,
                        _ => return Err("decoration target is not an xdg_toplevel".to_string()),
                    };
                    let duplicate = self.clients.get(&cid).is_some_and(|client| {
                        client.objects.values().any(|existing| {
                            matches!(
                                existing,
                                Object::ToplevelDecoration { surface_id: id, .. }
                                    if *id == surface_id
                            )
                        })
                    });
                    if duplicate {
                        return Err("toplevel already has a decoration".to_string());
                    }
                    self.put_object(cid, id, Object::ToplevelDecoration { surface_id })?;
                    let mut w = ArgWriter::new();
                    w.u32(DECORATION_MODE_SERVER_SIDE);
                    self.client_send(cid, id, 0, w);
                }
                _ => return Err(format!("invalid xdg_decoration_manager method {opcode}")),
            },
            Object::ToplevelDecoration { surface_id, .. } => {
                let surface_id = *surface_id;
                match opcode {
                    0 => return Ok(false),
                    1 => {
                        let mode = r.u32()?;
                        r.expect_end()?;
                        if mode != 1 && mode != 2 {
                            return Err(format!("invalid decoration mode {mode}"));
                        }
                        // Darky owns window placement and draws no borders, so it
                        // stays the decoration provider. Returning client-side here
                        // sends SDL clients down libdecor, which is often installed
                        // without its GTK plugin and then stalls before first present.
                        let mut w = ArgWriter::new();
                        w.u32(DECORATION_MODE_SERVER_SIDE);
                        self.client_send(cid, obj_id, 0, w);
                        if self.surfaces.get(&surface_id).is_some_and(|s| s.mapped) {
                            self.send_configure(surface_id);
                        }
                    }
                    2 => {
                        r.expect_end()?;
                        let mut w = ArgWriter::new();
                        w.u32(DECORATION_MODE_SERVER_SIDE);
                        self.client_send(cid, obj_id, 0, w);
                        if self.surfaces.get(&surface_id).is_some_and(|s| s.mapped) {
                            self.send_configure(surface_id);
                        }
                    }
                    _ => return Err(format!("invalid toplevel_decoration method {opcode}")),
                }
            }
            Object::Presentation => match opcode {
                0 => return Ok(false),
                1 => {
                    let surface_obj = r.object()?;
                    let callback = r.new_id()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, callback, obj_id)?;
                    let surface_id = self.surface_id_for_object(cid, surface_obj)?;
                    self.put_object(cid, callback, Object::PresentationFeedback)?;
                    self.pending_presentation_feedback
                        .push((cid, callback, surface_id));
                }
                _ => return Err(format!("invalid wp_presentation method {opcode}")),
            },
            Object::PresentationFeedback => {
                return Err("wp_presentation_feedback has no requests".to_string())
            }
            Object::Activation => match opcode {
                0 => return Ok(false),
                1 => {
                    let id = r.new_id()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    self.put_object(
                        cid,
                        id,
                        Object::ActivationToken {
                            app_id: String::new(),
                            surface_id: None,
                        },
                    )?;
                }
                2 => {
                    let token = r.string()?;
                    let surface_obj = r.object()?;
                    r.expect_end()?;
                    if token.is_empty() {
                        return Err("empty activation token".to_string());
                    }
                    let surface_id = self.surface_id_for_object(cid, surface_obj)?;
                    if !self.surfaces.contains_key(&surface_id) {
                        return Err("activation target surface was destroyed".to_string());
                    }
                    self.touch_root(surface_id);
                    self.set_focus(Some(surface_id));
                    if self.surfaces.get(&surface_id).is_some_and(|s| s.mapped) {
                        self.send_configure(surface_id);
                        self.recomposite();
                        self.publish_frame(vec![DamageRect::full(self.width, self.height)]);
                        self.wake();
                    }
                }
                _ => return Err(format!("invalid xdg_activation method {opcode}")),
            },
            Object::ActivationToken { .. } => match opcode {
                0 => {
                    let _serial = r.u32()?;
                    let _seat = r.object()?;
                    r.expect_end()?;
                }
                1 => {
                    let app_id = r.string()?;
                    r.expect_end()?;
                    if let Object::ActivationToken { app_id: stored, .. } = object {
                        *stored = app_id;
                    }
                }
                2 => {
                    let surface_obj = r.object()?;
                    r.expect_end()?;
                    let surface_id = self.surface_id_for_object(cid, surface_obj)?;
                    if let Object::ActivationToken { surface_id: stored, .. } = object {
                        *stored = Some(surface_id);
                    }
                }
                3 => {
                    r.expect_end()?;
                    self.activation_counter = self.activation_counter.wrapping_add(1);
                    let token = format!("darky-activation-{}", self.activation_counter);
                    let mut w = ArgWriter::new();
                    w.string(&token);
                    self.client_send(cid, obj_id, XDG_ACTIVATION_DONE, w);
                }
                4 => return Ok(false),
                _ => return Err(format!("invalid xdg_activation_token method {opcode}")),
            },
            Object::FractionalScaleManager => match opcode {
                0 => return Ok(false),
                1 => {
                    let id = r.new_id()?;
                    let surface_obj = r.object()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    let surface_id = self.surface_id_for_object(cid, surface_obj)?;
                    let duplicate = self.clients.get(&cid).is_some_and(|client| {
                        client.objects.values().any(|existing| {
                            matches!(
                                existing,
                                Object::FractionalScale { surface_id: id } if *id == surface_id
                            )
                        })
                    });
                    if duplicate {
                        return Err("surface already has fractional scale".to_string());
                    }
                    self.put_object(cid, id, Object::FractionalScale { surface_id })?;
                    self.send_fractional_scale(cid, id);
                }
                _ => return Err(format!("invalid fractional_scale_manager method {opcode}")),
            },
            Object::FractionalScale { .. } => match opcode {
                0 => return Ok(false),
                _ => return Err(format!("invalid fractional_scale method {opcode}")),
            },
            Object::CursorShapeManager { version } => match opcode {
                0 => return Ok(false),
                1 => {
                    let id = r.new_id()?;
                    let pointer = r.object()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    let is_pointer = matches!(
                        self.clients
                            .get(&cid)
                            .and_then(|client| client.objects.get(&pointer)),
                        Some(Object::Pointer { .. })
                    );
                    if !is_pointer {
                        return Err("cursor shape target is not a wl_pointer".to_string());
                    }
                    self.put_object(cid, id, Object::CursorShapeDevice)?;
                }
                2 => {
                    let _id = r.new_id()?;
                    let _tablet_tool = r.object()?;
                    r.expect_end()?;
                    if *version >= 2 {
                        return Err("tablet tool cursors are not supported".to_string());
                    }
                    return Err(format!("invalid cursor_shape_manager method {opcode}"));
                }
                _ => return Err(format!("invalid cursor_shape_manager method {opcode}")),
            },
            Object::CursorShapeDevice => match opcode {
                0 => return Ok(false),
                1 => {
                    let _serial = r.u32()?;
                    let shape = r.u32()?;
                    r.expect_end()?;
                    if shape == 0 || shape > CURSOR_SHAPE_MAX {
                        return Err(format!("invalid cursor shape {shape}"));
                    }
                }
                _ => return Err(format!("invalid cursor_shape_device method {opcode}")),
            },
            Object::IdleInhibitManager => match opcode {
                0 => return Ok(false),
                1 => {
                    let id = r.new_id()?;
                    let surface_obj = r.object()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    let _surface_id = self.surface_id_for_object(cid, surface_obj)?;
                    self.put_object(cid, id, Object::IdleInhibitor)?;
                }
                _ => return Err(format!("invalid idle_inhibit_manager method {opcode}")),
            },
            Object::IdleInhibitor => match opcode {
                0 => return Ok(false),
                _ => return Err(format!("invalid idle_inhibitor method {opcode}")),
            },
            _ => unreachable!("routed protocol object"),
        }
        Ok(true)
    }

    pub(super) fn send_fractional_scale(&mut self, cid: u64, object_id: u32) {
        let mut w = ArgWriter::new();
        w.u32(self.scale.max(1) as u32 * FRACTIONAL_SCALE_BASE);
        self.client_send(cid, object_id, 0, w);
    }

    pub(super) fn update_fractional_scales(&mut self) {
        let targets: Vec<(u64, u32)> = self
            .clients
            .iter()
            .flat_map(|(&cid, client)| {
                client.objects.iter().filter_map(move |(&obj_id, obj)| {
                    matches!(obj, Object::FractionalScale { .. }).then_some((cid, obj_id))
                })
            })
            .collect();
        for (cid, obj_id) in targets {
            self.send_fractional_scale(cid, obj_id);
        }
    }
}
