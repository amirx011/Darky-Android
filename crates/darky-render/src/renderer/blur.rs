use super::*;



pub(super) struct GpuBackground {
    pub(super) _texture: Texture,
    pub(super) bind_group: BindGroup,
    pub(super) generation: u64,
    pub(super) width: u32,
    pub(super) height: u32,
}



pub(super) struct BlurTarget {
    pub(super) _texture: Texture,
    pub(super) view: TextureView,
    pub(super) bind_group: BindGroup,
}



pub(super) struct BlurChain {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) levels: Vec<BlurTarget>,
    /// Background generation and level count that produced the cached result
    /// in `levels[0]`.
    pub(super) rendered: Option<(u64, usize)>,
}



/// Maximum number of dual-Kawase downsample/upsample pairs. Six pairs give a
/// wide, smooth blur while staying cheap on mobile GPUs.
pub(super) const MAX_KAWASE_LEVELS: usize = 6;



pub(super) fn max_kawase_levels(width: u32, height: u32) -> usize {
    let mut levels = 0;
    let mut w = width.max(1);
    let mut h = height.max(1);
    while levels < MAX_KAWASE_LEVELS && (w > 1 || h > 1) {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        levels += 1;
    }
    levels
}



/// Map the normalized blur strength (0..=1) to an effective Kawase level count.
pub(super) fn kawase_levels(blur: f32, width: u32, height: u32) -> usize {
    if !blur.is_finite() || blur <= 0.0 {
        return 0;
    }
    let desired = ((blur.clamp(0.0, 1.0) * MAX_KAWASE_LEVELS as f32).round() as usize).max(1);
    desired.min(max_kawase_levels(width, height))
}



pub(super) fn blur_level_size(width: u32, height: u32, level: usize) -> (u32, u32) {
    let shift = (level + 1) as u32;
    ((width >> shift).max(1), (height >> shift).max(1))
}

/// Size of a blur level clamped to the device's maximum texture dimension so
/// oversized windows never request a level-0 texture the GPU cannot create.
pub(super) fn clamped_blur_level_size(
    width: u32,
    height: u32,
    level: usize,
    max_dim: u32,
) -> (u32, u32) {
    let limit = max_dim.max(1);
    let (w, h) = blur_level_size(width, height, level);
    (w.clamp(1, limit), h.clamp(1, limit))
}



impl Renderer {
    /// Upload a decoded RGBA background image. The caller owns decoding and
    /// passes a monotonically increasing `generation` so unchanged images are
    /// not re-uploaded every frame.
    pub fn upload_background(
        &mut self,
        device: &Device,
        queue: &Queue,
        generation: u64,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> bool {
        if let Some(existing) = &self.background {
            if existing.generation == generation
                && existing.width == width
                && existing.height == height
            {
                return true;
            }
        }
        let max_dim = device.limits().max_texture_dimension_2d.max(1);
        if width == 0 || height == 0 || width > max_dim || height > max_dim {
            return false;
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|v| v.checked_mul(4));
        if expected != Some(pixels.len()) {
            return false;
        }
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("darky background image"),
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
            pixels,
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
            label: Some("darky background bind group"),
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
        self.background = Some(GpuBackground {
            _texture: texture,
            bind_group,
            generation,
            width,
            height,
        });
        true
    }

    pub fn clear_background(&mut self) {
        self.background = None;
        self.blur_chain = None;
    }

    pub fn background_generation(&self) -> Option<u64> {
        self.background.as_ref().map(|bg| bg.generation)
    }

    pub(super) fn ensure_blur_chain(&mut self, device: &Device, width: u32, height: u32) {
        let max_levels = max_kawase_levels(width, height);
        if max_levels == 0 {
            self.blur_chain = None;
            return;
        }
        if let Some(chain) = &self.blur_chain {
            if chain.width == width && chain.height == height && chain.levels.len() == max_levels {
                return;
            }
        }
        let max_dim = device.limits().max_texture_dimension_2d.max(1);
        let mut levels = Vec::with_capacity(max_levels);
        for level in 0..max_levels {
            let (lw, lh) = clamped_blur_level_size(width, height, level, max_dim);
            let texture = device.create_texture(&TextureDescriptor {
                label: Some("darky blur target"),
                size: Extent3d {
                    width: lw,
                    height: lh,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: OFFSCREEN_FORMAT,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let view = texture.create_view(&TextureViewDescriptor::default());
            let bind_group = device.create_bind_group(&BindGroupDescriptor {
                label: Some("darky blur source bind group"),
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
            levels.push(BlurTarget {
                _texture: texture,
                view,
                bind_group,
            });
        }
        self.blur_chain = Some(BlurChain {
            width,
            height,
            levels,
            rendered: None,
        });
    }
}
