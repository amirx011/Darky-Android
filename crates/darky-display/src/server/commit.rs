use super::*;
use super::compositor::PARENT_SENTINEL;
use super::protocol::*;

#[derive(Default)]
struct CommitEffects {
    damage: Vec<DamageRect>,
    full_damage: bool,
    render: bool,
    callbacks_added: bool,
    focus_surface: Option<u32>,
}

impl ServerState {
    pub(super) fn surface_commit(&mut self, _cid: u64, surface_id: u32) -> Result<(), String> {
        let Some(surface) = self.surfaces.get(&surface_id) else {
            return Err("unknown surface".to_string());
        };
        if matches!(surface.role, SurfaceRole::Subsurface { .. })
            && self.is_effectively_sync(surface_id)
        {
            self.cache_subsurface_commit(surface_id)?;
            return Ok(());
        }
        let mut fx = CommitEffects::default();
        self.apply_live_commit(surface_id, &mut fx);
        self.finish_effects(fx);
        Ok(())
    }

    /// Apply a synchronized subsurface's cached state immediately when it is
    /// switched to desynchronized mode.
    pub(super) fn apply_cached_state_now(&mut self, surface_id: u32) {
        let cached = self
            .surfaces
            .get_mut(&surface_id)
            .and_then(|surface| surface.subsurface_cached.take());
        let callbacks = self
            .surfaces
            .get_mut(&surface_id)
            .map(|surface| std::mem::take(&mut surface.subsurface_cached_callbacks))
            .unwrap_or_default();
        if cached.is_none() && callbacks.is_empty() {
            return;
        }
        let mut fx = CommitEffects::default();
        let applied = cached.is_some();
        if let Some(pending) = cached {
            self.apply_pending_state(surface_id, pending, callbacks, &mut fx);
        } else if !callbacks.is_empty() {
            self.pending_present_callbacks.extend(callbacks);
            fx.callbacks_added = true;
        }
        self.apply_children_state(surface_id, false, applied, &mut fx);
        self.finish_effects(fx);
    }

    pub(super) fn recomposite_and_publish(&mut self, damage: Vec<DamageRect>) {
        self.recomposite();
        self.publish_frame(damage);
        self.wake();
    }

    fn cache_subsurface_commit(&mut self, surface_id: u32) -> Result<(), String> {
        let (pending, callbacks) = {
            let surface = self
                .surfaces
                .get_mut(&surface_id)
                .ok_or("unknown surface")?;
            (
                std::mem::take(&mut surface.pending),
                std::mem::take(&mut surface.pending_callbacks),
            )
        };
        let replaced_buffer = {
            let surface = self
                .surfaces
                .get_mut(&surface_id)
                .ok_or("unknown surface")?;
            surface.pending.scale = pending.scale;
            surface.pending.transform = pending.transform;
            surface.pending.opaque_region = pending.opaque_region.clone();
            surface.pending.viewport_source = pending.viewport_source;
            surface.pending.viewport_destination = pending.viewport_destination;
            let replaced = match (&surface.subsurface_cached, &pending.buffer) {
                (Some(cached), Some(_)) => match &cached.buffer {
                    Some(Some(old)) => Some(old.clone()),
                    _ => None,
                },
                _ => None,
            };
            let cached = surface
                .subsurface_cached
                .get_or_insert_with(PendingSurface::default);
            if let Some(replacement) = pending.buffer {
                cached.buffer = Some(replacement);
            }
            cached.damage_surface.extend(pending.damage_surface);
            cached.damage_buffer.extend(pending.damage_buffer);
            cached.scale = pending.scale;
            cached.transform = pending.transform;
            cached.viewport_source = pending.viewport_source;
            cached.viewport_destination = pending.viewport_destination;
            if pending.opaque_region.is_some() {
                cached.opaque_region = pending.opaque_region;
            }
            surface.subsurface_cached_callbacks.extend(callbacks);
            // Only release a buffer that was actually superseded.
            match (&replaced, &surface.subsurface_cached) {
                (Some(old), Some(cached)) => match &cached.buffer {
                    Some(Some(new)) if new.buffer_obj == old.buffer_obj => None,
                    _ => replaced,
                },
                _ => replaced,
            }
        };
        if let Some(buffer) = replaced_buffer {
            self.release_buffer(&buffer);
        }
        Ok(())
    }

