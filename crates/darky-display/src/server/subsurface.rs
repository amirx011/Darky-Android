use super::*;
use super::compositor::PARENT_SENTINEL;
use super::protocol::*;

impl ServerState {
    pub(super) fn create_subsurface(
        &mut self,
        cid: u64,
        compositor_obj: u32,
        r: &mut ArgReader<'_>,
    ) -> Result<(), String> {
        let id = r.new_id()?;
        let surface_obj = r.object()?;
        let parent_obj = r.object()?;
        r.expect_end()?;
        self.ensure_new_id(cid, id, compositor_obj)?;
        let surface_id = self.surface_id_for_object(cid, surface_obj)?;
        let parent_id = self.surface_id_for_object(cid, parent_obj)?;
        if surface_id == parent_id {
            return Err("surface cannot be its own parent".to_string());
        }
        // The parent must not be a descendant of the child surface.
        let mut ancestor = parent_id;
        for _ in 0..64 {
            if ancestor == surface_id {
                return Err("parent surface is a descendant of the surface".to_string());
            }
            let Some(surface) = self.surfaces.get(&ancestor) else {
                break;
            };
            match surface.role {
                SurfaceRole::Subsurface {
                    parent_surface_id, ..
                } => ancestor = parent_surface_id,
                _ => break,
            }
        }
        {
            let surface = self
                .surfaces
                .get_mut(&surface_id)
                .ok_or_else(|| "unknown surface".to_string())?;
            if surface.role != SurfaceRole::None {
                return Err("surface already has a role".to_string());
            }
            surface.role = SurfaceRole::Subsurface {
                parent_surface_id: parent_id,
                subsurface_obj: id,
            };
            surface.subsurface_sync = true;
            surface.subsurface_pos = (0, 0);
            surface.subsurface_pending_pos = None;
        }
        self.release_cached_subsurface(surface_id);
        self.surface_stack.retain(|&surface| surface != surface_id);
        let parent = self
            .surfaces
            .get_mut(&parent_id)
            .ok_or_else(|| "unknown parent surface".to_string())?;
        let order = parent
            .subsurface_pending_order
            .get_or_insert_with(|| parent.subsurface_order.clone());
        if !order.contains(&PARENT_SENTINEL) {
            order.insert(0, PARENT_SENTINEL);
        }
        order.retain(|&id| id != surface_id);
        order.push(surface_id);
        self.put_object(cid, id, Object::Subsurface { surface_id })
    }

    pub(super) fn dispatch_subsurface_request(
        &mut self,
        cid: u64,
        surface_id: u32,
        opcode: u16,
        r: &mut ArgReader<'_>,
    ) -> Result<bool, String> {
        match opcode {
            0 => {
                r.expect_end()?;
                self.destroy_subsurface(surface_id);
                Ok(false)
            }
            1 => {
                let x = r.i32()?;
                let y = r.i32()?;
                r.expect_end()?;
                let surface = self
                    .surfaces
                    .get_mut(&surface_id)
                    .ok_or_else(|| "unknown surface".to_string())?;
                if !matches!(surface.role, SurfaceRole::Subsurface { .. }) {
                    return Err("surface is not a subsurface".to_string());
                }
                surface.subsurface_pending_pos = Some((x, y));
                Ok(true)
            }
            2 | 3 => {
                let sibling_obj = r.object()?;
                r.expect_end()?;
                let sibling_id = self.surface_id_for_object(cid, sibling_obj)?;
                self.restack_subsurface(surface_id, sibling_id, opcode == 2)?;
                Ok(true)
            }
            4 => {
                r.expect_end()?;
                let surface = self
                    .surfaces
                    .get_mut(&surface_id)
                    .ok_or_else(|| "unknown surface".to_string())?;
                if !matches!(surface.role, SurfaceRole::Subsurface { .. }) {
                    return Err("surface is not a subsurface".to_string());
                }
                surface.subsurface_sync = true;
                Ok(true)
            }
            5 => {
                r.expect_end()?;
                let surface = self
                    .surfaces
                    .get_mut(&surface_id)
                    .ok_or_else(|| "unknown surface".to_string())?;
                if !matches!(surface.role, SurfaceRole::Subsurface { .. }) {
                    return Err("surface is not a subsurface".to_string());
                }
                surface.subsurface_sync = false;
                if !self.is_effectively_sync(surface_id) {
                    self.apply_cached_state_now(surface_id);
                }
                Ok(true)
            }
            _ => Err(format!("invalid wl_subsurface method {opcode}")),
        }
    }

    fn destroy_subsurface(&mut self, surface_id: u32) {
        let Some(surface) = self.surfaces.get(&surface_id) else {
            return;
        };
        let SurfaceRole::Subsurface {
            parent_surface_id, ..
        } = surface.role
        else {
            return;
        };
        let was_visible = surface.mapped;
        if let Some(parent) = self.surfaces.get_mut(&parent_surface_id) {
            parent.subsurface_order.retain(|&id| id != surface_id);
            if let Some(pending) = parent.subsurface_pending_order.as_mut() {
                pending.retain(|&id| id != surface_id);
            }
        }
        if let Some(surface) = self.surfaces.get_mut(&surface_id) {
            surface.role = SurfaceRole::None;
            surface.mapped = false;
            surface.committed_image = None;
            surface.subsurface_pos = (0, 0);
            surface.subsurface_pending_pos = None;
            surface.subsurface_sync = true;
        }
        self.release_cached_subsurface(surface_id);
        self.surface_stack.retain(|&id| id != surface_id);
        if was_visible {
            self.recomposite_and_publish(vec![DamageRect::full(self.width, self.height)]);
        }
    }

    fn restack_subsurface(
        &mut self,
        surface_id: u32,
        sibling_id: u32,
        above: bool,
    ) -> Result<(), String> {
        let parent_id = match self.surfaces.get(&surface_id).map(|surface| surface.role) {
            Some(SurfaceRole::Subsurface {
                parent_surface_id, ..
            }) => parent_surface_id,
            _ => return Err("surface is not a subsurface".to_string()),
        };
        if sibling_id == surface_id {
            return Err("subsurface cannot be its own sibling".to_string());
        }
        if sibling_id != parent_id {
            let sibling_parent = match self.surfaces.get(&sibling_id).map(|surface| surface.role) {
                Some(SurfaceRole::Subsurface {
                    parent_surface_id, ..
                }) => parent_surface_id,
                _ => {
                    return Err("sibling is not a sibling or the parent".to_string());
                }
            };
            if sibling_parent != parent_id {
                return Err("sibling is not a sibling or the parent".to_string());
            }
        }
        let reference = if sibling_id == parent_id {
            PARENT_SENTINEL
        } else {
            sibling_id
        };
        let parent = self
            .surfaces
            .get_mut(&parent_id)
            .ok_or_else(|| "unknown parent surface".to_string())?;
        let order = parent
            .subsurface_pending_order
            .get_or_insert_with(|| parent.subsurface_order.clone());
        if !order.contains(&PARENT_SENTINEL) {
            order.insert(0, PARENT_SENTINEL);
        }
        if !order.contains(&surface_id) {
            order.push(surface_id);
        }
        order.retain(|&id| id != surface_id);
        let Some(position) = order.iter().position(|&id| id == reference) else {
            return Err("reference surface is not in the parent stack".to_string());
        };
        let insert_at = if above { position + 1 } else { position };
        order.insert(insert_at, surface_id);
        Ok(())
    }
}
