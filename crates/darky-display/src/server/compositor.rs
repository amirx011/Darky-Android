use super::*;
use super::protocol::*;

const MAX_SURFACE_DEPTH: usize = 64;

/// Sentinel stored in `subsurface_order` for the parent surface itself.
pub(super) const PARENT_SENTINEL: u32 = 0;

impl ServerState {
    pub(super) fn is_subsurface(&self, surface_id: u32) -> bool {
        matches!(
            self.surfaces.get(&surface_id).map(|surface| surface.role),
            Some(SurfaceRole::Subsurface { .. })
        )
    }

    /// A subsurface is effectively synchronized when it, or any ancestor
    /// subsurface, is in synchronized mode.
    pub(super) fn is_effectively_sync(&self, surface_id: u32) -> bool {
        let mut current = surface_id;
        for _ in 0..MAX_SURFACE_DEPTH {
            let Some(surface) = self.surfaces.get(&current) else {
                return false;
            };
            let SurfaceRole::Subsurface {
                parent_surface_id, ..
            } = surface.role
            else {
                return false;
            };
            if surface.subsurface_sync {
                return true;
            }
            current = parent_surface_id;
        }
        false
    }

    pub(super) fn surface_origin(&self, surface_id: u32) -> (i32, i32) {
        let mut origin = (0i32, 0i32);
        let mut current = surface_id;
        for _ in 0..MAX_SURFACE_DEPTH {
            let Some(surface) = self.surfaces.get(&current) else {
                break;
            };
            let SurfaceRole::Subsurface {
                parent_surface_id, ..
            } = surface.role
            else {
                break;
            };
            origin.0 = origin.0.saturating_add(surface.subsurface_pos.0);
            origin.1 = origin.1.saturating_add(surface.subsurface_pos.1);
            current = parent_surface_id;
        }
        origin
    }

    pub(super) fn translate_damage(
        &self,
        rect: DamageRect,
        origin: (i32, i32),
    ) -> Option<DamageRect> {
        let x0 = rect.x as i64 + origin.0 as i64;
        let y0 = rect.y as i64 + origin.1 as i64;
        let x1 = x0 + rect.width as i64;
        let y1 = y0 + rect.height as i64;
        let x0 = x0.clamp(0, self.width as i64) as u32;
        let y0 = y0.clamp(0, self.height as i64) as u32;
        let x1 = x1.clamp(0, self.width as i64) as u32;
        let y1 = y1.clamp(0, self.height as i64) as u32;
        if x1 > x0 && y1 > y0 {
            Some(DamageRect::new(x0, y0, x1 - x0, y1 - y0))
        } else {
            None
        }
    }

    pub(super) fn touch_root(&mut self, surface_id: u32) {
        self.surface_stack.retain(|&id| id != surface_id);
        self.surface_stack.push(surface_id);
    }

    pub(super) fn recomposite(&mut self) {
        self.framebuffer.fill(0);
        for pixel in self.framebuffer.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        let roots = self.surface_stack.clone();
        let mut visited = Vec::new();
        let output_scale = self.scale.max(1) as u32;
        for root in roots {
            draw_surface_tree(
                &mut self.framebuffer,
                self.width,
                self.height,
                &self.surfaces,
                root,
                0,
                0,
                output_scale,
                &mut visited,
                0,
            );
        }
    }

