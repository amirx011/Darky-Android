//! wgpu + glyphon renderer: renders the terminal and UI directly to opaque
//! sRGB swapchains, or into an offscreen texture that is composited to
//! transparent/other-format windows with optional opacity/rounded corners.
//! Terminal text is drawn from a GPU glyph atlas, never a browser.

use crate::scene::{FontFamily, Quad, Scene, ShapeTag, TextItem};
use crate::shaders::{BACKGROUND_WGSL, COMPOSITE_WGSL, IMAGE_WGSL, KAWASE_WGSL, QUAD_WGSL};
use darky_display::{DamageRect, DisplayFrame};
use darky_term::Image;
use glyphon::{
    cosmic_text::Hinting, Attrs, Buffer, Cache, Color, Family, FontSystem, Metrics, PrepareError,
    Resolution, Shaping, Style, SwashCache, TextArea, TextAtlas, TextBounds, TextRenderer,
    Viewport, Weight, Wrap,
};
use std::collections::HashMap;
use wgpu::{
    AddressMode, BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout,
    BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingResource, BindingType, BlendComponent,
    BlendState, BufferBindingType, BufferUsages, ColorTargetState, ColorWrites,
    CommandEncoderDescriptor, CompositeAlphaMode, Device, Extent3d, FilterMode, FragmentState,
    LoadOp, MultisampleState, Operations, PipelineCompilationOptions, PipelineLayoutDescriptor,
    PrimitiveState, PrimitiveTopology, Queue, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipeline, RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor,
    ShaderModuleDescriptor, ShaderSource, ShaderStages, StoreOp, SurfaceColorSpace,
    SurfaceConfiguration, Texture, TextureDescriptor, TextureDimension, TextureFormat,
    TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor, TextureViewDimension,
    VertexAttribute, VertexBufferLayout, VertexFormat, VertexState, VertexStepMode,
};




pub const OFFSCREEN_FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;



pub struct Renderer {
    globals_buffer: wgpu::Buffer,
    globals_bind_group: BindGroup,
    quad_layout: BindGroupLayout,
    image_layout: BindGroupLayout,
    composite_layout: BindGroupLayout,
    quad_pipeline: RenderPipeline,
    image_pipeline: RenderPipeline,
    composite_pipeline: RenderPipeline,
    background_pipeline: RenderPipeline,
    kawase_down_pipeline: RenderPipeline,
    kawase_down_cover_pipeline: RenderPipeline,
    kawase_up_pipeline: RenderPipeline,
    sampler: Sampler,

    surface_is_srgb: bool,
    surface_format: TextureFormat,
    /// Target format for scene (quad/image/text) pipelines. Equal to the
    /// swapchain format when it supports direct rendering, otherwise the
    /// offscreen format used before compositing.
    scene_format: TextureFormat,

    // glyphon
    font_system: FontSystem,
    swash_cache: SwashCache,
    _cache: Cache,
    viewport: Viewport,
    atlas: TextAtlas,
    text_renderer: TextRenderer,
    ui_text_renderer: TextRenderer,
    overlay_text_renderer: TextRenderer,

    offscreen: Option<Offscreen>,
    images: HashMap<u64, GpuImage>,
    /// Dense GPU texture backing the embedded local Wayland display.
    display_surface: Option<DisplaySurface>,
    image_tick: u64,
    background: Option<GpuBackground>,
    blur_chain: Option<BlurChain>,
    pub mono_family: String,
    pub ui_family: String,
    installed_cache: HashMap<String, bool>,
    /// Incremented whenever the font database is replaced (e.g. Android
    /// system fonts arrive after startup) so shaping keys are invalidated.
    font_db_generation: u64,

