use super::*;
use super::text_cache::*;



/// A vertex buffer kept alive across frames and resized only when a frame
/// needs more room, so steady-state rendering performs no allocations.
pub(super) struct GrowBuffer {
    pub(super) buffer: wgpu::Buffer,
    pub(super) capacity: u64,
    pub(super) len: u64,
    pub(super) label: &'static str,
    pub(super) usage: BufferUsages,
}



impl GrowBuffer {
    pub(super) fn new(device: &Device, label: &'static str, usage: BufferUsages) -> Self {
        let capacity = 4096;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: capacity,
            usage: usage | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            capacity,
            len: 0,
            label,
            usage,
        }
    }

    pub(super) fn write(&mut self, device: &Device, queue: &Queue, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let needed = bytes.len() as u64;
        if needed > self.capacity {
            let mut capacity = self.capacity.max(4096);
            while capacity < needed {
                capacity = capacity.saturating_mul(2);
            }
            self.capacity = capacity;
            self.buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: capacity,
                usage: self.usage | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.buffer, 0, bytes);
        self.len = needed;
    }

    pub(super) fn slice(&self) -> wgpu::BufferSlice<'_> {
        self.buffer.slice(..self.len)
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct QuadInstance {
    pub(super) pos: [f32; 2],
    pub(super) size: [f32; 2],
    pub(super) color: [f32; 4],
    pub(super) params: [f32; 4],
    pub(super) border_color: [f32; 4],
    pub(super) clip: [f32; 4],
    pub(super) pattern: [f32; 4],
}



#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct ImageInstance {
    pub(super) pos: [f32; 2],
    pub(super) size: [f32; 2],
    pub(super) uv: [f32; 4],
    pub(super) alpha: f32,
    pub(super) _pad: [f32; 3],
    pub(super) clip: [f32; 4],
}



/// Convert an sRGB channel (0..=1) to linear light. The offscreen target and
/// the surface are both sRGB textures, so shader inputs must be linear.
pub(super) fn linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}



pub(super) fn linear_color(color: [f32; 4]) -> [f32; 4] {
    [
        linear(color[0]),
        linear(color[1]),
        linear(color[2]),
        color[3].clamp(0.0, 1.0),
    ]
}



pub(super) fn quad_instance(quad: Quad) -> Option<QuadInstance> {
    if !(quad.w.is_finite() && quad.w > 0.0) || !(quad.h.is_finite() && quad.h > 0.0) {
        return None;
    }
    // Axis-aligned rectangles snap to whole pixels so neighbours never leave seams.
    let snapped = quad.rotation == 0.0 && quad.radius <= 0.0 && quad.border <= 0.0;
    let (x, y, w, h) = if snapped {
        let x0 = quad.x.round();
        let y0 = quad.y.round();
        let x1 = (quad.x + quad.w).round().max(x0 + 1.0);
        let y1 = (quad.y + quad.h).round().max(y0 + 1.0);
        (x0, y0, x1 - x0, y1 - y0)
    } else {
        (quad.x, quad.y, quad.w, quad.h)
    };
    Some(QuadInstance {
        pos: [x, y],
        size: [w, h],
        color: linear_color(quad.color),
        params: [
            quad.radius,
            quad.border,
            quad.rotation,
            quad.procedural as u32 as f32,
        ],
        border_color: linear_color(quad.border_color),
        clip: quad.clip,
        pattern: quad.pattern,
    })
}



/// Snap a physical-pixel text metric so hinting and glyph positions stay on
/// the pixel grid instead of blurring across fractional coordinates.
pub(super) fn snap_px(value: f32) -> f32 {
    if value.is_finite() {
        value.round().max(1.0)
    } else {
        1.0
    }
}



pub(super) fn snap_coord(value: f32) -> f32 {
    if value.is_finite() {
        value.round()
    } else {
        0.0
    }
}



pub(super) fn globals_uniform(width: u32, height: u32, radius: f32, encode_srgb: bool) -> [f32; 4] {
    [
        width as f32,
        height as f32,
        radius,
        if encode_srgb { 1.0 } else { 0.0 },
    ]
}



impl Renderer {
    pub fn new(device: &Device, queue: &Queue, surface_format: TextureFormat) -> Self {
        Self::new_with_font_wake(device, queue, surface_format, None)
    }