    fn apply_live_commit(&mut self, surface_id: u32, fx: &mut CommitEffects) {
        let Some(surface) = self.surfaces.get(&surface_id) else {
            return;
        };
        let owner = surface.owner_client;
        let role = surface.role;

        // Ensure the initial xdg configure is emitted on the initial commit.
        if let SurfaceRole::XdgSurface {
            xdg_surface_obj, ..
        } = role
        {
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
        }

        let pending = std::mem::take(
            &mut self
                .surfaces
                .get_mut(&surface_id)
                .expect("surface checked above")
                .pending,
        );
        let callbacks = std::mem::take(
            &mut self
                .surfaces
                .get_mut(&surface_id)
                .expect("surface checked above")
                .pending_callbacks,
        );
        let buffer_attached = matches!(pending.buffer, Some(Some(_)));
        let mapped_now = self.apply_pending_state(surface_id, pending, callbacks, fx);
        if mapped_now
            && matches!(
                role,
                SurfaceRole::XdgSurface {
                    role: XdgSurfaceRole::Toplevel { .. },
                    ..
                }
            )
        {
            self.configure_mapped_toplevel(surface_id);
        }
        let is_subsurface = self.is_subsurface(surface_id);
        if !is_subsurface && mapped_now {
            self.touch_root(surface_id);
            fx.focus_surface = Some(surface_id);
        }
        if !is_subsurface && !buffer_attached {
            self.ensure_root_focus(surface_id, fx);
        }
        self.apply_children_state(surface_id, false, true, fx);
    }

    fn ensure_root_focus(&mut self, surface_id: u32, fx: &mut CommitEffects) {
        let unmapped_focused = self
            .focused_surface
            .and_then(|id| self.surfaces.get(&id))
            .is_none_or(|surface| !surface.mapped);
        if !unmapped_focused && self.focused_surface == Some(surface_id) {
            if !self
                .surfaces
                .get(&surface_id)
                .is_some_and(|surface| surface.mapped)
            {
                fx.focus_surface = None;
                self.set_focus(None);
            }
            return;
        }
        if unmapped_focused {
            if let Some(top) = self
                .surface_stack
                .iter()
                .rev()
                .copied()
                .find(|id| self.surfaces.get(id).is_some_and(|surface| surface.mapped))
            {
                fx.focus_surface = Some(top);
            } else if self.focused_surface.is_some() {
                self.set_focus(None);
            }
        }
    }

    /// Apply double-buffered child placement and cached state after the
    /// parent surface state is applied.
    fn apply_children_state(
        &mut self,
        parent_id: u32,
        parent_eff_sync: bool,
        parent_state_applied: bool,
        fx: &mut CommitEffects,
    ) {
        if let Some(parent) = self.surfaces.get_mut(&parent_id) {
            if let Some(pending) = parent.subsurface_pending_order.take() {
                if pending != parent.subsurface_order {
                    parent.subsurface_order = pending;
                    fx.full_damage = true;
                    fx.render = true;
                }
            }
        }
        let order = self
            .surfaces
            .get(&parent_id)
            .map(|surface| surface.subsurface_order.clone())
            .unwrap_or_default();
        for entry in order {
            if entry == PARENT_SENTINEL {
                continue;
            }
            let child_id = entry;
            if parent_state_applied {
                if let Some(child) = self.surfaces.get_mut(&child_id) {
                    if let Some(pos) = child.subsurface_pending_pos.take() {
                        if child.subsurface_pos != pos {
                            child.subsurface_pos = pos;
                            fx.full_damage = true;
                            fx.render = true;
                        }
                    }
                }
            }
            let child_eff_sync = self
                .surfaces
                .get(&child_id)
                .is_some_and(|child| child.subsurface_sync)
                || parent_eff_sync;
            if !child_eff_sync {
                continue;
            }
            let cached = self
                .surfaces
                .get_mut(&child_id)
                .and_then(|child| child.subsurface_cached.take());
            let cached_callbacks = self
                .surfaces
                .get_mut(&child_id)
                .map(|child| std::mem::take(&mut child.subsurface_cached_callbacks))
                .unwrap_or_default();
            let applied = cached.is_some();
            if let Some(pending) = cached {
                self.apply_pending_state(child_id, pending, cached_callbacks, fx);
            } else if !cached_callbacks.is_empty() {
                self.pending_present_callbacks.extend(cached_callbacks);
                fx.callbacks_added = true;
            }
            if applied {
                self.apply_children_state(child_id, child_eff_sync, true, fx);
            }
        }
    }