    // Per-frame GPU instance buffers are reused and grown in place.
    quad_buffer: GrowBuffer,
    ui_quad_buffer: GrowBuffer,
    overlay_buffer: GrowBuffer,
    image_buffer: GrowBuffer,
    below_image_buffer: GrowBuffer,
    // Per-frame CPU instance scratch vectors, cleared and reused every frame.
    quad_instances: Vec<QuadInstance>,
    ui_quad_instances: Vec<QuadInstance>,
    overlay_instances: Vec<QuadInstance>,
    image_instances: Vec<ImageInstance>,
    image_owners: Vec<u64>,
    below_instances: Vec<ImageInstance>,
    below_owners: Vec<u64>,
    // Shaped text buffers keyed by their content so unchanged rows never get
    // re-shaped. Position and clipping are applied per frame in `TextArea`.
    shaped: HashMap<ShapeCacheKey, Vec<ShapedEntry>>,
    frame: u64,
    viewport_size: (u32, u32),
    #[cfg(target_os = "android")]
    pending_system_fonts: Option<std::sync::mpsc::Receiver<usize>>,
}



/// Whether a swapchain format is an 8-bit sRGB target that can receive the
/// scene pass directly (hardware performs linear -> sRGB on write, and BGRA
/// vs RGBA is handled by the target format). Non-sRGB targets still use the
/// offscreen + composite path so the composite shader can encode sRGB.
pub(super) fn is_direct_format(format: TextureFormat) -> bool {
    matches!(
        format,
        TextureFormat::Rgba8UnormSrgb | TextureFormat::Bgra8UnormSrgb
    )
}



pub(super) fn can_render_direct(transparent: bool, format: TextureFormat) -> bool {
    !transparent && is_direct_format(format)
}



/// Scene pipelines, the text atlas and the offscreen texture all share this
/// format. For a direct-capable surface (`Rgba8UnormSrgb` or
/// `Bgra8UnormSrgb`) it stays the surface format: opaque frames render
/// straight into the swapchain, while transparent frames render into an
/// offscreen texture of the same format so sampling and compositing back to
/// the sRGB surface keep a single colour-space conversion. Non-sRGB surfaces
/// use the sRGB offscreen target and let the composite shader encode once.
pub(super) fn scene_target_format(surface_format: TextureFormat) -> TextureFormat {
    if is_direct_format(surface_format) {
        surface_format
    } else {
        OFFSCREEN_FORMAT
    }
}



/// Choose the surface alpha mode. Android has no translucent compositor
/// guarantee and a translucent surface hurts full-screen presentation, so
/// prefer opaque whenever the backend offers it.
pub(super) fn choose_alpha_mode(modes: &[CompositeAlphaMode]) -> CompositeAlphaMode {
    if cfg!(target_os = "android") {
        if modes.contains(&CompositeAlphaMode::Opaque) {
            return CompositeAlphaMode::Opaque;
        }
        return modes.first().copied().unwrap_or(CompositeAlphaMode::Opaque);
    }
    if modes.contains(&CompositeAlphaMode::PreMultiplied) {
        CompositeAlphaMode::PreMultiplied
    } else if modes.contains(&CompositeAlphaMode::Auto) {
        CompositeAlphaMode::Auto
    } else if modes.contains(&CompositeAlphaMode::Opaque) {
        CompositeAlphaMode::Opaque
    } else {
        modes
            .first()
            .copied()
            .unwrap_or(CompositeAlphaMode::PostMultiplied)
    }
}



/// Prefer `OFFSCREEN_FORMAT` so transparent desktop surfaces can reuse the
/// same offscreen format; other 8-bit sRGB swapchains (notably Android's
/// `Bgra8UnormSrgb`) also take the single-pass direct path when opaque.
pub(super) fn choose_surface_format(formats: &[TextureFormat]) -> TextureFormat {
    formats
        .iter()
        .copied()
        .find(|f| *f == OFFSCREEN_FORMAT)
        .or_else(|| formats.iter().copied().find(|f| f.has_srgb_suffix()))
        .or_else(|| formats.first().copied())
        .unwrap_or(TextureFormat::Bgra8UnormSrgb)
}



