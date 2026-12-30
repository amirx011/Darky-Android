use super::*;



pub(super) struct Offscreen {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) view: TextureView,
    pub(super) composite_bind_group: BindGroup,
}



pub(super) struct GpuImage {
    pub(super) _texture: Texture,
    pub(super) bind_group: BindGroup,
    pub(super) generation: u64,
    pub(super) bytes: usize,
    pub(super) last_used: u64,
}



pub(super) struct DisplaySurface {
    pub(super) _texture: Texture,
    pub(super) bind_group: BindGroup,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) source_id: u64,
    pub(super) generation: u64,
}

/// How [`Renderer::update_display_surface`] should update the display texture
/// for an incoming frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DisplayUploadPlan {
    /// No surface or different dimensions: allocate a fresh texture.
    Recreate,
    /// Same source and generation: nothing changed.
    Skip,
    /// Same size but a different source: upload the whole frame.
    Full,
    /// Same source with a newer generation: upload only damaged regions.
    Damage,
}

pub(super) fn display_upload_plan(
    existing: Option<(u32, u32, u64, u64)>,
    width: u32,
    height: u32,
    source_id: u64,
    generation: u64,
) -> DisplayUploadPlan {
    let Some((old_w, old_h, old_source, old_generation)) = existing else {
        return DisplayUploadPlan::Recreate;
    };
    if old_w != width || old_h != height {
        return DisplayUploadPlan::Recreate;
    }
    if old_source != source_id {
        return DisplayUploadPlan::Full;
    }
    if old_generation == generation {
        DisplayUploadPlan::Skip
    } else {
        DisplayUploadPlan::Damage
    }
}



/// Reserved scene image id that resolves to the embedded Wayland display's
/// GPU texture instead of the Kitty image map.
pub const DISPLAY_IMAGE_ID: u64 = u64::MAX - 1;



/// Upper bound for cached Kitty GPU textures across all tabs. Inactive tab
/// textures stay resident until this budget is exceeded, then the least
/// recently used ones are evicted.
pub(super) const MAX_IMAGE_CACHE_BYTES: usize = 96 * 1024 * 1024;



/// Byte range of a damaged sub-rectangle within a tightly packed RGBA frame.
pub(super) fn display_region_range(
    frame_width: u32,
    frame_height: u32,
    rect: DamageRect,
) -> Option<(usize, usize)> {
    if rect.is_empty() || frame_width == 0 || frame_height == 0 {
        return None;
    }
    if rect.right() > frame_width || rect.bottom() > frame_height {
        return None;
    }
    let stride = (frame_width as usize).checked_mul(4)?;
    let x = rect.x as usize;
    let y = rect.y as usize;
    let w = rect.width as usize;
    let h = rect.height as usize;
    let start = y.checked_mul(stride)?.checked_add(x.checked_mul(4)?)?;
    let last_row = start.checked_add((h - 1).checked_mul(stride)?)?;
    let end = last_row.checked_add(w.checked_mul(4)?)?;
    Some((start, end))
}



/// Upload one damaged region into the existing display texture using the
/// full-frame row stride, so only the damaged rows are transferred.
pub(super) fn write_display_region(
    queue: &Queue,
    texture: &Texture,
    rgba: &[u8],
    frame_width: u32,
    frame_height: u32,
    rect: DamageRect,
) -> bool {
    let Some((start, end)) = display_region_range(frame_width, frame_height, rect) else {
        return false;
    };
    let Some(slice) = rgba.get(start..end) else {
        return false;
    };
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: rect.x,
                y: rect.y,
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        slice,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(frame_width * 4),
            rows_per_image: Some(frame_height),
        },
        Extent3d {
            width: rect.width,
            height: rect.height,
            depth_or_array_layers: 1,
        },
    );
    true
}