    fn apply_pending_state(
        &mut self,
        surface_id: u32,
        pending: PendingSurface,
        callbacks: Vec<(u64, u32)>,
        fx: &mut CommitEffects,
    ) -> bool {
        let origin = self.surface_origin(surface_id);
        let output_scale = self.scale.max(1) as u32;
        let mut mapped_now = false;
        let mut render = false;
        let mut damage_rects: Vec<DamageRect> = Vec::new();
        let mut release_buffer = None;

        {
            let Some(surface) = self.surfaces.get_mut(&surface_id) else {
                return false;
            };
            surface.pending.scale = pending.scale;
            surface.pending.transform = pending.transform;
            surface.pending.opaque_region = pending.opaque_region.clone();
            surface.pending.viewport_source = pending.viewport_source;
            surface.pending.viewport_destination = pending.viewport_destination;

            let committed_dims = |surface: &SurfaceState| {
                surface.committed_image.as_ref().map(|image| {
                    let geom = viewporter::resolve_viewport(
                        image.width,
                        image.height,
                        surface.committed_scale,
                        surface.committed_viewport_source,
                        surface.committed_viewport_destination,
                    );
                    (
                        geom.width.saturating_mul(output_scale),
                        geom.height.saturating_mul(output_scale),
                    )
                })
            };
            let old_dims = committed_dims(surface);
            let was_mapped = surface.mapped;
            let properties_changed = pending.scale != surface.committed_scale
                || pending.transform != surface.committed_transform
                || pending.viewport_source != surface.committed_viewport_source
                || pending.viewport_destination != surface.committed_viewport_destination;
            let viewport_active = pending.viewport_source.is_some()
                || pending.viewport_destination.is_some()
                || pending.scale != 1
                || pending.transform != 0
                || output_scale != 1;

            match pending.buffer {
                Some(None) => {
                    if surface.committed_image.is_some() || surface.mapped {
                        surface.committed_image = None;
                        surface.mapped = false;
                        if let Some((width, height)) = old_dims {
                            damage_rects.push(DamageRect::full(width, height));
                        }
                        render = true;
                    }
                    surface.committed_scale = pending.scale;
                    surface.committed_transform = pending.transform;
                    surface.committed_viewport_source = pending.viewport_source;
                    surface.committed_viewport_destination = pending.viewport_destination;
                    surface.opaque_region = pending.opaque_region.clone();
                }
                Some(Some(buffer)) => {
                    let geometry = buffer.geometry;
                    let pixels_opt: Result<Vec<u8>, String> =
                        if let Some(rgba) = buffer.solid_pixel {
                            Ok(vec![rgba[2], rgba[1], rgba[0], rgba[3]])
                        } else if let Some(pool) = &buffer.pool {
                            let pool = pool.borrow();
                            pool.buffer_pixels(&geometry).map(|slice| slice.to_vec())
                        } else {
                            Err("buffer has no backing storage".to_string())
                        };
                    match pixels_opt {
                        Ok(pixels) => {
                            let geom = viewporter::resolve_viewport(
                                geometry.width,
                                geometry.height,
                                pending.scale,
                                pending.viewport_source,
                                pending.viewport_destination,
                            );
                            let new_dims = (
                                geom.width.saturating_mul(output_scale),
                                geom.height.saturating_mul(output_scale),
                            );
                            let same_size = old_dims == Some(new_dims);
                            let changed = !same_size || !was_mapped || properties_changed;
                            surface.committed_image = Some(CommittedImage {
                                width: geometry.width,
                                height: geometry.height,
                                stride: geometry.stride,
                                format: geometry.format,
                                pixels,
                            });
                            surface.committed_scale = pending.scale;
                            surface.committed_transform = pending.transform;
                            surface.committed_viewport_source = pending.viewport_source;
                            surface.committed_viewport_destination =
                                pending.viewport_destination;
                            surface.opaque_region = pending.opaque_region.clone();
                            surface.mapped = true;
                            mapped_now = !was_mapped;
                            if changed {
                                if let Some((old_w, old_h)) = old_dims {
                                    if (old_w, old_h) != new_dims {
                                        damage_rects.push(DamageRect::full(old_w, old_h));
                                    }
                                }
                                damage_rects.push(DamageRect::full(new_dims.0, new_dims.1));
                            } else if viewport_active {
                                damage_rects.push(DamageRect::full(new_dims.0, new_dims.1));
                            } else {
                                damage_rects.extend(surface_damage_rects(
                                    new_dims.0,
                                    new_dims.1,
                                    pending.scale,
                                    false,
                                    &pending.damage_surface,
                                    &pending.damage_buffer,
                                ));
                            }
                            render = true;
                            release_buffer = Some(buffer);
                        }
                        Err(err) => {
                            // Truncated or invalid backing pool: keep previous
                            // frame and do not display the buffer.
                            log_error(&format!("rejected shm buffer commit: {err}"));
                        }
                    }
                }
                None => {
                    if let Some(image) = surface.committed_image.as_ref() {
                        let (image_w, image_h) = (image.width, image.height);
                        if properties_changed {
                            let geom = viewporter::resolve_viewport(
                                image_w,
                                image_h,
                                pending.scale,
                                pending.viewport_source,
                                pending.viewport_destination,
                            );
                            let new_dims = (
                                geom.width.saturating_mul(output_scale),
                                geom.height.saturating_mul(output_scale),
                            );
                            let old = old_dims.unwrap_or(new_dims);
                            surface.committed_scale = pending.scale;
                            surface.committed_transform = pending.transform;
                            surface.committed_viewport_source = pending.viewport_source;
                            surface.committed_viewport_destination =
                                pending.viewport_destination;
                            surface.opaque_region = pending.opaque_region.clone();
                            if old != new_dims {
                                damage_rects.push(DamageRect::full(old.0, old.1));
                            }
                            damage_rects.push(DamageRect::full(new_dims.0, new_dims.1));
                            render = true;
                        } else if !pending.damage_surface.is_empty()
                            || !pending.damage_buffer.is_empty()
                        {
                            let dims = old_dims.unwrap_or((image_w, image_h));
                            if viewport_active {
                                damage_rects.push(DamageRect::full(dims.0, dims.1));
                            } else {
                                damage_rects.extend(surface_damage_rects(
                                    dims.0,
                                    dims.1,
                                    pending.scale,
                                    false,
                                    &pending.damage_surface,
                                    &pending.damage_buffer,
                                ));
                            }
                            render = true;
                        }
                    }
                }
            }
        }

        if let Some(buffer) = release_buffer {
            self.release_buffer(&buffer);
        }
        if render {
            for rect in damage_rects {
                if let Some(translated) = self.translate_damage(rect, origin) {
                    fx.damage.push(translated);
                }
            }
            fx.render = true;
        }
        if !callbacks.is_empty() {
            self.pending_present_callbacks.extend(callbacks);
            fx.callbacks_added = true;
        }
        mapped_now
    }