/// Pick a surface configuration compatible with a transparent window when the
/// compositor supports it.
pub fn configure_surface(
    surface: &wgpu::Surface,
    adapter: &wgpu::Adapter,
    device: &Device,
    width: u32,
    height: u32,
) -> (SurfaceConfiguration, bool) {
    let caps = surface.get_capabilities(adapter);
    let format = choose_surface_format(&caps.formats);
    let alpha_mode = choose_alpha_mode(&caps.alpha_modes);
    let transparent = matches!(
        alpha_mode,
        CompositeAlphaMode::PreMultiplied | CompositeAlphaMode::PostMultiplied
    );
    let present_mode = caps
        .present_modes
        .iter()
        .copied()
        .find(|m| *m == wgpu::PresentMode::Fifo)
        .or_else(|| caps.present_modes.first().copied())
        .unwrap_or(wgpu::PresentMode::Fifo);
    let config = SurfaceConfiguration {
        usage: TextureUsages::RENDER_ATTACHMENT,
        format,
        width: width.max(1),
        height: height.max(1),
        present_mode,
        alpha_mode,
        view_formats: vec![],
        desired_maximum_frame_latency: 2,
        color_space: SurfaceColorSpace::Auto,
    };
    surface.configure(device, &config);
    (config, transparent)
}



