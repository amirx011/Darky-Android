use super::*;

#[derive(Clone)]
pub(super) struct BufferRef {
    pub(super) owner_client: u64,
    pub(super) buffer_obj: u32,
    pub(super) pool: Option<Rc<RefCell<ShmPool>>>,
    /// Premultiplied RGBA bytes for a single-pixel buffer.
    pub(super) solid_pixel: Option<[u8; 4]>,
    pub(super) geometry: BufferGeometry,
}

#[derive(Clone)]
pub(super) struct CommittedImage {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) stride: usize,
    pub(super) format: u32,
    pub(super) pixels: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ViewportSource {
    /// All coordinates are 24.8 fixed point surface-local units.
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) width: i32,
    pub(super) height: i32,
}

#[derive(Clone)]
pub(super) struct PendingSurface {
    /// `None` = no attach this commit, `Some(None)` = detach, `Some(Some)` =
    /// attach buffer.
    pub(super) buffer: Option<Option<BufferRef>>,
    pub(super) damage_surface: Vec<(i32, i32, i32, i32)>,
    pub(super) damage_buffer: Vec<(i32, i32, i32, i32)>,
    pub(super) scale: i32,
    pub(super) transform: i32,
    pub(super) opaque_region: Option<Vec<IRect>>,
    pub(super) viewport_source: Option<ViewportSource>,
    pub(super) viewport_destination: Option<(i32, i32)>,
}