impl Renderer {
    pub(super) fn ensure_offscreen(&mut self, device: &Device, width: u32, height: u32) {
        let limit = device.limits().max_texture_dimension_2d.max(1);
        let width = width.clamp(1, limit);
        let height = height.clamp(1, limit);
        if let Some(off) = &self.offscreen {
            if off.width == width && off.height == height {
                return;
            }
        }
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("darky offscreen"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: self.scene_format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("darky composite bind group"),
            layout: &self.composite_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        self.offscreen = Some(Offscreen {
            width,
            height,
            view,
            composite_bind_group: bind_group,
        });
    }

    /// Upload the embedded Wayland display framebuffer, reusing the existing
    /// GPU texture and issuing partial `queue.write_texture` updates only for
    /// damaged regions. Returns `true` when the surface is usable for drawing.
    pub fn update_display_surface(
        &mut self,
        device: &Device,
        queue: &Queue,
        source_id: u64,
        frame: &DisplayFrame,
    ) -> bool {
        let width = frame.width;
        let height = frame.height;
        if width == 0 || height == 0 {
            return false;
        }
        let max_dim = device.limits().max_texture_dimension_2d.max(1);
        if width > max_dim || height > max_dim {
            return false;
        }
        let Some(expected) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
        else {
            return false;
        };
        if frame.rgba.len() != expected {
            return false;
        }
        let plan = display_upload_plan(
            self.display_surface
                .as_ref()
                .map(|s| (s.width, s.height, s.source_id, s.generation)),
            width,
            height,
            source_id,
            frame.generation,
        );
        if plan == DisplayUploadPlan::Skip {
            return true;
        }
        if plan == DisplayUploadPlan::Recreate {
            let texture = device.create_texture(&TextureDescriptor {
                label: Some("darky display surface"),
                size: Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8UnormSrgb,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &frame.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            let view = texture.create_view(&TextureViewDescriptor::default());
            let bind_group = device.create_bind_group(&BindGroupDescriptor {
                label: Some("darky display surface bind group"),
                layout: &self.image_layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(&view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            self.display_surface = Some(DisplaySurface {
                _texture: texture,
                bind_group,
                width,
                height,
                source_id,
                generation: frame.generation,
            });
            return true;
        }
        let surface = self.display_surface.as_ref().expect("surface present");
        let texture = &surface._texture;
        let mut wrote = false;
        if plan == DisplayUploadPlan::Full || frame.damage.is_empty() {
            wrote = write_display_region(
                queue,
                texture,
                &frame.rgba,
                width,
                height,
                DamageRect::full(width, height),
            );
        } else {
            for rect in &frame.damage {
                if let Some(clipped) = rect.clip(width, height) {
                    wrote |= write_display_region(
                        queue,
                        texture,
                        &frame.rgba,
                        width,
                        height,
                        clipped,
                    );
                }
            }
        }
        if !wrote {
            // Empty or fully clipped damage still represents a new generation;
            // upload the full frame so the texture can never go stale.
            write_display_region(
                queue,
                texture,
                &frame.rgba,
                width,
                height,
                DamageRect::full(width, height),
            );
        }
        if let Some(surface) = self.display_surface.as_mut() {
            surface.source_id = source_id;
            surface.generation = frame.generation;
        }
        true
    }

    /// Forget the display texture when the display stops or leaves the tabs.
    pub fn clear_display_surface(&mut self) {
        self.display_surface = None;
    }

    pub fn has_display_surface(&self) -> bool {
        self.display_surface.is_some()
    }

    pub(super) fn image_bind_group(&self, id: u64) -> Option<&BindGroup> {
        if id == DISPLAY_IMAGE_ID {
            self.display_surface
                .as_ref()
                .map(|surface| &surface.bind_group)
        } else {
            self.images.get(&id).map(|image| &image.bind_group)
        }
    }

    pub(super) fn has_image(&self, id: u64) -> bool {
        if id == DISPLAY_IMAGE_ID {
            self.display_surface.is_some()
        } else {
            self.images.contains_key(&id)
        }
    }

    pub fn upload_images(&mut self, device: &Device, queue: &Queue, images: &[(u64, &Image)]) {
        let max_dim = device.limits().max_texture_dimension_2d.max(1);
        self.image_tick = self.image_tick.wrapping_add(1);
        let tick = self.image_tick;
        for (id, image) in images {
            if *id == DISPLAY_IMAGE_ID {
                continue;
            }
            let needs_upload = match self.images.get_mut(id) {
                Some(existing) if existing.generation == image.generation => {
                    existing.last_used = tick;
                    false
                }
                _ => true,
            };
            if !needs_upload || image.width == 0 || image.height == 0 {
                continue;
            }
            if image.width > max_dim || image.height > max_dim {
                continue;
            }
            let expected_len = (image.width as usize)
                .checked_mul(image.height as usize)
                .and_then(|p| p.checked_mul(4));
            if expected_len != Some(image.pixels.len()) {
                continue;
            }
            let texture = device.create_texture(&TextureDescriptor {
                label: Some("darky kitty image"),
                size: Extent3d {
                    width: image.width,
                    height: image.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8UnormSrgb,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &image.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(image.width * 4),
                    rows_per_image: Some(image.height),
                },
                Extent3d {
                    width: image.width,
                    height: image.height,
                    depth_or_array_layers: 1,
                },
            );
            let view = texture.create_view(&TextureViewDescriptor::default());
            let bind_group = device.create_bind_group(&BindGroupDescriptor {
                label: Some("darky image bind group"),
                layout: &self.image_layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(&view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            self.images.insert(
                *id,
                GpuImage {
                    _texture: texture,
                    bind_group,
                    generation: image.generation,
                    bytes: image.pixels.len(),
                    last_used: tick,
                },
            );
        }
        let mut total: usize = self.images.values().map(|img| img.bytes).sum();
        if total > MAX_IMAGE_CACHE_BYTES {
            let mut inactive: Vec<(u64, u64)> = self
                .images
                .iter()
                .filter(|(id, _)| !images.iter().any(|(other, _)| other == *id))
                .map(|(id, img)| (*id, img.last_used))
                .collect();
            inactive.sort_by_key(|(_, used)| *used);
            for (id, _) in inactive {
                if total <= MAX_IMAGE_CACHE_BYTES {
                    break;
                }
                if let Some(old) = self.images.remove(&id) {
                    total = total.saturating_sub(old.bytes);
                }
            }
        }
    }

    pub fn needs_redraw_on_image_change(&self, images: &[(u64, &Image)]) -> bool {
        images.iter().any(|(id, image)| {
            if *id == DISPLAY_IMAGE_ID {
                return false;
            }
            match self.images.get(id) {
                Some(existing) => existing.generation != image.generation,
                None => true,
            }
        })
    }
}