    pub(super) fn release_buffer(&mut self, buffer: &BufferRef) {
        let exists = self
            .clients
            .get(&buffer.owner_client)
            .is_some_and(|client| client.objects.contains_key(&buffer.buffer_obj));
        if !exists {
            return;
        }
        // wl_buffer.release has no arguments.
        let w = ArgWriter::new();
        self.client_send(buffer.owner_client, buffer.buffer_obj, 0, w);
    }

    pub(super) fn release_cached_subsurface(&mut self, surface_id: u32) {
        let cached = self
            .surfaces
            .get_mut(&surface_id)
            .and_then(|surface| surface.subsurface_cached.take());
        if let Some(pending) = cached {
            if let Some(Some(buffer)) = pending.buffer {
                self.release_buffer(&buffer);
            }
        }
        if let Some(surface) = self.surfaces.get_mut(&surface_id) {
            surface.subsurface_cached_callbacks.clear();
            surface.subsurface_pending_pos = None;
        }
    }

    fn finish_effects(&mut self, mut fx: CommitEffects) {
        if fx.full_damage {
            fx.damage = vec![DamageRect::full(self.width, self.height)];
        }
        if fx.render {
            self.recomposite();
        }
        if let Some(surface_id) = fx.focus_surface {
            self.set_focus(Some(surface_id));
        }
        if fx.render || fx.callbacks_added {
            if fx.render && fx.damage.is_empty() {
                fx.damage.push(DamageRect::full(self.width, self.height));
            }
            self.publish_frame(fx.damage);
            self.wake();
        }
    }