    pub(super) fn publish_frame(&mut self, damage: Vec<DamageRect>) {
        let rgba = self.framebuffer.clone();
        self.frames.publish(rgba, self.width, self.height, damage);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_surface_tree(
    framebuffer: &mut [u8],
    frame_w: u32,
    frame_h: u32,
    surfaces: &HashMap<u32, SurfaceState>,
    surface_id: u32,
    origin_x: i32,
    origin_y: i32,
    output_scale: u32,
    visited: &mut Vec<u32>,
    depth: usize,
) {
    if depth >= MAX_SURFACE_DEPTH || visited.contains(&surface_id) {
        return;
    }
    let Some(surface) = surfaces.get(&surface_id) else {
        return;
    };
    if !surface.mapped {
        return;
    }
    visited.push(surface_id);
    let order = surface.subsurface_order.clone();
    for entry in order {
        if entry == PARENT_SENTINEL {
            if let Some(image) = surface.committed_image.as_ref() {
                let geometry = viewporter::resolve_viewport(
                    image.width,
                    image.height,
                    surface.committed_scale,
                    surface.committed_viewport_source,
                    surface.committed_viewport_destination,
                );
                draw_image(
                    framebuffer,
                    frame_w,
                    frame_h,
                    image,
                    &geometry,
                    output_scale,
                    origin_x,
                    origin_y,
                );
            }
            continue;
        }
        let Some(child) = surfaces.get(&entry) else {
            continue;
        };
        let child_x = origin_x.saturating_add(child.subsurface_pos.0);
        let child_y = origin_y.saturating_add(child.subsurface_pos.1);
        draw_surface_tree(
            framebuffer,
            frame_w,
            frame_h,
            surfaces,
            entry,
            child_x,
            child_y,
            output_scale,
            visited,
            depth + 1,
        );
    }
    visited.pop();
}

#[allow(clippy::too_many_arguments)]
fn draw_image(
    framebuffer: &mut [u8],
    frame_w: u32,
    frame_h: u32,
    image: &CommittedImage,
    geometry: &viewporter::ViewportGeometry,
    output_scale: u32,
    origin_x: i32,
    origin_y: i32,
) {
    let fw = frame_w as usize;
    let fh = frame_h as usize;
    let img_w = image.width as usize;
    let img_h = image.height as usize;
    let stride = image.stride;
    if img_w == 0 || img_h == 0 || stride < img_w * 4 {
        return;
    }
    if image.pixels.len() < stride.saturating_mul(img_h) {
        return;
    }
    let dst_w = geometry.width.saturating_mul(output_scale) as usize;
    let dst_h = geometry.height.saturating_mul(output_scale) as usize;
    if dst_w == 0 || dst_h == 0 {
        return;
    }
    // Precompute the source column for every destination column using
    // 16.16 fixed-point stepping (geometry source is 24.8 fixed point).
    let src_x_start = geometry.src_x * 256;
    let src_step_x = (geometry.src_w * 256) / dst_w as i64;
    let src_y_start = geometry.src_y * 256;
    let src_step_y = (geometry.src_h * 256) / dst_h as i64;
    let direct = src_x_start == 0
        && src_y_start == 0
        && geometry.src_w == img_w as i64 * 256
        && geometry.src_h == img_h as i64 * 256
        && dst_w == img_w
        && dst_h == img_h;
    if direct {
        for y in 0..img_h {
            let dst_y = origin_y as i64 + y as i64;
            if dst_y < 0 || dst_y >= fh as i64 {
                continue;
            }
            let row = &image.pixels[y * stride..y * stride + img_w * 4];
            for x in 0..img_w {
                let dst_x = origin_x as i64 + x as i64;
                if dst_x < 0 || dst_x >= fw as i64 {
                    continue;
                }
                let dst_offset = (dst_y as usize * fw + dst_x as usize) * 4;
                blend_pixel(
                    &mut framebuffer[dst_offset..dst_offset + 4],
                    &row[x * 4..x * 4 + 4],
                    image.format,
                );
            }
        }
        return;
    }
    let mut columns = Vec::with_capacity(dst_w);
    let mut acc = src_x_start;
    for _ in 0..dst_w {
        columns.push(((acc >> 16).clamp(0, img_w as i64 - 1) as usize) * 4);
        acc += src_step_x;
    }
    let mut acc_y = src_y_start;
    for y in 0..dst_h {
        let src_y = (acc_y >> 16).clamp(0, img_h as i64 - 1) as usize;
        acc_y += src_step_y;
        let dst_y = origin_y as i64 + y as i64;
        if dst_y < 0 || dst_y >= fh as i64 {
            continue;
        }
        let row = &image.pixels[src_y * stride..src_y * stride + img_w * 4];
        for (x, &src_x) in columns.iter().enumerate() {
            let dst_x = origin_x as i64 + x as i64;
            if dst_x < 0 || dst_x >= fw as i64 {
                continue;
            }
            let dst_offset = (dst_y as usize * fw + dst_x as usize) * 4;
            blend_pixel(
                &mut framebuffer[dst_offset..dst_offset + 4],
                &row[src_x..src_x + 4],
                image.format,
            );
        }
    }
}

fn blend_pixel(dst: &mut [u8], src: &[u8], format: u32) {
    // wl_shm little-endian memory layout is B, G, R, A.
    let b = src[0] as u32;
    let g = src[1] as u32;
    let r = src[2] as u32;
    let a = if format == shm::FORMAT_XRGB8888 {
        255
    } else {
        src[3] as u32
    };
    if a == 255 {
        dst[0] = r as u8;
        dst[1] = g as u8;
        dst[2] = b as u8;
        dst[3] = 255;
    } else if a != 0 {
        let inv = 255 - a;
        dst[0] = (r + (dst[0] as u32 * inv) / 255).min(255) as u8;
        dst[1] = (g + (dst[1] as u32 * inv) / 255).min(255) as u8;
        dst[2] = (b + (dst[2] as u32 * inv) / 255).min(255) as u8;
        dst[3] = (a + (dst[3] as u32 * inv) / 255).min(255) as u8;
    }
}