impl Renderer {
    /// Encode all scene layers in one render pass. Opaque targets render
    /// directly on the swapchain; transparent targets render to the offscreen
    /// texture and are composited afterwards.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_scene_pass<'a>(
        &'a self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &'a TextureView,
        label: &'static str,
        clear: wgpu::Color,
        background_bind_group: Option<&'a BindGroup>,
        quad_count: u32,
        below_count: u32,
        image_count: u32,
        ui_quad_count: u32,
        overlay_count: u32,
        term_ready: bool,
        ui_ready: bool,
        overlay_ready: bool,
        below_owners: &'a [u64],
        image_owners: &'a [u64],
    ) {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target_view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(clear),
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        if let Some(background_bind) = background_bind_group {
            pass.set_pipeline(&self.background_pipeline);
            pass.set_bind_group(0, &self.globals_bind_group, &[]);
            pass.set_bind_group(1, background_bind, &[]);
            pass.draw(0..6, 0..1);
        }
        if quad_count > 0 {
            pass.set_pipeline(&self.quad_pipeline);
            pass.set_bind_group(0, &self.globals_bind_group, &[]);
            pass.set_vertex_buffer(0, self.quad_buffer.slice());
            pass.draw(0..6, 0..quad_count);
        }
        if below_count > 0 {
            pass.set_pipeline(&self.image_pipeline);
            pass.set_bind_group(0, &self.globals_bind_group, &[]);
            pass.set_vertex_buffer(0, self.below_image_buffer.slice());
            for (index, owner) in below_owners.iter().enumerate() {
                if let Some(bind_group) = self.image_bind_group(*owner) {
                    pass.set_bind_group(1, bind_group, &[]);
                    pass.draw(0..6, index as u32..index as u32 + 1);
                }
            }
        }
        if term_ready {
            if let Err(err) = self
                .text_renderer
                .render(&self.atlas, &self.viewport, &mut pass)
            {
                eprintln!("darky: text render failed: {err:?}");
            }
        }
        if image_count > 0 {
            pass.set_pipeline(&self.image_pipeline);
            pass.set_bind_group(0, &self.globals_bind_group, &[]);
            pass.set_vertex_buffer(0, self.image_buffer.slice());
            for (index, owner) in image_owners.iter().enumerate() {
                if let Some(bind_group) = self.image_bind_group(*owner) {
                    pass.set_bind_group(1, bind_group, &[]);
                    pass.draw(0..6, index as u32..index as u32 + 1);
                }
            }
        }
        if ui_quad_count > 0 {
            pass.set_pipeline(&self.quad_pipeline);
            pass.set_bind_group(0, &self.globals_bind_group, &[]);
            pass.set_vertex_buffer(0, self.ui_quad_buffer.slice());
            pass.draw(0..6, 0..ui_quad_count);
        }
        if ui_ready {
            if let Err(err) = self
                .ui_text_renderer
                .render(&self.atlas, &self.viewport, &mut pass)
            {
                eprintln!("darky: ui text render failed: {err:?}");
            }
        }
        if overlay_count > 0 {
            pass.set_pipeline(&self.quad_pipeline);
            pass.set_bind_group(0, &self.globals_bind_group, &[]);
            pass.set_vertex_buffer(0, self.overlay_buffer.slice());
            pass.draw(0..6, 0..overlay_count);
        }
        if overlay_ready {
            if let Err(err) =
                self.overlay_text_renderer
                    .render(&self.atlas, &self.viewport, &mut pass)
            {
                eprintln!("darky: overlay text render failed: {err:?}");
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &Device,
        queue: &Queue,
        target: &TextureView,
        width: u32,
        height: u32,
        scene: &Scene,
        images: &[(u64, &Image)],
        _background: [f32; 3],
        opacity: f32,
        corner_radius: f32,
        transparent: bool,
        background_blur: f32,
    ) {
        let width = width.max(1);
        let height = height.max(1);
        let direct_target = can_render_direct(transparent, self.surface_format);
        if !direct_target {
            self.ensure_offscreen(device, width, height);
        }
        self.upload_images(device, queue, images);
        let blur_levels = if self.background.is_some() {
            kawase_levels(background_blur, width, height)
        } else {
            0
        };
        if blur_levels > 0 {
            self.ensure_blur_chain(device, width, height);
        }

        let effective_opacity = if transparent {
            opacity.clamp(0.6, 1.0)
        } else {
            1.0
        };
        let effective_radius = if transparent { corner_radius } else { 0.0 };
        // The composite shader only needs the screen size and corner radius;
        // window opacity is already carried by the alpha of every quad.
        let _ = effective_opacity;
        let globals = globals_uniform(width, height, effective_radius, !self.surface_is_srgb);
        queue.write_buffer(&self.globals_buffer, 0, bytemuck::cast_slice(&globals));

        // Derive physical pixel rects for the full screen.
        let _ = &self.quad_layout;

        // Shape only text that changed since the previous frame. The cache
        // key covers everything shaping depends on; position and clip stay
        // in the per-frame TextArea.
        self.frame = self.frame.wrapping_add(1);
        let frame = self.frame;
        self.sweep_shaped_cache(frame);
        let mono_name = self.mono_family.clone();
        let ui_name = self.ui_family.clone();
        let mono_installed = self.is_installed(&mono_name);
        let ui_installed = self.is_installed(&ui_name);
        let term_keys = shape_items(
            &mut self.font_system,
            &mut self.shaped,
            frame,
            &scene.texts,
            &mono_name,
            &ui_name,
            mono_installed,
            ui_installed,
        );
        let ui_keys = shape_items(
            &mut self.font_system,
            &mut self.shaped,
            frame,
            &scene.ui_texts,
            &mono_name,
            &ui_name,
            mono_installed,
            ui_installed,
        );
        let overlay_keys = shape_items(
            &mut self.font_system,
            &mut self.shaped,
            frame,
            &scene.overlay_texts,
            &mono_name,
            &ui_name,
            mono_installed,
            ui_installed,
        );
        if self.viewport_size != (width, height) {
            self.viewport.update(queue, Resolution { width, height });
            self.viewport_size = (width, height);
        }

        let has_term_text = !scene.texts.is_empty();
        let has_ui_text = !scene.ui_texts.is_empty();
        let has_overlay_text = !scene.overlay_texts.is_empty();
        let mut results = prepare_frame_text_layers(
            &mut self.text_renderer,
            &mut self.ui_text_renderer,
            &mut self.overlay_text_renderer,
            device,
            queue,
            &mut self.font_system,
            &mut self.atlas,
            &self.viewport,
            &mut self.swash_cache,
            &scene.texts,
            &scene.ui_texts,
            &scene.overlay_texts,
            &term_keys,
            &ui_keys,
            &overlay_keys,
            &self.shaped,
            width,
            height,
        );
        if results
            .iter()
            .any(|result| matches!(result, Err(PrepareError::AtlasFull)))
        {
            // Trim once, then re-prepare every active layer so glyphs prepared
            // for an earlier layer are not evicted mid-frame before encoding.
            self.atlas.trim();
            results = prepare_frame_text_layers(
                &mut self.text_renderer,
                &mut self.ui_text_renderer,
                &mut self.overlay_text_renderer,
                device,
                queue,
                &mut self.font_system,
                &mut self.atlas,
                &self.viewport,
                &mut self.swash_cache,
                &scene.texts,
                &scene.ui_texts,
                &scene.overlay_texts,
                &term_keys,
                &ui_keys,
                &overlay_keys,
                &self.shaped,
                width,
                height,
            );
        }
        let [term_result, ui_result, overlay_result] = results;
        let term_ready = has_term_text
            && match term_result {
                Ok(()) => true,
                Err(err) => {
                    eprintln!("darky: text prepare failed: {err:?}");
                    false
                }
            };
        let ui_ready = has_ui_text
            && match ui_result {
                Ok(()) => true,
                Err(err) => {
                    eprintln!("darky: ui text prepare failed: {err:?}");
                    false
                }
            };
        let overlay_ready = has_overlay_text
            && match overlay_result {
                Ok(()) => true,
                Err(err) => {
                    eprintln!("darky: overlay text prepare failed: {err:?}");
                    false
                }
            };

        // Reuse the persistent CPU scratch vectors and GPU buffers; only upload
        // when non-empty.
        self.quad_instances.clear();
        self.quad_instances.extend(
            scene
                .quads
                .iter()
                .copied()
                .filter_map(quad_instance),
        );
        let quad_count = self.quad_instances.len() as u32;
        if quad_count > 0 {
            self.quad_buffer
                .write(device, queue, bytemuck::cast_slice(&self.quad_instances));
        }
        self.ui_quad_instances.clear();
        self.ui_quad_instances.extend(
            scene
                .ui_quads
                .iter()
                .copied()
                .filter_map(quad_instance),
        );
        let ui_quad_count = self.ui_quad_instances.len() as u32;
        if ui_quad_count > 0 {
            self.ui_quad_buffer
                .write(device, queue, bytemuck::cast_slice(&self.ui_quad_instances));
        }
        self.overlay_instances.clear();
        self.overlay_instances.extend(
            scene
                .overlays
                .iter()
                .copied()
                .filter_map(quad_instance),
        );
        let overlay_count = self.overlay_instances.len() as u32;
        if overlay_count > 0 {
            self.overlay_buffer
                .write(device, queue, bytemuck::cast_slice(&self.overlay_instances));
        }

        // Image instances (only those whose texture exists).
        self.image_instances.clear();
        self.image_owners.clear();
        for draw in &scene.images {
            if !self.has_image(draw.image_id) {
                continue;
            }
            self.image_instances.push(ImageInstance {
                pos: [draw.x, draw.y],
                size: [draw.w, draw.h],
                uv: draw.uv,
                alpha: draw.alpha,
                _pad: [0.0; 3],
                clip: draw.clip,
            });
            self.image_owners.push(draw.image_id);
        }
        let image_count = self.image_instances.len() as u32;
        if image_count > 0 {
            self.image_buffer
                .write(device, queue, bytemuck::cast_slice(&self.image_instances));
        }

        // Negative z-index placements: uploaded to their own buffer and
        // drawn before the glyphs.
        self.below_instances.clear();
        self.below_owners.clear();
        for draw in &scene.images_below {
            if !self.has_image(draw.image_id) {
                continue;
            }
            self.below_instances.push(ImageInstance {
                pos: [draw.x, draw.y],
                size: [draw.w, draw.h],
                uv: draw.uv,
                alpha: draw.alpha,
                _pad: [0.0; 3],
                clip: draw.clip,
            });
            self.below_owners.push(draw.image_id);
        }
        let below_count = self.below_instances.len() as u32;
        if below_count > 0 {
            self.below_image_buffer
                .write(device, queue, bytemuck::cast_slice(&self.below_instances));
        }

        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("darky frame"),
        });

        let active_blur_levels = blur_levels.min(
            self.blur_chain
                .as_ref()
                .map_or(0, |chain| chain.levels.len()),
        );
        let blur_generation = self
            .background
            .as_ref()
            .map(|background| background.generation);
        let blur_cache_key = blur_generation.map(|generation| (generation, active_blur_levels));
        let needs_blur = active_blur_levels > 0
            && self
                .blur_chain
                .as_ref()
                .is_some_and(|chain| chain.rendered != blur_cache_key);
        if needs_blur {
            if let (Some(background), Some(chain)) =
                (self.background.as_ref(), self.blur_chain.as_ref())
            {
                for level in 0..active_blur_levels {
                    let source = if level == 0 {
                        &background.bind_group
                    } else {
                        &chain.levels[level - 1].bind_group
                    };
                    let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                        label: Some("darky blur down pass"),
                        color_attachments: &[Some(RenderPassColorAttachment {
                            view: &chain.levels[level].view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: Operations {
                                load: LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    if level == 0 {
                        pass.set_pipeline(&self.kawase_down_cover_pipeline);
                    } else {
                        pass.set_pipeline(&self.kawase_down_pipeline);
                    }
                    pass.set_bind_group(0, &self.globals_bind_group, &[]);
                    pass.set_bind_group(1, source, &[]);
                    pass.draw(0..6, 0..1);
                }
                for level in (1..active_blur_levels).rev() {
                    let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                        label: Some("darky blur up pass"),
                        color_attachments: &[Some(RenderPassColorAttachment {
                            view: &chain.levels[level - 1].view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: Operations {
                                load: LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_pipeline(&self.kawase_up_pipeline);
                    pass.set_bind_group(0, &self.globals_bind_group, &[]);
                    pass.set_bind_group(1, &chain.levels[level].bind_group, &[]);
                    pass.draw(0..6, 0..1);
                }
            }
            if let Some(chain) = self.blur_chain.as_mut() {
                chain.rendered = blur_cache_key;
            }
        }
        let background_bind_group = if active_blur_levels > 0 {
            self.blur_chain
                .as_ref()
                .and_then(|chain| chain.levels.first())
                .map(|level| &level.bind_group)
        } else {
            self.background
                .as_ref()
                .map(|background| &background.bind_group)
        };

        if direct_target {
            self.encode_scene_pass(
                &mut encoder,
                target,
                "darky direct pass",
                wgpu::Color::BLACK,
                background_bind_group,
                quad_count,
                below_count,
                image_count,
                ui_quad_count,
                overlay_count,
                term_ready,
                ui_ready,
                overlay_ready,
                &self.below_owners,
                &self.image_owners,
            );
        } else {
            let offscreen = self.offscreen.as_ref().expect("offscreen created");
            self.encode_scene_pass(
                &mut encoder,
                &offscreen.view,
                "darky scene pass",
                wgpu::Color::TRANSPARENT,
                background_bind_group,
                quad_count,
                below_count,
                image_count,
                ui_quad_count,
                overlay_count,
                term_ready,
                ui_ready,
                overlay_ready,
                &self.below_owners,
                &self.image_owners,
            );
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("darky composite pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.composite_pipeline);
            pass.set_bind_group(0, &self.globals_bind_group, &[]);
            pass.set_bind_group(1, &offscreen.composite_bind_group, &[]);
            pass.draw(0..6, 0..1);
        }

        queue.submit(Some(encoder.finish()));
        // Trimming every frame forces atlas repacking churn; trim only on
        // AtlasFull (above), font DB swaps, or periodically to reclaim space.
        if frame.is_multiple_of(600) {
            self.atlas.trim();
        }
    }
}


mod blur;
mod images;
mod pipelines;
mod text_cache;

use blur::*;
pub use images::DISPLAY_IMAGE_ID;
use images::*;
use pipelines::*;
use text_cache::*;

#[cfg(test)]
mod tests;
