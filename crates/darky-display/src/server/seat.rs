use super::*;
use super::protocol::*;

pub(super) enum TouchKind {
    Down,
    Up,
    Motion,
}

pub(super) enum TextEvent {
    Commit(String),
    Preedit {
        text: String,
        cursor_begin: i32,
        cursor_end: i32,
    },
    Delete {
        before: u32,
        after: u32,
    },
}

impl ServerState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dispatch_seat_request(
        &mut self,
        cid: u64,
        obj_id: u32,
        object: &mut Object,
        opcode: u16,
        payload: &[u8],
        fds: Vec<OwnedFd>,
    ) -> Result<bool, String> {
        let mut r = ArgReader::new(payload);
        match object {
            Object::Seat { version } => {
                let version = *version;
                match opcode {
                    0 => {
                        let id = r.new_id()?;
                        r.expect_end()?;
                        self.ensure_new_id(cid, id, obj_id)?;
                        self.put_object(cid, id, Object::Pointer { version })?;
                    }
                    1 => {
                        let id = r.new_id()?;
                        r.expect_end()?;
                        self.ensure_new_id(cid, id, obj_id)?;
                        self.put_object(
                            cid,
                            id,
                            Object::Keyboard {
                                version,
                                entered_surface: None,
                            },
                        )?;
                        self.send_keyboard_keymap(cid, id, version);
                        if let Some(surface_id) = self.focused_surface {
                            if self
                                .surfaces
                                .get(&surface_id)
                                .is_some_and(|surface| surface.owner_client == cid)
                            {
                                self.send_keyboard_enter(cid, id, surface_id);
                            }
                        }
                    }
                    2 => {
                        let id = r.new_id()?;
                        r.expect_end()?;
                        self.ensure_new_id(cid, id, obj_id)?;
                        self.put_object(cid, id, Object::Touch { version })?;
                    }
                    3 if version >= 5 => return Ok(false),
                    _ => return Err(format!("invalid wl_seat method {opcode}")),
                }
            }
            Object::Pointer { version } => match opcode {
                0 => {
                    let _serial = r.u32()?;
                    let _surface = r.nullable_object()?;
                    let _hotspot_x = r.i32()?;
                    let _hotspot_y = r.i32()?;
                    r.expect_end()?;
                }
                1 if *version >= 3 => return Ok(false),
                _ => return Err(format!("invalid wl_pointer method {opcode}")),
            },
            Object::Keyboard { version, .. } => match opcode {
                0 if *version >= 3 => return Ok(false),
                _ => return Err(format!("invalid wl_keyboard method {opcode}")),
            },
            Object::Touch { version } => match opcode {
                0 if *version >= 3 => return Ok(false),
                _ => return Err(format!("invalid wl_touch method {opcode}")),
            },
            Object::DataDeviceManager { version } => match opcode {
                0 => {
                    let id = r.new_id()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    self.put_object(cid, id, Object::DataSource { mimes: Vec::new() })?;
                }
                1 => {
                    let id = r.new_id()?;
                    let seat_obj = r.object()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    self.verify_seat(cid, seat_obj)?;
                    self.put_object(cid, id, Object::DataDevice)?;
                    self.send_current_clipboard(cid, id);
                }
                2 if *version >= 4 => return Ok(false),
                _ => return Err(format!("invalid wl_data_device_manager method {opcode}")),
            },
            Object::DataDevice => match opcode {
                0 => {
                    let _source = r.nullable_object()?;
                    let _origin = r.nullable_object()?;
                    let _icon = r.nullable_object()?;
                    let _serial = r.u32()?;
                    r.expect_end()?;
                }
                1 => {
                    let source = r.nullable_object()?;
                    let _serial = r.u32()?;
                    r.expect_end()?;
                    match source {
                        None => self.clipboard.guest_selection = None,
                        Some(source_obj) => {
                            let mimes = match self
                                .clients
                                .get(&cid)
                                .and_then(|client| client.objects.get(&source_obj))
                            {
                                Some(Object::DataSource { mimes }) => mimes.clone(),
                                _ => return Err("selection source is not a wl_data_source".to_string()),
                            };
                            if self.clipboard.foreground {
                                let _ = mimes;
                                self.clipboard.guest_selection = Some(GuestSelection {
                                    client_id: cid,
                                    source_obj,
                                });
                            }
                        }
                    }
                }
                2 => return Ok(false),
                _ => return Err(format!("invalid wl_data_device method {opcode}")),
            },
            Object::DataSource { mimes } => match opcode {
                0 => {
                    let mime = r.string()?;
                    r.expect_end()?;
                    mimes.push(mime);
                }
                1 => {
                    if self
                        .clipboard
                        .guest_selection
                        .as_ref()
                        .is_some_and(|sel| sel.client_id == cid && sel.source_obj == obj_id)
                    {
                        self.clipboard.guest_selection = None;
                    }
                    return Ok(false);
                }
                2 => {
                    let _actions = r.u32()?;
                    r.expect_end()?;
                }
                _ => return Err(format!("invalid wl_data_source method {opcode}")),
            },
            Object::DataOffer { mimes } => match opcode {
                0 => {
                    let _serial = r.u32()?;
                    let mime = r.string()?;
                    r.expect_end()?;
                    if !mimes.iter().any(|offered| offered == &mime) {
                        return Err(format!("mime {mime} was not offered"));
                    }
                }
                1 => {
                    let mime = r.string()?;
                    r.expect_end()?;
                    let fd = fds
                        .into_iter()
                        .next()
                        .ok_or_else(|| "wl_data_offer.receive missing fd".to_string())?;
                    let offered = mimes.iter().any(|item| item == &mime);
                    let mut fd = Some(fd);
                    if offered && self.clipboard.host_export_allowed() {
                        if let Some(text) = self.clipboard.host_text.clone() {
                            if let Some(owned) = fd.take() {
                                spawn_clipboard_write(owned, text);
                            }
                        }
                    }
                    drop(fd);
                }
                2 => return Ok(false),
                3 | 4 => {
                    if opcode == 4 {
                        let _ = r.u32()?;
                        let _ = r.u32()?;
                    }
                    r.expect_end()?;
                }
                _ => return Err(format!("invalid wl_data_offer method {opcode}")),
            },
            Object::TextInputManager => match opcode {
                0 => return Ok(false),
                1 => {
                    let id = r.new_id()?;
                    let seat_obj = r.object()?;
                    r.expect_end()?;
                    self.ensure_new_id(cid, id, obj_id)?;
                    self.verify_seat(cid, seat_obj)?;
                    self.put_object(
                        cid,
                        id,
                        Object::TextInput {
                            enabled: false,
                            surface_obj: None,
                        },
                    )?;
                }
                _ => return Err(format!("invalid text input manager method {opcode}")),
            },
            Object::TextInput { enabled, surface_obj, .. } => match opcode {
                0 => {
                    if let Some(surface) = surface_obj.take() {
                        let mut w = ArgWriter::new();
                        w.object(surface);
                        self.client_send(cid, obj_id, 1, w);
                    }
                    *enabled = false;
                    return Ok(false);
                }
                1 => {
                    r.expect_end()?;
                    *enabled = true;
                    if surface_obj.is_none() {
                        if let Some(focused) = self.focused_surface {
                            if let Some(surface) = self.surfaces.get(&focused) {
                                if surface.owner_client == cid {
                                    let surface_obj_id = surface.object_id;
                                    *surface_obj = Some(surface_obj_id);
                                    let mut w = ArgWriter::new();
                                    w.object(surface_obj_id);
                                    self.client_send(cid, obj_id, 0, w);
                                }
                            }
                        }
                    }
                }
                2 => {
                    r.expect_end()?;
                    *enabled = false;
                    if let Some(surface) = surface_obj.take() {
                        let mut w = ArgWriter::new();
                        w.object(surface);
                        self.client_send(cid, obj_id, 1, w);
                    }
                }
                3 => {
                    let _text = r.string()?;
                    let _cursor = r.i32()?;
                    let _anchor = r.i32()?;
                    r.expect_end()?;
                }
                4 => {
                    let _cause = r.u32()?;
                    r.expect_end()?;
                }
                5 => {
                    let _hint = r.u32()?;
                    let _purpose = r.u32()?;
                    r.expect_end()?;
                }
                6 => {
                    let _ = r.i32()?;
                    let _ = r.i32()?;
                    let _ = r.i32()?;
                    let _ = r.i32()?;
                    r.expect_end()?;
                }
                7 => {
                    r.expect_end()?;
                }
                8 => {
                    let _actions = r.array()?;
                    r.expect_end()?;
                }
                9 | 10 => {
                    r.expect_end()?;
                }
                _ => return Err(format!("invalid zwp_text_input_v3 method {opcode}")),
            },
            _ => unreachable!("routed protocol object"),
        }
        Ok(true)
    }

    pub(super) fn send_keyboard_keymap(&mut self, cid: u64, keyboard_obj: u32, _version: u32) {
        let bytes = keymap_bytes_with_nul();
        let Ok((raw_fd, _kind)) = shm::create_shm_fd("xkb-keymap", &bytes) else {
            return;
        };
        let owned = shm::own_fd(raw_fd);
        let mut w = ArgWriter::new();
        w.u32(KEYBOARD_KEYMAP_FORMAT_XKB_V1).u32(bytes.len() as u32);
        self.client_send_fds(cid, keyboard_obj, 0, w, vec![owned]);
    }

    pub(super) fn send_keyboard_enter(&mut self, cid: u64, keyboard_obj: u32, surface_id: u32) {
        let Some(surface) = self.surfaces.get(&surface_id) else {
            return;
        };
        if surface.owner_client != cid {
            return;
        }
        let surface_obj = surface.object_id;
        let (serial, _) = (self.next_serial(), self.now_ms());
        let mut w = ArgWriter::new();
        w.u32(serial).object(surface_obj).array(&[]);
        self.client_send(cid, keyboard_obj, 1, w);
        if let Some(client) = self.clients.get_mut(&cid) {
            if let Some(Object::Keyboard { entered_surface, .. }) =
                client.objects.get_mut(&keyboard_obj)
            {
                *entered_surface = Some(surface_id);
            }
        }
        self.send_keyboard_modifiers_to(cid, keyboard_obj, serial);
    }

    pub(super) fn send_keyboard_modifiers_to(&mut self, cid: u64, keyboard_obj: u32, serial: u32) {
        let (depressed, latched, locked, group) = self.modifiers;
        let mut w = ArgWriter::new();
        w.u32(serial)
            .u32(depressed)
            .u32(latched)
            .u32(locked)
            .u32(group);
        self.client_send(cid, keyboard_obj, 4, w);
    }

    pub(super) fn set_focus(&mut self, surface_id: Option<u32>) {
        if self.focused_surface == surface_id {
            return;
        }
        let old = self.focused_surface;
        let serial = self.next_serial();
        let old_surface = old.and_then(|old_id| {
            self.surfaces
                .get(&old_id)
                .map(|surface| (surface.owner_client, surface.object_id))
        });
        if let Some(old_id) = old {
            let mut leave_targets = Vec::new();
            for (&cid, client) in self.clients.iter() {
                for (&obj_id, obj) in &client.objects {
                    if let Object::Keyboard {
                        entered_surface: Some(entered),
                        ..
                    } = obj
                    {
                        if *entered == old_id {
                            leave_targets.push((cid, obj_id));
                        }
                    }
                }
            }
            for (cid, obj_id) in leave_targets {
                let surface_obj = old_surface
                    .filter(|(owner, _)| *owner == cid)
                    .map(|(_, obj)| obj)
                    .unwrap_or(0);
                let mut w = ArgWriter::new();
                w.u32(serial).object(surface_obj);
                self.client_send(cid, obj_id, 2, w);
                if let Some(client) = self.clients.get_mut(&cid) {
                    if let Some(Object::Keyboard { entered_surface, .. }) =
                        client.objects.get_mut(&obj_id)
                    {
                        *entered_surface = None;
                    }
                }
            }
        }
        // Notify zwp_text_input_v3 clients about the focus change.
        if let Some(_old_id) = old {
            if let Some((old_owner, old_surface_obj)) = old_surface {
                let mut leave_targets = Vec::new();
                if let Some(client) = self.clients.get(&old_owner) {
                    for (&obj_id, obj) in &client.objects {
                        if let Object::TextInput {
                            enabled: true,
                            surface_obj: Some(surface_obj),
                            ..
                        } = obj
                        {
                            if *surface_obj == old_surface_obj {
                                leave_targets.push(obj_id);
                            }
                        }
                    }
                }
                for obj_id in leave_targets {
                    let mut w = ArgWriter::new();
                    w.object(old_surface_obj);
                    self.client_send(old_owner, obj_id, 1, w);
                    if let Some(client) = self.clients.get_mut(&old_owner) {
                        if let Some(Object::TextInput { surface_obj, .. }) =
                            client.objects.get_mut(&obj_id)
                        {
                            *surface_obj = None;
                        }
                    }
                }
            }
        }
        self.focused_surface = surface_id;
        if let Some(new_id) = surface_id {
            let new_owner = self
                .surfaces
                .get(&new_id)
                .map(|surface| surface.owner_client);
            if let Some(owner) = new_owner {
                let new_surface_obj = self
                    .surfaces
                    .get(&new_id)
                    .map(|surface| surface.object_id)
                    .unwrap_or(0);
                let mut enter_text_inputs = Vec::new();
                if let Some(client) = self.clients.get(&owner) {
                    for (&obj_id, obj) in &client.objects {
                        if let Object::TextInput {
                            enabled: true,
                            surface_obj: None,
                            ..
                        } = obj
                        {
                            enter_text_inputs.push(obj_id);
                        }
                    }
                }
                for obj_id in enter_text_inputs {
                    let mut w = ArgWriter::new();
                    w.object(new_surface_obj);
                    self.client_send(owner, obj_id, 0, w);
                    if let Some(client) = self.clients.get_mut(&owner) {
                        if let Some(Object::TextInput { surface_obj, .. }) =
                            client.objects.get_mut(&obj_id)
                        {
                            *surface_obj = Some(new_surface_obj);
                        }
                    }
                }
            }
            if let Some(owner) = new_owner {
                let enter_targets: Vec<u32> = self
                    .clients
                    .get(&owner)
                    .map(|client| {
                        client
                            .objects
                            .iter()
                            .filter_map(|(&obj_id, obj)| match obj {
                                Object::Keyboard {
                                    entered_surface: None,
                                    ..
                                } => Some(obj_id),
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                for keyboard_obj in enter_targets {
                    self.send_keyboard_enter(owner, keyboard_obj, new_id);
                }
            }
        }
    }

    pub(super) fn apply_input(&mut self, input: DisplayInput) {
        match input {
            DisplayInput::PointerMotion { x, y } => self.pointer_motion(x, y),
            DisplayInput::PointerButton { button, pressed } => self.pointer_button(button, pressed),
            DisplayInput::PointerAxis { axis, value } => self.pointer_axis(axis, value),
            DisplayInput::Key { keycode, pressed } => self.key_event(keycode, pressed),
            DisplayInput::Modifiers {
                depressed,
                latched,
                locked,
                group,
            } => {
                self.modifiers = (depressed, latched, locked, group);
                let serial = self.next_serial();
                let targets = self.focused_keyboards();
                for (cid, obj) in targets {
                    self.send_keyboard_modifiers_to(cid, obj, serial);
                }
            }
            DisplayInput::TouchDown { id, x, y } => self.touch_event(TouchKind::Down, id, x, y),
            DisplayInput::TouchMotion { id, x, y } => {
                self.touch_event(TouchKind::Motion, id, x, y)
            }
            DisplayInput::TouchUp { id } => self.touch_event(TouchKind::Up, id, 0.0, 0.0),
            DisplayInput::TouchCancel => self.touch_cancel(),
            DisplayInput::TextCommit(text) => self.text_input_event(TextEvent::Commit(text)),
            DisplayInput::TextPreedit {
                text,
                cursor_begin,
                cursor_end,
            } => self.text_input_event(TextEvent::Preedit {
                text,
                cursor_begin,
                cursor_end,
            }),
            DisplayInput::TextDeleteSurrounding { before, after } => {
                self.text_input_event(TextEvent::Delete { before, after })
            }
            DisplayInput::SetHostClipboard(text) => {
                self.clipboard.host_text = text;
                self.send_clipboard_to_all();
            }
            DisplayInput::SetForeground(foreground) => {
                let changed = self.clipboard.foreground != foreground;
                self.clipboard.foreground = foreground;
                if changed {
                    self.send_clipboard_to_all();
                    if !foreground {
                        self.clipboard.guest_selection = None;
                    }
                }
            }
            DisplayInput::SetClipboardPolicy(policy) => {
                let changed = self.clipboard.policy != policy;
                self.clipboard.policy = policy;
                if changed {
                    self.send_clipboard_to_all();
                }
            }
            DisplayInput::SetOutput {
                width,
                height,
                scale,
            } => self.set_output(width, height, scale),
            DisplayInput::CloseToplevel => self.close_all_toplevels(),
        }
    }

    pub(super) fn focused_keyboards(&self) -> Vec<(u64, u32)> {
        let Some(surface_id) = self.focused_surface else {
            return Vec::new();
        };
        let Some(owner) = self.surfaces.get(&surface_id).map(|s| s.owner_client) else {
            return Vec::new();
        };
        self.clients
            .get(&owner)
            .map(|client| {
                client
                    .objects
                    .iter()
                    .filter_map(|(&obj_id, obj)| {
                        matches!(obj, Object::Keyboard { .. }).then_some((owner, obj_id))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn focused_owner(&self) -> Option<u64> {
        self.focused_surface
            .and_then(|id| self.surfaces.get(&id).map(|s| s.owner_client))
    }

    pub(super) fn focused_pointer_objects(&self, owner: u64) -> Vec<(u64, u32, u32)> {
        self.clients
            .get(&owner)
            .map(|client| {
                client
                    .objects
                    .iter()
                    .filter_map(|(&obj_id, obj)| match obj {
                        Object::Pointer { version } => Some((owner, obj_id, *version)),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn pointer_motion(&mut self, x: f32, y: f32) {
        self.pointer_pos = (x, y);
        let Some(surface_id) = self.focused_surface else {
            return;
        };
        let Some(owner) = self.surfaces.get(&surface_id).map(|s| s.owner_client) else {
            return;
        };
        let surface_obj = self
            .surfaces
            .get(&surface_id)
            .map(|s| s.object_id)
            .unwrap_or(0);
        let serial = self.next_serial();
        let time = self.now_ms();
        if self.pointer_focus_surface != Some(surface_id) {
            if let Some(old_id) = self.pointer_focus_surface.take() {
                if let Some(old_owner) = self.surfaces.get(&old_id).map(|s| s.owner_client) {
                    let old_obj = self.surfaces.get(&old_id).map(|s| s.object_id).unwrap_or(0);
                    let pointers = self.focused_pointer_objects(old_owner);
                    for (cid, obj, _) in pointers {
                        let mut w = ArgWriter::new();
                        w.u32(serial).object(old_obj);
                        self.client_send(cid, obj, 1, w);
                    }
                }
            }
            self.pointer_focus_surface = Some(surface_id);
            let pointers = self.focused_pointer_objects(owner);
            for (cid, obj, _version) in pointers {
                let mut w = ArgWriter::new();
                w.u32(serial)
                    .object(surface_obj)
                    .fixed(x)
                    .fixed(y);
                self.client_send(cid, obj, 0, w);
            }
        }
        let pointers = self.focused_pointer_objects(owner);
        for (cid, obj, version) in pointers {
            let mut w = ArgWriter::new();
            w.u32(time).fixed(x).fixed(y);
            self.client_send(cid, obj, 2, w);
            if version >= 5 {
                let w = ArgWriter::new();
                self.client_send(cid, obj, 5, w);
            }
        }
    }

    pub(super) fn pointer_button(&mut self, button: u32, pressed: bool) {
        let Some(surface_id) = self.focused_surface else {
            return;
        };
        let Some(owner) = self.surfaces.get(&surface_id).map(|s| s.owner_client) else {
            return;
        };
        let serial = self.next_serial();
        let time = self.now_ms();
        let state = if pressed {
            BUTTON_STATE_PRESSED
        } else {
            BUTTON_STATE_RELEASED
        };
        let pointers = self.focused_pointer_objects(owner);
        for (cid, obj, version) in pointers {
            let mut w = ArgWriter::new();
            w.u32(serial).u32(time).u32(button).u32(state);
            self.client_send(cid, obj, 3, w);
            if version >= 5 {
                let w = ArgWriter::new();
                self.client_send(cid, obj, 5, w);
            }
        }
    }

    pub(super) fn pointer_axis(&mut self, axis: u32, value: f32) {
        let Some(owner) = self.focused_owner() else {
            return;
        };
        let time = self.now_ms();
        let pointers = self.focused_pointer_objects(owner);
        for (cid, obj, version) in pointers {
            let mut w = ArgWriter::new();
            w.u32(time).u32(axis).fixed(value);
            self.client_send(cid, obj, 4, w);
            if version >= 5 {
                let w = ArgWriter::new();
                self.client_send(cid, obj, 5, w);
            }
        }
    }

    pub(super) fn key_event(&mut self, keycode: u32, pressed: bool) {
        let serial = self.next_serial();
        let time = self.now_ms();
        let state = if pressed {
            KEY_STATE_PRESSED
        } else {
            KEY_STATE_RELEASED
        };
        let keyboards = self.focused_keyboards();
        for (cid, obj) in keyboards {
            let mut w = ArgWriter::new();
            w.u32(serial).u32(time).u32(keycode).u32(state);
            self.client_send(cid, obj, 3, w);
        }
    }

    pub(super) fn touch_targets(&self) -> Option<(u64, u32)> {
        let surface_id = self.focused_surface?;
        let surface = self.surfaces.get(&surface_id)?;
        Some((surface.owner_client, surface.object_id))
    }

    pub(super) fn touch_event(&mut self, kind: TouchKind, id: i32, x: f32, y: f32) {
        let Some((owner, surface_obj)) = self.touch_targets() else {
            return;
        };
        let serial = self.next_serial();
        let time = self.now_ms();
        let touches: Vec<(u64, u32, u32)> = self
            .clients
            .get(&owner)
            .map(|client| {
                client
                    .objects
                    .iter()
                    .filter_map(|(&obj_id, obj)| match obj {
                        Object::Touch { version } => Some((owner, obj_id, *version)),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (cid, obj, version) in touches {
            match kind {
                TouchKind::Down => {
                    let mut w = ArgWriter::new();
                    w.u32(serial).u32(time).object(surface_obj).i32(id).fixed(x).fixed(y);
                    self.client_send(cid, obj, 0, w);
                }
                TouchKind::Up => {
                    let mut w = ArgWriter::new();
                    w.u32(serial).u32(time).i32(id);
                    self.client_send(cid, obj, 1, w);
                }
                TouchKind::Motion => {
                    let mut w = ArgWriter::new();
                    w.u32(time).i32(id).fixed(x).fixed(y);
                    self.client_send(cid, obj, 2, w);
                }
            }
            if version >= 5 {
                let w = ArgWriter::new();
                self.client_send(cid, obj, 3, w);
            }
        }
    }

    pub(super) fn touch_cancel(&mut self) {
        let Some((owner, _)) = self.touch_targets() else {
            return;
        };
        let touches: Vec<(u64, u32)> = self
            .clients
            .get(&owner)
            .map(|client| {
                client
                    .objects
                    .iter()
                    .filter_map(|(&obj_id, obj)| {
                        matches!(obj, Object::Touch { .. }).then_some((owner, obj_id))
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (cid, obj) in touches {
            let w = ArgWriter::new();
            self.client_send(cid, obj, 4, w);
        }
    }

    pub(super) fn text_input_event(&mut self, event: TextEvent) {
        let Some(surface_id) = self.focused_surface else {
            return;
        };
        let Some(owner) = self.surfaces.get(&surface_id).map(|s| s.owner_client) else {
            return;
        };
        let surface_obj = self
            .surfaces
            .get(&surface_id)
            .map(|s| s.object_id)
            .unwrap_or(0);
        let targets: Vec<(u64, u32)> = self
            .clients
            .get(&owner)
            .map(|client| {
                client
                    .objects
                    .iter()
                    .filter_map(|(&obj_id, obj)| match obj {
                        Object::TextInput {
                            enabled: true,
                            surface_obj: Some(obj),
                            ..
                        } if *obj == surface_obj => Some((owner, obj_id)),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        if targets.is_empty() {
            return;
        }
        let serial = self.next_serial();
        for (cid, obj) in targets {
            match &event {
                TextEvent::Commit(text) => {
                    let mut w = ArgWriter::new();
                    w.string("").i32(0).i32(0);
                    self.client_send(cid, obj, 2, w);
                    let mut w = ArgWriter::new();
                    w.string(text);
                    self.client_send(cid, obj, 3, w);
                }
                TextEvent::Preedit {
                    text,
                    cursor_begin,
                    cursor_end,
                } => {
                    let mut w = ArgWriter::new();
                    w.string(text).i32(*cursor_begin).i32(*cursor_end);
                    self.client_send(cid, obj, 2, w);
                }
                TextEvent::Delete { before, after } => {
                    let mut w = ArgWriter::new();
                    w.u32(*before).u32(*after);
                    self.client_send(cid, obj, 4, w);
                }
            }
            let mut w = ArgWriter::new();
            w.u32(serial);
            self.client_send(cid, obj, 5, w);
        }
    }
}