    /// Like [`Self::new`], invoking `on_fonts_ready` once background Android
    /// system fallback fonts finish loading so the event loop can wake up
    /// without periodic polling.
    pub fn new_with_font_wake(
        device: &Device,
        queue: &Queue,
        surface_format: TextureFormat,
        on_fonts_ready: Option<Box<dyn FnOnce() + Send>>,
    ) -> Self {
        #[cfg(not(target_os = "android"))]
        let _ = on_fonts_ready;
        let scene_format = scene_target_format(surface_format);
        let globals_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("darky globals"),
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let globals_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("darky globals layout"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX_FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let globals_bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("darky globals bind group"),
            layout: &globals_layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: globals_buffer.as_entire_binding(),
            }],
        });

        let texture_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("darky texture layout"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let quad_pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("darky quad pipeline layout"),
            bind_group_layouts: &[Some(&globals_layout)],
            immediate_size: 0,
        });
        let image_pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("darky image pipeline layout"),
            bind_group_layouts: &[Some(&globals_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let composite_pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("darky composite pipeline layout"),
            bind_group_layouts: &[Some(&globals_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let kawase_pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("darky kawase pipeline layout"),
            bind_group_layouts: &[Some(&globals_layout), Some(&texture_layout)],
            immediate_size: 0,
        });

        let quad_shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("darky quad shader"),
            source: ShaderSource::Wgsl(QUAD_WGSL.into()),
        });
        let image_shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("darky image shader"),
            source: ShaderSource::Wgsl(IMAGE_WGSL.into()),
        });
        let composite_shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("darky composite shader"),
            source: ShaderSource::Wgsl(COMPOSITE_WGSL.into()),
        });
        let background_shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("darky background shader"),
            source: ShaderSource::Wgsl(BACKGROUND_WGSL.into()),
        });
        let kawase_shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("darky kawase shader"),
            source: ShaderSource::Wgsl(KAWASE_WGSL.into()),
        });

        let premultiplied = BlendState {
            color: BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };

        let quad_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("darky quad pipeline"),
            layout: Some(&quad_pipeline_layout),
            vertex: VertexState {
                module: &quad_shader,
                entry_point: Some("vs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[Some(VertexBufferLayout {
                    array_stride: std::mem::size_of::<QuadInstance>() as u64,
                    step_mode: VertexStepMode::Instance,
                    attributes: &[
                        VertexAttribute {
                            format: VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        VertexAttribute {
                            format: VertexFormat::Float32x2,
                            offset: 8,
                            shader_location: 1,
                        },
                        VertexAttribute {
                            format: VertexFormat::Float32x4,
                            offset: 16,
                            shader_location: 2,
                        },
                        VertexAttribute {
                            format: VertexFormat::Float32x4,
                            offset: 32,
                            shader_location: 3,
                        },
                        VertexAttribute {
                            format: VertexFormat::Float32x4,
                            offset: 48,
                            shader_location: 4,
                        },
                        VertexAttribute {
                            format: VertexFormat::Float32x4,
                            offset: 64,
                            shader_location: 5,
                        },
                        VertexAttribute {
                            format: VertexFormat::Float32x4,
                            offset: 80,
                            shader_location: 6,
                        },
                    ],
                })],
            },
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: MultisampleState::default(),
            fragment: Some(FragmentState {
                module: &quad_shader,
                entry_point: Some("fs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState {
                    format: scene_format,
                    blend: Some(premultiplied),
                    write_mask: ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let image_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("darky image pipeline"),
            layout: Some(&image_pipeline_layout),
            vertex: VertexState {
                module: &image_shader,
                entry_point: Some("vs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[Some(VertexBufferLayout {
                    array_stride: std::mem::size_of::<ImageInstance>() as u64,
                    step_mode: VertexStepMode::Instance,
                    attributes: &[
                        VertexAttribute {
                            format: VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        VertexAttribute {
                            format: VertexFormat::Float32x2,
                            offset: 8,
                            shader_location: 1,
                        },
                        VertexAttribute {
                            format: VertexFormat::Float32x4,
                            offset: 16,
                            shader_location: 2,
                        },
                        VertexAttribute {
                            format: VertexFormat::Float32,
                            offset: 32,
                            shader_location: 3,
                        },
                        VertexAttribute {
                            format: VertexFormat::Float32x4,
                            offset: 48,
                            shader_location: 4,
                        },
                    ],
                })],
            },
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: MultisampleState::default(),
            fragment: Some(FragmentState {
                module: &image_shader,
                entry_point: Some("fs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState {
                    format: scene_format,
                    blend: Some(premultiplied),
                    write_mask: ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let composite_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("darky composite pipeline"),
            layout: Some(&composite_pipeline_layout),
            vertex: VertexState {
                module: &composite_shader,
                entry_point: Some("vs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: MultisampleState::default(),
            fragment: Some(FragmentState {
                module: &composite_shader,
                entry_point: Some("fs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState {
                    format: surface_format,
                    blend: Some(premultiplied),
                    write_mask: ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let background_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("darky background pipeline"),
            layout: Some(&image_pipeline_layout),
            vertex: VertexState {
                module: &background_shader,
                entry_point: Some("vs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: MultisampleState::default(),
            fragment: Some(FragmentState {
                module: &background_shader,
                entry_point: Some("fs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState {
                    format: scene_format,
                    blend: Some(premultiplied),
                    write_mask: ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let kawase_down_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("darky kawase down pipeline"),
            layout: Some(&kawase_pipeline_layout),
            vertex: VertexState {
                module: &kawase_shader,
                entry_point: Some("vs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: MultisampleState::default(),
            fragment: Some(FragmentState {
                module: &kawase_shader,
                entry_point: Some("fs_down"),
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let kawase_down_cover_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("darky kawase down cover pipeline"),
            layout: Some(&kawase_pipeline_layout),
            vertex: VertexState {
                module: &kawase_shader,
                entry_point: Some("vs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: MultisampleState::default(),
            fragment: Some(FragmentState {
                module: &kawase_shader,
                entry_point: Some("fs_down_cover"),
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let kawase_up_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("darky kawase up pipeline"),
            layout: Some(&kawase_pipeline_layout),
            vertex: VertexState {
                module: &kawase_shader,
                entry_point: Some("vs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: MultisampleState::default(),
            fragment: Some(FragmentState {
                module: &kawase_shader,
                entry_point: Some("fs_up"),
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState {
                    format: OFFSCREEN_FORMAT,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("darky sampler"),
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            address_mode_w: AddressMode::ClampToEdge,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let font_system = create_font_system();
        let ui_family = pick_installed_ui_font(&font_system);
        let swash_cache = SwashCache::new();
        let cache = Cache::new(device);
        let viewport = Viewport::new(device, &cache);
        let mut atlas = TextAtlas::new(device, queue, &cache, scene_format);
        let text_renderer =
            TextRenderer::new(&mut atlas, device, MultisampleState::default(), None);
        let ui_text_renderer =
            TextRenderer::new(&mut atlas, device, MultisampleState::default(), None);
        let overlay_text_renderer =
            TextRenderer::new(&mut atlas, device, MultisampleState::default(), None);

        Self {
            surface_is_srgb: surface_format.has_srgb_suffix(),
            surface_format,
            scene_format,
            globals_buffer,
            globals_bind_group,
            quad_layout: globals_layout.clone(),
            image_layout: texture_layout.clone(),
            composite_layout: texture_layout,
            quad_pipeline,
            image_pipeline,
            composite_pipeline,
            background_pipeline,
            kawase_down_pipeline,
            kawase_down_cover_pipeline,
            kawase_up_pipeline,
            sampler,
            font_system,
            swash_cache,
            _cache: cache,
            viewport,
            atlas,
            text_renderer,
            ui_text_renderer,
            overlay_text_renderer,
            offscreen: None,
            images: HashMap::new(),
            display_surface: None,
            image_tick: 0,
            background: None,
            blur_chain: None,
            mono_family: "JetBrains Mono".to_string(),
            ui_family,
            installed_cache: HashMap::new(),
            font_db_generation: 0,
            quad_buffer: GrowBuffer::new(device, "darky quad instances", BufferUsages::VERTEX),
            ui_quad_buffer: GrowBuffer::new(
                device,
                "darky ui quad instances",
                BufferUsages::VERTEX,
            ),
            overlay_buffer: GrowBuffer::new(
                device,
                "darky overlay instances",
                BufferUsages::VERTEX,
            ),
            image_buffer: GrowBuffer::new(device, "darky image instances", BufferUsages::VERTEX),
            below_image_buffer: GrowBuffer::new(
                device,
                "darky background image instances",
                BufferUsages::VERTEX,
            ),
            quad_instances: Vec::new(),
            ui_quad_instances: Vec::new(),
            overlay_instances: Vec::new(),
            image_instances: Vec::new(),
            image_owners: Vec::new(),
            below_instances: Vec::new(),
            below_owners: Vec::new(),
            shaped: HashMap::new(),
            frame: 0,
            viewport_size: (0, 0),
            #[cfg(target_os = "android")]
            pending_system_fonts: spawn_system_font_loader(on_fonts_ready),
        }
    }
}