    // ── Input / control handling ────────────────────────────────────────────

    pub(super) fn remove_surface(&mut self, surface_id: u32) {
        let was_focused = self.focused_surface == Some(surface_id);
        let was_pointer = self.pointer_focus_surface == Some(surface_id);
        let mut was_visible = false;
        if let Some(surface) = self.surfaces.get(&surface_id) {
            was_visible = surface.mapped;
            let role = surface.role;
            if let SurfaceRole::Subsurface {
                parent_surface_id, ..
            } = role
            {
                if let Some(parent) = self.surfaces.get_mut(&parent_surface_id) {
                    parent.subsurface_order.retain(|&id| id != surface_id);
                    if let Some(pending) = parent.subsurface_pending_order.as_mut() {
                        pending.retain(|&id| id != surface_id);
                    }
                }
            }
        }
        let children: Vec<u32> = self
            .surfaces
            .get(&surface_id)
            .map(|surface| {
                surface
                    .subsurface_order
                    .iter()
                    .copied()
                    .filter(|&id| id != PARENT_SENTINEL)
                    .collect()
            })
            .unwrap_or_default();
        for child in children {
            if let Some(child_surface) = self.surfaces.get_mut(&child) {
                was_visible |= child_surface.mapped;
                child_surface.mapped = false;
                child_surface.committed_image = None;
            }
            self.release_cached_subsurface(child);
        }
        if self.focused_surface == Some(surface_id) {
            self.set_focus(None);
        }
        if was_pointer {
            self.pointer_focus_surface = None;
        }
        self.release_cached_subsurface(surface_id);
        self.surface_stack.retain(|&id| id != surface_id);
        self.surfaces.remove(&surface_id);
        if was_visible {
            self.recomposite();
            let top = self
                .surface_stack
                .iter()
                .rev()
                .copied()
                .find(|id| self.surfaces.get(id).is_some_and(|surface| surface.mapped));
            if was_focused || self.focused_surface.is_none() {
                self.set_focus(top);
            }
            self.publish_frame(vec![DamageRect::full(self.width, self.height)]);
            self.wake();
        }
    }
}