impl Default for PendingSurface {
    fn default() -> Self {
        Self {
            buffer: None,
            damage_surface: Vec::new(),
            damage_buffer: Vec::new(),
            scale: 1,
            transform: 0,
            opaque_region: None,
            viewport_source: None,
            viewport_destination: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct IRect {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) width: i32,
    pub(super) height: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum XdgSurfaceRole {
    None,
    Toplevel { obj: u32 },
    Popup { obj: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SurfaceRole {
    None,
    XdgSurface {
        xdg_surface_obj: u32,
        role: XdgSurfaceRole,
    },
    Subsurface {
        parent_surface_id: u32,
        subsurface_obj: u32,
    },
}

pub(super) struct SurfaceState {
    pub(super) owner_client: u64,
    pub(super) object_id: u32,
    pub(super) pending: PendingSurface,
    pub(super) pending_callbacks: Vec<(u64, u32)>,
    pub(super) committed_image: Option<CommittedImage>,
    pub(super) committed_scale: i32,
    pub(super) committed_transform: i32,
    pub(super) committed_viewport_source: Option<ViewportSource>,
    pub(super) committed_viewport_destination: Option<(i32, i32)>,
    pub(super) opaque_region: Option<Vec<IRect>>,
    pub(super) role: SurfaceRole,
    pub(super) mapped: bool,
    pub(super) subsurface_sync: bool,
    pub(super) subsurface_pos: (i32, i32),
    pub(super) subsurface_pending_pos: Option<(i32, i32)>,
    pub(super) subsurface_cached: Option<PendingSurface>,
    pub(super) subsurface_cached_callbacks: Vec<(u64, u32)>,
    pub(super) subsurface_order: Vec<u32>,
    pub(super) subsurface_pending_order: Option<Vec<u32>>,
}

impl SurfaceState {
    pub(super) fn new(owner_client: u64, object_id: u32) -> Self {
        Self {
            owner_client,
            object_id,
            pending: PendingSurface::default(),
            pending_callbacks: Vec::new(),
            committed_image: None,
            committed_scale: 1,
            committed_transform: 0,
            committed_viewport_source: None,
            committed_viewport_destination: None,
            opaque_region: None,
            role: SurfaceRole::None,
            mapped: false,
            subsurface_sync: true,
            subsurface_pos: (0, 0),
            subsurface_pending_pos: None,
            subsurface_cached: None,
            subsurface_cached_callbacks: Vec::new(),
            subsurface_order: vec![0],
            subsurface_pending_order: None,
        }
    }
}

pub(super) enum Object {
    Display,
    Registry,
    Callback,
    Compositor,
    Subcompositor,
    Region {
        add: Vec<IRect>,
        subtract: Vec<IRect>,
    },
    Shm,
    ShmPool {
        pool: Rc<RefCell<ShmPool>>,
    },
    Buffer {
        pool: Rc<RefCell<ShmPool>>,
        geometry: BufferGeometry,
    },
    SolidBuffer {
        rgba: [u8; 4],
    },
    Viewporter,
    Viewport {
        surface_id: u32,
    },
    SinglePixelBufferManager,
    DecorationManager,
    ToplevelDecoration {
        surface_id: u32,
    },
    Presentation,
    PresentationFeedback,
    Activation,
    ActivationToken {
        app_id: String,
        surface_id: Option<u32>,
    },
    FractionalScaleManager,
    FractionalScale {
        surface_id: u32,
    },
    CursorShapeManager {
        version: u32,
    },
    CursorShapeDevice,
    IdleInhibitManager,
    IdleInhibitor,
    Surface {
        surface_id: u32,
    },
    Subsurface {
        surface_id: u32,
    },
    Output {
        version: u32,
    },
    Seat {
        version: u32,
    },
    Pointer {
        version: u32,
    },
    Keyboard {
        version: u32,
        entered_surface: Option<u32>,
    },
    Touch {
        version: u32,
    },
    XdgWmBase,
    XdgPositioner {
        width: i32,
        height: i32,
    },
    XdgSurface {
        surface_id: u32,
        initial_configure_sent: bool,
        pending_serials: VecDeque<u32>,
        acked_serial: Option<u32>,
        window_geometry: Option<IRect>,
        role: XdgSurfaceRole,
    },
    XdgToplevel {
        surface_id: u32,
        title: String,
        app_id: String,
        maximized: bool,
        fullscreen: bool,
        closed: bool,
    },
    XdgPopup,
    DataDeviceManager {
        version: u32,
    },
    DataDevice,
    DataSource {
        mimes: Vec<String>,
    },
    DataOffer {
        mimes: Vec<String>,
    },
    TextInputManager,
    TextInput {
        enabled: bool,
        surface_obj: Option<u32>,
    },
}

#[derive(Default)]
pub(super) struct ClipboardState {
    pub(super) policy: String,
    pub(super) foreground: bool,
    pub(super) host_text: Option<String>,
    pub(super) guest_selection: Option<GuestSelection>,
}

pub(super) struct GuestSelection {
    pub(super) client_id: u64,
    pub(super) source_obj: u32,
}

impl ClipboardState {
    /// Host clipboard content may be exposed to guest apps only when Darky is
    /// in the foreground and the existing OSC 52 read policy is `on`.
    pub(super) fn host_export_allowed(&self) -> bool {
        self.foreground && self.policy == "on"
    }
}

pub(super) fn surface_damage_rects(
    width: u32,
    height: u32,
    scale: i32,
    changed: bool,
    damage_surface: &[(i32, i32, i32, i32)],
    damage_buffer: &[(i32, i32, i32, i32)],
) -> Vec<DamageRect> {
    if changed {
        return vec![DamageRect::full(width, height)];
    }
    let mut out = Vec::new();
    let scale = if scale > 0 { scale as i64 } else { 1 };
    let push = |out: &mut Vec<DamageRect>, rect: (i32, i32, i32, i32), factor: i64| {
        let (x, y, w, h) = rect;
        if w <= 0 || h <= 0 {
            return;
        }
        let x0 = x as i64 * factor;
        let y0 = y as i64 * factor;
        let x1 = x0 + w as i64 * factor;
        let y1 = y0 + h as i64 * factor;
        let x0 = x0.clamp(0, width as i64) as u32;
        let y0 = y0.clamp(0, height as i64) as u32;
        let x1 = x1.clamp(0, width as i64) as u32;
        let y1 = y1.clamp(0, height as i64) as u32;
        if x1 > x0 && y1 > y0 {
            accumulate_damage(out, DamageRect::new(x0, y0, x1 - x0, y1 - y0));
        }
    };
    for &rect in damage_surface {
        push(&mut out, rect, scale);
    }
    for &rect in damage_buffer {
        push(&mut out, rect, 1);
    }
    if out.is_empty() {
        out.push(DamageRect::full(width, height));
    }
    out
}

impl ServerState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dispatch_request(
        &mut self,
        cid: u64,
        obj_id: u32,
        object: &mut Object,
        opcode: u16,
        payload: &[u8],
        fds: Vec<OwnedFd>,
    ) -> Result<bool, String> {
        if matches!(
            &*object,
            Object::Seat { .. }
                | Object::Pointer { .. }
                | Object::Keyboard { .. }
                | Object::Touch { .. }
                | Object::DataDeviceManager { .. }
                | Object::DataDevice
                | Object::DataSource { .. }
                | Object::DataOffer { .. }
                | Object::TextInputManager
                | Object::TextInput { .. }
        ) {
            return self.dispatch_seat_request(cid, obj_id, object, opcode, payload, fds);
        }
        if matches!(
            &*object,
            Object::XdgWmBase
                | Object::XdgPositioner { .. }
                | Object::XdgSurface { .. }
                | Object::XdgToplevel { .. }
                | Object::XdgPopup
        ) {
            return self.dispatch_xdg_request(cid, obj_id, object, opcode, payload, fds);
        }
        if matches!(
            &*object,
            Object::Viewporter | Object::Viewport { .. }
        ) {
            return self.dispatch_viewporter_request(cid, obj_id, object, opcode, payload, fds);
        }
        if matches!(
            &*object,
            Object::SinglePixelBufferManager
                | Object::SolidBuffer { .. }
                | Object::DecorationManager
                | Object::ToplevelDecoration { .. }
                | Object::Presentation
                | Object::PresentationFeedback
                | Object::Activation
                | Object::ActivationToken { .. }
                | Object::FractionalScaleManager
                | Object::FractionalScale { .. }
                | Object::CursorShapeManager { .. }
                | Object::CursorShapeDevice
                | Object::IdleInhibitManager
                | Object::IdleInhibitor
        ) {
            return self.dispatch_extra_request(cid, obj_id, object, opcode, payload, fds);
        }
        let mut r = ArgReader::new(payload);
        match object {
            Object::Display => match opcode {
                0 => {
                    let callback = r.new_id()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, callback, obj_id)?;
                    let mut w = ArgWriter::new();
                    w.u32(self.now_ms());
                    self.client_send(cid, callback, 0, w);
                    let mut w = ArgWriter::new();
                    w.u32(callback);
                    self.client_send(cid, 1, 1, w);
                }
                1 => {
                    let registry = r.new_id()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, registry, obj_id)?;
                    self.put_object(cid, registry, Object::Registry)?;
                    for (interface, name, version) in GLOBALS {
                        let mut w = ArgWriter::new();
                        w.u32(name).string(interface).u32(version);
                        self.client_send(cid, registry, 0, w);
                    }
                }
                _ => return Err(format!("invalid wl_display method {opcode}")),
            },
            Object::Registry => match opcode {
                0 => {
                    let name = r.u32()?;
                    let interface = r.string()?;
                    let version = r.u32()?;
                    let new_id = r.new_id()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, new_id, obj_id)?;
                    let Some((interface_name, expected_name, max_version)) = GLOBALS
                        .iter()
                        .find(|(iface, _, _)| *iface == interface.as_str())
                        .copied()
                    else {
                        return Err(format!("unknown global interface {interface}"));
                    };
                    if name != expected_name {
                        return Err(format!("global name {name} does not match {interface}"));
                    }
                    if version == 0 {
                        return Err("global version 0 is invalid".to_string());
                    }
                    let bound = version.min(max_version);
                    self.bind_global(cid, new_id, interface_name, bound)?;
                }
                _ => return Err(format!("invalid wl_registry method {opcode}")),
            },
            Object::Compositor => match opcode {
                0 => {
                    let id = r.new_id()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    let surface_id = self.next_surface_id;
                    self.next_surface_id = self.next_surface_id.wrapping_add(1).max(1);
                    self.surfaces
                        .insert(surface_id, SurfaceState::new(cid, id));
                    self.put_object(cid, id, Object::Surface { surface_id })?;
                }
                1 => {
                    let id = r.new_id()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    self.put_object(
                        cid,
                        id,
                        Object::Region {
                            add: Vec::new(),
                            subtract: Vec::new(),
                        },
                    )?;
                }
                _ => return Err(format!("invalid wl_compositor method {opcode}")),
            },
            Object::Subcompositor => match opcode {
                0 => return Ok(false),
                1 => {
                    self.create_subsurface(cid, obj_id, &mut r)?;
                }
                _ => return Err(format!("invalid wl_subcompositor method {opcode}")),
            },
            Object::Region { add, subtract } => match opcode {
                0 => return Ok(false),
                1 => {
                    let x = r.i32()?;
                    let y = r.i32()?;
                    let width = r.i32()?;
                    let height = r.i32()?;
                    r.expect_end()?;
                    if width > 0 && height > 0 {
                        add.push(IRect {
                            x,
                            y,
                            width,
                            height,
                        });
                    }
                }
                2 => {
                    let x = r.i32()?;
                    let y = r.i32()?;
                    let width = r.i32()?;
                    let height = r.i32()?;
                    r.expect_end()?;
                    if width > 0 && height > 0 {
                        subtract.push(IRect {
                            x,
                            y,
                            width,
                            height,
                        });
                    }
                }
                _ => return Err(format!("invalid wl_region method {opcode}")),
            },
            Object::Shm => match opcode {
                0 => {
                    let id = r.new_id()?;
                    let size = r.i32()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    let size = shm::validate_pool_size(size)?;
                    let fd = fds
                        .into_iter()
                        .next()
                        .ok_or_else(|| "wl_shm.create_pool missing fd".to_string())?;
                    let pool = ShmPool::from_owned_fd(fd, size)?;
                    self.put_object(
                        cid,
                        id,
                        Object::ShmPool {
                            pool: Rc::new(RefCell::new(pool)),
                        },
                    )?;
                }
                1 => {}
                _ => return Err(format!("invalid wl_shm method {opcode}")),
            },
            Object::ShmPool { pool } => match opcode {
                0 => {
                    let id = r.new_id()?;
                    let offset = r.i32()?;
                    let width = r.i32()?;
                    let height = r.i32()?;
                    let stride = r.i32()?;
                    let format = r.u32()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    let pool_size = pool.borrow().size();
                    let geometry = shm::validate_buffer(
                        width,
                        height,
                        stride,
                        offset,
                        format,
                        pool_size,
                        self.max_texture_dimension,
                    )?;
                    self.put_object(
                        cid,
                        id,
                        Object::Buffer {
                            pool: pool.clone(),
                            geometry,
                        },
                    )?;
                }
                1 => return Ok(false),
                2 => {
                    let size = r.i32()?;
                    r.expect_end()?;
                    let size = shm::validate_pool_size(size)?;
                    pool.borrow_mut().resize(size)?;
                }
                _ => return Err(format!("invalid wl_shm_pool method {opcode}")),
            },
            Object::Buffer { .. } | Object::SolidBuffer { .. } => match opcode {
                0 => return Ok(false),
                _ => return Err(format!("invalid wl_buffer method {opcode}")),
            },
            Object::Surface { surface_id } => {
                let surface_id = *surface_id;
                match opcode {
                    0 => {
                        self.remove_surface(surface_id);
                        return Ok(false);
                    }
                    1 => {
                        let buffer_obj = r.nullable_object()?;
                        let _x = r.i32()?;
                        let _y = r.i32()?;
                        r.expect_end()?;
                        let buffer = match buffer_obj {
                            None => Some(None),
                            Some(id) => {
                                let buffer = match self.clients.get(&cid).and_then(|c| c.objects.get(&id)) {
                                    Some(Object::Buffer { pool, geometry }) => BufferRef {
                                        owner_client: cid,
                                        buffer_obj: id,
                                        pool: Some(pool.clone()),
                                        solid_pixel: None,
                                        geometry: *geometry,
                                    },
                                    Some(Object::SolidBuffer { rgba }) => BufferRef {
                                        owner_client: cid,
                                        buffer_obj: id,
                                        pool: None,
                                        solid_pixel: Some(*rgba),
                                        geometry: BufferGeometry {
                                            width: 1,
                                            height: 1,
                                            stride: 4,
                                            offset: 0,
                                            format: shm::FORMAT_ARGB8888,
                                            byte_len: 4,
                                        },
                                    },
                                    Some(_) => return Err("attach target is not a wl_buffer".to_string()),
                                    None => return Err(format!("unknown wl_buffer {id}")),
                                };
                                Some(Some(buffer))
                            }
                        };
                        let surface = self.surfaces.get_mut(&surface_id).ok_or("unknown surface")?;
                        surface.pending.buffer = buffer;
                    }
                    2 => {
                        let x = r.i32()?;
                        let y = r.i32()?;
                        let width = r.i32()?;
                        let height = r.i32()?;
                        r.expect_end()?;
                        let surface = self.surfaces.get_mut(&surface_id).ok_or("unknown surface")?;
                        surface.pending.damage_surface.push((x, y, width, height));
                    }
                    3 => {
                        let callback = r.new_id()?;
                        r.expect_end()?;
                        self.ensure_new_id(cid, callback, obj_id)?;
                        self.put_object(cid, callback, Object::Callback)?;
                        let surface = self.surfaces.get_mut(&surface_id).ok_or("unknown surface")?;
                        surface.pending_callbacks.push((cid, callback));
                    }
                    4 => {
                        let region_obj = r.nullable_object()?;
                        r.expect_end()?;
                        let region = match region_obj {
                            None => None,
                            Some(id) => match self.clients.get(&cid).and_then(|c| c.objects.get(&id)) {
                                Some(Object::Region { add, .. }) => Some(add.clone()),
                                _ => return Err("opaque region is not a wl_region".to_string()),
                            },
                        };
                        let surface = self.surfaces.get_mut(&surface_id).ok_or("unknown surface")?;
                        surface.pending.opaque_region = region;
                    }
                    5 => {
                        let _region = r.nullable_object()?;
                        r.expect_end()?;
                    }
                    6 => {
                        r.expect_end()?;
                        self.surface_commit(cid, surface_id)?;
                    }
                    7 => {
                        let transform = r.i32()?;
                        r.expect_end()?;
                        if !(0..=7).contains(&transform) {
                            return Err(format!("invalid buffer transform {transform}"));
                        }
                        let surface = self.surfaces.get_mut(&surface_id).ok_or("unknown surface")?;
                        surface.pending.transform = transform;
                    }
                    8 => {
                        let scale = r.i32()?;
                        r.expect_end()?;
                        if !(1..=8).contains(&scale) {
                            return Err(format!("invalid buffer scale {scale}"));
                        }
                        let surface = self.surfaces.get_mut(&surface_id).ok_or("unknown surface")?;
                        surface.pending.scale = scale;
                    }
                    9 => {
                        let x = r.i32()?;
                        let y = r.i32()?;
                        let width = r.i32()?;
                        let height = r.i32()?;
                        r.expect_end()?;
                        let surface = self.surfaces.get_mut(&surface_id).ok_or("unknown surface")?;
                        surface.pending.damage_buffer.push((x, y, width, height));
                    }
                    10 => {
                        let _ = r.i32()?;
                        let _ = r.i32()?;
                    }
                    _ => return Err(format!("invalid wl_surface method {opcode}")),
                }
            }
            Object::Subsurface { surface_id } => {
                let surface_id = *surface_id;
                return self.dispatch_subsurface_request(cid, surface_id, opcode, &mut r);
            }
            Object::Output { version } => match opcode {
                0 if *version >= 3 => return Ok(false),
                _ => return Err(format!("invalid wl_output method {opcode}")),
            },
            Object::Callback => return Err("wl_callback has no requests".to_string()),
            _ => unreachable!("routed protocol object"),
        }
        Ok(true)
    }

    pub(super) fn bind_global(
        &mut self,
        cid: u64,
        new_id: u32,
        interface: &str,
        version: u32,
    ) -> Result<(), String> {
        match interface {
            "wl_compositor" => self.put_object(cid, new_id, Object::Compositor)?,
            "wl_subcompositor" => self.put_object(cid, new_id, Object::Subcompositor)?,
            "wl_shm" => {
                self.put_object(cid, new_id, Object::Shm)?;
                for format in [shm::FORMAT_ARGB8888, shm::FORMAT_XRGB8888] {
                    let mut w = ArgWriter::new();
                    w.u32(format);
                    self.client_send(cid, new_id, 0, w);
                }
            }
            "wl_output" => {
                self.put_object(cid, new_id, Object::Output { version })?;
                self.send_output_state(cid, new_id, version);
            }
            "wl_seat" => {
                self.put_object(cid, new_id, Object::Seat { version })?;
                if version >= 2 {
                    let mut w = ArgWriter::new();
                    w.string("seat0");
                    self.client_send(cid, new_id, 1, w);
                }
                let mut w = ArgWriter::new();
                w.u32(SEAT_CAPABILITIES);
                self.client_send(cid, new_id, 0, w);
            }
            "xdg_wm_base" => self.put_object(cid, new_id, Object::XdgWmBase)?,
            "zwp_text_input_manager_v3" => {
                self.put_object(cid, new_id, Object::TextInputManager)?
            }
            "wl_data_device_manager" => {
                self.put_object(cid, new_id, Object::DataDeviceManager { version })?
            }
            "wp_viewporter" => self.put_object(cid, new_id, Object::Viewporter)?,
            "wp_single_pixel_buffer_manager_v1" => {
                self.put_object(cid, new_id, Object::SinglePixelBufferManager)?
            }
            "zxdg_decoration_manager_v1" => {
                self.put_object(cid, new_id, Object::DecorationManager)?
            }
            "wp_presentation" => {
                self.put_object(cid, new_id, Object::Presentation)?;
                let mut w = ArgWriter::new();
                // CLOCK_MONOTONIC on Linux.
                w.u32(1);
                self.client_send(cid, new_id, 0, w);
            }
            "xdg_activation_v1" => self.put_object(cid, new_id, Object::Activation)?,
            "wp_fractional_scale_manager_v1" => {
                self.put_object(cid, new_id, Object::FractionalScaleManager)?
            }
            "wp_cursor_shape_manager_v1" => {
                self.put_object(cid, new_id, Object::CursorShapeManager { version })?
            }
            "zwp_idle_inhibit_manager_v1" => {
                self.put_object(cid, new_id, Object::IdleInhibitManager)?
            }
            other => return Err(format!("unsupported global interface {other}")),
        }
        Ok(())
    }

    pub(super) fn send_output_state(&mut self, cid: u64, object_id: u32, version: u32) {
        let mut w = ArgWriter::new();
        w.i32(0)
            .i32(0)
            .i32(self.physical_width_mm)
            .i32(self.physical_height_mm)
            .i32(0)
            .string("Darky")
            .string("Local Display")
            .i32(0);
        self.client_send(cid, object_id, 0, w);
        let mut w = ArgWriter::new();
        w.u32(3)
            .i32(self.width as i32)
            .i32(self.height as i32)
            .i32(60_000);
        self.client_send(cid, object_id, 1, w);
        if version >= 2 {
            let mut w = ArgWriter::new();
            w.i32(self.scale.max(1));
            self.client_send(cid, object_id, 3, w);
            let w = ArgWriter::new();
            self.client_send(cid, object_id, 2, w);
        }
    }

    pub(super) fn surface_id_for_object(&self, cid: u64, object_id: u32) -> Result<u32, String> {
        match self
            .clients
            .get(&cid)
            .and_then(|client| client.objects.get(&object_id))
        {
            Some(Object::Surface { surface_id }) => Ok(*surface_id),
            _ => Err(format!("object {object_id} is not a wl_surface")),
        }
    }
}
