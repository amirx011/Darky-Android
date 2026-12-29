//! wgpu + glyphon renderer: renders the terminal and UI into an offscreen
//! texture, then composites it to the window with optional opacity/rounded
//! corners. Terminal text is drawn from a GPU glyph atlas, never a browser.

use crate::scene::{FontFamily, Quad, Scene, ShapeTag, TextItem};
use crate::shaders::{BACKGROUND_WGSL, COMPOSITE_WGSL, IMAGE_WGSL, KAWASE_WGSL, QUAD_WGSL};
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
    // Shaped text buffers keyed by their content so unchanged rows never get
    // re-shaped. Position and clipping are applied per frame in `TextArea`.
    shaped: HashMap<ShapeCacheKey, Vec<ShapedEntry>>,
    frame: u64,
    viewport_size: (u32, u32),
    #[cfg(target_os = "android")]
    pending_system_fonts: Option<std::sync::mpsc::Receiver<usize>>,
}

/// A vertex buffer kept alive across frames and resized only when a frame
/// needs more room, so steady-state rendering performs no allocations.
struct GrowBuffer {
    buffer: wgpu::Buffer,
    capacity: u64,
    len: u64,
    label: &'static str,
    usage: BufferUsages,
}

impl GrowBuffer {
    fn new(device: &Device, label: &'static str, usage: BufferUsages) -> Self {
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

    fn write(&mut self, device: &Device, queue: &Queue, bytes: &[u8]) {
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

    fn slice(&self) -> wgpu::BufferSlice<'_> {
        self.buffer.slice(..self.len)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ShapeCacheKey {
    /// Untagged UI text: content hash of all shaping inputs.
    Text(u64),
    /// Terminal row run: stable generation tag, no per-frame hashing.
    Tag(ShapeTag),
}

struct ShapedEntry {
    key: ShapedKey,
    buffer: Buffer,
    last_used: u64,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ShapedKey {
    family: String,
    font_size_bits: u32,
    line_height_bits: u32,
    width_bits: Option<u32>,
    spans: Vec<ShapedSpan>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ShapedSpan {
    text: String,
    color_bits: [u32; 4],
    bold: bool,
    italic: bool,
}

struct Offscreen {
    width: u32,
    height: u32,
    view: TextureView,
    composite_bind_group: BindGroup,
}

struct GpuImage {
    _texture: Texture,
    bind_group: BindGroup,
    generation: u64,
    bytes: usize,
    last_used: u64,
}

struct GpuBackground {
    _texture: Texture,
    bind_group: BindGroup,
    generation: u64,
    width: u32,
    height: u32,
}

struct BlurTarget {
    _texture: Texture,
    view: TextureView,
    bind_group: BindGroup,
}

struct BlurChain {
    width: u32,
    height: u32,
    levels: Vec<BlurTarget>,
    /// Background generation and level count that produced the cached result
    /// in `levels[0]`.
    rendered: Option<(u64, usize)>,
}

/// Upper bound for cached Kitty GPU textures across all tabs. Inactive tab
/// textures stay resident until this budget is exceeded, then the least
/// recently used ones are evicted.
const MAX_IMAGE_CACHE_BYTES: usize = 96 * 1024 * 1024;

/// Maximum number of dual-Kawase downsample/upsample pairs. Six pairs give a
/// wide, smooth blur while staying cheap on mobile GPUs.
const MAX_KAWASE_LEVELS: usize = 6;

fn max_kawase_levels(width: u32, height: u32) -> usize {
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
fn kawase_levels(blur: f32, width: u32, height: u32) -> usize {
    if !blur.is_finite() || blur <= 0.0 {
        return 0;
    }
    let desired = ((blur.clamp(0.0, 1.0) * MAX_KAWASE_LEVELS as f32).round() as usize).max(1);
    desired.min(max_kawase_levels(width, height))
}

fn blur_level_size(width: u32, height: u32, level: usize) -> (u32, u32) {
    let shift = (level + 1) as u32;
    ((width >> shift).max(1), (height >> shift).max(1))
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct QuadInstance {
    pos: [f32; 2],
    size: [f32; 2],
    color: [f32; 4],
    params: [f32; 4],
    border_color: [f32; 4],
    clip: [f32; 4],
    pattern: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ImageInstance {
    pos: [f32; 2],
    size: [f32; 2],
    uv: [f32; 4],
    alpha: f32,
    _pad: [f32; 3],
    clip: [f32; 4],
}

/// Convert an sRGB channel (0..=1) to linear light. The offscreen target and
/// the surface are both sRGB textures, so shader inputs must be linear.
fn linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_color(color: [f32; 4]) -> [f32; 4] {
    [
        linear(color[0]),
        linear(color[1]),
        linear(color[2]),
        color[3].clamp(0.0, 1.0),
    ]
}

fn quad_instance(quad: Quad) -> Option<QuadInstance> {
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
fn snap_px(value: f32) -> f32 {
    if value.is_finite() {
        value.round().max(1.0)
    } else {
        1.0
    }
}

fn snap_coord(value: f32) -> f32 {
    if value.is_finite() {
        value.round()
    } else {
        0.0
    }
}

#[cfg(not(target_os = "android"))]
const UI_FONT_CANDIDATES: &[&str] = &[
    "Inter",
    "Adwaita Sans",
    "Noto Sans",
    "Cantarell",
    "Open Sans",
    "DejaVu Sans",
];

/// Android has no fontconfig and `fontdb` does not scan `/system/fonts`, so
/// the app carries its terminal, UI and Persian faces in the APK and loads
/// bounded system fallbacks (emoji, CJK, symbols/Nerd, Arabic) at startup.
fn create_font_system() -> FontSystem {
    #[cfg(target_os = "android")]
    {
        crate::fonts::android_font_system()
    }
    #[cfg(not(target_os = "android"))]
    {
        FontSystem::new()
    }
}

#[cfg(target_os = "android")]
fn spawn_system_font_loader(
    on_ready: Option<Box<dyn FnOnce() + Send>>,
) -> Option<std::sync::mpsc::Receiver<usize>> {
    if crate::fonts::android_system_fonts_cached() {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    match std::thread::Builder::new()
        .name("darky-system-fonts".into())
        .spawn(move || {
            let _ = tx.send(crate::fonts::cache_android_system_font_data());
            if let Some(wake) = on_ready {
                wake();
            }
        }) {
        Ok(_) => Some(rx),
        Err(err) => {
            eprintln!("darky: could not start system font loader: {err}");
            None
        }
    }
}

fn pick_installed_ui_font(font_system: &FontSystem) -> String {
    #[cfg(target_os = "android")]
    const CANDIDATES: &[&str] = &["Vazirmatn"];
    #[cfg(not(target_os = "android"))]
    const CANDIDATES: &[&str] = UI_FONT_CANDIDATES;
    let fallback = if cfg!(target_os = "android") {
        "Vazirmatn"
    } else {
        "DejaVu Sans"
    };
    CANDIDATES
        .iter()
        .find(|name| {
            font_system
                .db()
                .faces()
                .any(|f| f.families.iter().any(|(family, _)| family == *name))
        })
        .map(|name| (*name).to_string())
        .unwrap_or_else(|| fallback.to_string())
}

fn glyphon_color(color: [f32; 4]) -> Color {
    // glyphon (ColorMode::Accurate) expects sRGB input and converts itself.
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::rgba(
        c(color[0]),
        c(color[1]),
        c(color[2]),
        (color[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// Fast non-cryptographic FNV-1a hasher used by the shaped-text cache. The
/// cache key is content-addressed and every hash hit is verified against the
/// full `ShapedKey`, so SipHash's collision resistance is unnecessary here and
/// this keeps per-frame cache lookups cheap on mobile CPUs.
struct ShapedHasher(u64);

impl ShapedHasher {
    #[inline]
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    #[inline]
    fn write_bytes(&mut self, bytes: &[u8]) {
        let mut hash = self.0;
        for &byte in bytes {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = hash;
    }

    #[inline]
    fn write_u8(&mut self, value: u8) {
        self.write_bytes(&[value]);
    }

    #[inline]
    fn write_u32(&mut self, value: u32) {
        self.write_bytes(&value.to_le_bytes());
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.write_bytes(&(value as u64).to_le_bytes());
    }

    #[inline]
    fn write_str(&mut self, value: &str) {
        self.write_usize(value.len());
        self.write_bytes(value.as_bytes());
    }

    #[inline]
    fn finish(self) -> u64 {
        // Mix the high bits down so small tables don't suffer clustering on
        // keys that share prefixes (very common for aligned UI labels).
        let mut hash = self.0;
        hash ^= hash >> 33;
        hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
        hash ^= hash >> 33;
        hash
    }
}

fn shaped_key_hash(
    item: &TextItem,
    family: &str,
    font_size: f32,
    line_height: f32,
    width: Option<f32>,
) -> u64 {
    let mut hasher = ShapedHasher::new();
    hasher.write_str(family);
    hasher.write_u32(font_size.to_bits());
    hasher.write_u32(line_height.to_bits());
    match width {
        Some(w) => {
            hasher.write_u8(1);
            hasher.write_u32(w.to_bits());
        }
        None => hasher.write_u8(0),
    }
    hasher.write_usize(item.spans.len());
    for span in &item.spans {
        hasher.write_str(&span.text);
        for channel in span.color {
            hasher.write_u32(channel.to_bits());
        }
        hasher.write_u8((span.bold as u8) | ((span.italic as u8) << 1));
    }
    hasher.finish()
}

fn shaped_key_matches(
    key: &ShapedKey,
    item: &TextItem,
    family: &str,
    font_size: f32,
    line_height: f32,
    width: Option<f32>,
) -> bool {
    if key.family != family
        || key.font_size_bits != font_size.to_bits()
        || key.line_height_bits != line_height.to_bits()
        || key.width_bits != width.map(f32::to_bits)
        || key.spans.len() != item.spans.len()
    {
        return false;
    }
    key.spans.iter().zip(item.spans.iter()).all(|(a, b)| {
        a.text == b.text
            && a.color_bits == b.color.map(f32::to_bits)
            && a.bold == b.bold
            && a.italic == b.italic
    })
}

#[allow(clippy::too_many_arguments)]
fn shape_items(
    font_system: &mut FontSystem,
    shaped: &mut HashMap<ShapeCacheKey, Vec<ShapedEntry>>,
    frame: u64,
    items: &[TextItem],
    mono_name: &str,
    ui_name: &str,
    mono_installed: bool,
    ui_installed: bool,
) -> Vec<(ShapeCacheKey, usize)> {
    let mut handles: Vec<(ShapeCacheKey, usize)> = Vec::with_capacity(items.len());
    for item in items {
        let (family_name, installed) = match item.family {
            FontFamily::Mono => (mono_name, mono_installed),
            FontFamily::Ui => (ui_name, ui_installed),
        };
        let font_size = snap_px(item.font_size);
        let line_height = snap_px(item.line_height.max(font_size));
        // Terminal rows carry a generation tag: lookup is O(1) with no span
        // hashing, no text comparison and no allocation while unchanged.
        let cache_key = match item.shape_tag {
            Some(tag) => ShapeCacheKey::Tag(tag),
            None => ShapeCacheKey::Text(shaped_key_hash(
                item,
                family_name,
                font_size,
                line_height,
                item.width,
            )),
        };
        if let Some(bucket) = shaped.get_mut(&cache_key) {
            if let Some((index, entry)) = bucket.iter_mut().enumerate().find(|(_, entry)| {
                item.shape_tag.is_some()
                    || shaped_key_matches(
                        &entry.key,
                        item,
                        family_name,
                        font_size,
                        line_height,
                        item.width,
                    )
            }) {
                entry.last_used = frame;
                handles.push((cache_key, index));
                continue;
            }
        }
        let family = pick_family(family_name, installed, item.family == FontFamily::Mono);
        let metrics = Metrics::new(font_size, line_height);
        let mut buffer = Buffer::new(font_system, metrics);
        buffer.set_hinting(Hinting::Enabled);
        buffer.set_wrap(Wrap::None);
        if let Some(w) = item.width {
            buffer.set_size(Some(w), None);
        } else {
            buffer.set_size(None, None);
        }
        let default_attrs = Attrs::new().family(family).weight(Weight(500));
        let spans: Vec<(&str, Attrs)> = item
            .spans
            .iter()
            .map(|span| {
                let mut attrs = Attrs::new()
                    .family(family)
                    .weight(Weight(500))
                    .color(glyphon_color(span.color));
                if span.bold {
                    attrs = attrs.weight(Weight(700));
                }
                if span.italic {
                    attrs = attrs.style(Style::Italic);
                }
                (span.text.as_str(), attrs)
            })
            .collect();
        buffer.set_rich_text(spans, &default_attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(font_system, false);
        let key = ShapedKey {
            family: family_name.to_string(),
            font_size_bits: font_size.to_bits(),
            line_height_bits: line_height.to_bits(),
            width_bits: item.width.map(f32::to_bits),
            spans: item
                .spans
                .iter()
                .map(|span| ShapedSpan {
                    text: span.text.clone(),
                    color_bits: span.color.map(f32::to_bits),
                    bold: span.bold,
                    italic: span.italic,
                })
                .collect(),
        };
        let bucket = shaped.entry(cache_key).or_default();
        let index = bucket.len();
        bucket.push(ShapedEntry {
            key,
            buffer,
            last_used: frame,
        });
        handles.push((cache_key, index));
    }
    handles
}

fn build_text_areas<'a>(
    items: &[TextItem],
    keys: &[(ShapeCacheKey, usize)],
    shaped: &'a HashMap<ShapeCacheKey, Vec<ShapedEntry>>,
    width: u32,
    height: u32,
) -> Vec<TextArea<'a>> {
    items
        .iter()
        .zip(keys.iter())
        .filter_map(|(item, (hash, index))| {
            let entry = shaped.get(hash)?.get(*index)?;
            let clip = item.clip.unwrap_or((0.0, 0.0, width as f32, height as f32));
            Some(TextArea {
                buffer: &entry.buffer,
                left: snap_coord(item.x),
                top: snap_coord(item.y),
                scale: 1.0,
                bounds: TextBounds {
                    left: clip.0.max(0.0) as i32,
                    top: clip.1.max(0.0) as i32,
                    right: clip.2.min(width as f32).ceil() as i32,
                    bottom: clip.3.min(height as f32).ceil() as i32,
                },
                default_color: Color::rgb(255, 255, 255),
                custom_glyphs: &[],
            })
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn prepare_text_areas(
    renderer: &mut TextRenderer,
    device: &Device,
    queue: &Queue,
    font_system: &mut FontSystem,
    atlas: &mut TextAtlas,
    viewport: &Viewport,
    swash_cache: &mut SwashCache,
    items: &[TextItem],
    keys: &[(ShapeCacheKey, usize)],
    shaped: &HashMap<ShapeCacheKey, Vec<ShapedEntry>>,
    width: u32,
    height: u32,
) -> Result<(), PrepareError> {
    let areas = build_text_areas(items, keys, shaped, width, height);
    renderer.prepare(
        device,
        queue,
        font_system,
        atlas,
        viewport,
        areas,
        swash_cache,
    )
}

#[allow(clippy::too_many_arguments)]
fn prepare_frame_text_layers(
    text_renderer: &mut TextRenderer,
    ui_text_renderer: &mut TextRenderer,
    overlay_text_renderer: &mut TextRenderer,
    device: &Device,
    queue: &Queue,
    font_system: &mut FontSystem,
    atlas: &mut TextAtlas,
    viewport: &Viewport,
    swash_cache: &mut SwashCache,
    texts: &[TextItem],
    ui_texts: &[TextItem],
    overlay_texts: &[TextItem],
    term_keys: &[(ShapeCacheKey, usize)],
    ui_keys: &[(ShapeCacheKey, usize)],
    overlay_keys: &[(ShapeCacheKey, usize)],
    shaped: &HashMap<ShapeCacheKey, Vec<ShapedEntry>>,
    width: u32,
    height: u32,
) -> [Result<(), PrepareError>; 3] {
    let term = if texts.is_empty() {
        Ok(())
    } else {
        prepare_text_areas(
            text_renderer,
            device,
            queue,
            font_system,
            atlas,
            viewport,
            swash_cache,
            texts,
            term_keys,
            shaped,
            width,
            height,
        )
    };
    let ui = if ui_texts.is_empty() {
        Ok(())
    } else {
        prepare_text_areas(
            ui_text_renderer,
            device,
            queue,
            font_system,
            atlas,
            viewport,
            swash_cache,
            ui_texts,
            ui_keys,
            shaped,
            width,
            height,
        )
    };
    let overlay = if overlay_texts.is_empty() {
        Ok(())
    } else {
        prepare_text_areas(
            overlay_text_renderer,
            device,
            queue,
            font_system,
            atlas,
            viewport,
            swash_cache,
            overlay_texts,
            overlay_keys,
            shaped,
            width,
            height,
        )
    };
    [term, ui, overlay]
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
                    format: OFFSCREEN_FORMAT,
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
                    format: OFFSCREEN_FORMAT,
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
                    format: OFFSCREEN_FORMAT,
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
        let mut atlas = TextAtlas::new(device, queue, &cache, OFFSCREEN_FORMAT);
        let text_renderer =
            TextRenderer::new(&mut atlas, device, MultisampleState::default(), None);
        let ui_text_renderer =
            TextRenderer::new(&mut atlas, device, MultisampleState::default(), None);
        let overlay_text_renderer =
            TextRenderer::new(&mut atlas, device, MultisampleState::default(), None);

        Self {
            surface_is_srgb: surface_format.has_srgb_suffix(),
            surface_format,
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
            shaped: HashMap::new(),
            frame: 0,
            viewport_size: (0, 0),
            #[cfg(target_os = "android")]
            pending_system_fonts: spawn_system_font_loader(on_fonts_ready),
        }
    }

    /// Whether the background Android fallback-font loader is still running.
    pub fn has_pending_system_fonts(&self) -> bool {
        #[cfg(target_os = "android")]
        {
            self.pending_system_fonts.is_some()
        }
        #[cfg(not(target_os = "android"))]
        {
            false
        }
    }

    /// Merge background-loaded Android system fonts into the font system once
    /// they arrive. Returns true when the font database changed and text needs
    /// to be reshaped.
    pub fn poll_system_fonts(&mut self) -> bool {
        #[cfg(target_os = "android")]
        {
            let Some(rx) = &self.pending_system_fonts else {
                return false;
            };
            match rx.try_recv() {
                Ok(loaded) => {
                    self.pending_system_fonts = None;
                    if loaded == 0 {
                        return false;
                    }
                    self.font_system = crate::fonts::android_font_system_with_cached_extra();
                    self.ui_family = pick_installed_ui_font(&self.font_system);
                    self.installed_cache.clear();
                    self.shaped.clear();
                    self.swash_cache = SwashCache::new();
                    self.atlas.trim();
                    self.font_db_generation = self.font_db_generation.wrapping_add(1);
                    true
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.pending_system_fonts = None;
                    false
                }
            }
        }
        #[cfg(not(target_os = "android"))]
        {
            false
        }
    }

    fn is_installed(&mut self, name: &str) -> bool {
        if let Some(v) = self.installed_cache.get(name) {
            return *v;
        }
        let found = self
            .font_system
            .db()
            .faces()
            .any(|f| f.families.iter().any(|(n, _)| n == name));
        self.installed_cache.insert(name.to_string(), found);
        found
    }

    fn sweep_shaped_cache(&mut self, frame: u64) {
        let count: usize = self.shaped.values().map(Vec::len).sum();
        if count <= 512 {
            return;
        }
        if frame.is_multiple_of(120) {
            self.shaped.retain(|_, bucket| {
                bucket.retain(|entry| frame.saturating_sub(entry.last_used) < 60);
                !bucket.is_empty()
            });
        }
        let count: usize = self.shaped.values().map(Vec::len).sum();
        if count <= 2048 {
            return;
        }
        let mut stale: Vec<(u64, ShapeCacheKey, usize)> = Vec::new();
        for (key, bucket) in &self.shaped {
            for (index, entry) in bucket.iter().enumerate() {
                if entry.last_used < frame {
                    stale.push((entry.last_used, *key, index));
                }
            }
        }
        stale.sort_by_key(|entry| entry.0);
        let remove_count = count.saturating_sub(2048);
        let mut per_bucket: HashMap<ShapeCacheKey, Vec<usize>> = HashMap::new();
        for (_, key, index) in stale.into_iter().take(remove_count) {
            per_bucket.entry(key).or_default().push(index);
        }
        for (key, mut indices) in per_bucket {
            if let Some(bucket) = self.shaped.get_mut(&key) {
                indices.sort_unstable_by(|a, b| b.cmp(a));
                for index in indices {
                    if index < bucket.len() {
                        bucket.remove(index);
                    }
                }
            }
        }
        self.shaped.retain(|_, bucket| !bucket.is_empty());
    }

    /// Encode all scene layers in one render pass. Opaque targets render
    /// directly on the swapchain; transparent targets render to the offscreen
    /// texture and are composited afterwards.
    #[allow(clippy::too_many_arguments)]
    fn encode_scene_pass<'a>(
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
                if let Some(gpu_image) = self.images.get(owner) {
                    pass.set_bind_group(1, &gpu_image.bind_group, &[]);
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
                if let Some(gpu_image) = self.images.get(owner) {
                    pass.set_bind_group(1, &gpu_image.bind_group, &[]);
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

    fn ensure_offscreen(&mut self, device: &Device, width: u32, height: u32) {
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
            format: OFFSCREEN_FORMAT,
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

    fn ensure_blur_chain(&mut self, device: &Device, width: u32, height: u32) {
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
        let mut levels = Vec::with_capacity(max_levels);
        for level in 0..max_levels {
            let (lw, lh) = blur_level_size(width, height, level);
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

    pub fn upload_images(&mut self, device: &Device, queue: &Queue, images: &[(u64, &Image)]) {
        let max_dim = device.limits().max_texture_dimension_2d.max(1);
        self.image_tick = self.image_tick.wrapping_add(1);
        let tick = self.image_tick;
        for (id, image) in images {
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

    /// Identity of the active shaping font setup (families and whether their
    /// preferred faces are installed). Terminal row tags mix this in so a font
    /// change invalidates shaped glyphs without content hashing.
    pub fn shaping_font_generation(&mut self) -> u64 {
        let mono = self.mono_family.clone();
        let ui = self.ui_family.clone();
        let mono_installed = self.is_installed(&mono);
        let ui_installed = self.is_installed(&ui);
        let mut hasher = ShapedHasher::new();
        hasher.write_str(&mono);
        hasher.write_u8(mono_installed as u8);
        hasher.write_str(&ui);
        hasher.write_u8(ui_installed as u8);
        hasher.write_bytes(&self.font_db_generation.to_le_bytes());
        hasher.finish()
    }

    /// Measure the advance width of a single-line string in physical pixels.
    pub fn measure_text(&mut self, text: &str, family: FontFamily, font_size: f32) -> f32 {
        let mono = self.mono_family.clone();
        let ui = self.ui_family.clone();
        let family_name: &str = match family {
            FontFamily::Mono => &mono,
            FontFamily::Ui => &ui,
        };
        let installed = self.is_installed(family_name);
        let attrs = Attrs::new()
            .family(pick_family(
                family_name,
                installed,
                family == FontFamily::Mono,
            ))
            .weight(Weight(500));
        let font_size = snap_px(font_size);
        let metrics = Metrics::new(font_size, snap_px(font_size * 1.35));
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_hinting(Hinting::Enabled);
        buffer.set_wrap(Wrap::None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);
        buffer
            .layout_runs()
            .map(|run| run.line_w)
            .fold(0.0f32, f32::max)
    }

    /// Measure the advance width of a single glyph (used for the terminal cell).
    pub fn measure_cell(&mut self, mono_family: &str, font_size: f32) -> (f32, f32) {
        let installed = self.is_installed(mono_family);
        let attrs = Attrs::new()
            .family(pick_family(mono_family, installed, true))
            .weight(Weight(500));
        let font_size = snap_px(font_size);
        let metrics = Metrics::new(font_size, snap_px(font_size * 1.2));
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_hinting(Hinting::Enabled);
        buffer.set_wrap(Wrap::None);
        buffer.set_text("M", &attrs, Shaping::Basic, None);
        buffer.shape_until_scroll(&mut self.font_system, false);
        let width = buffer
            .layout_runs()
            .map(|run| run.line_w)
            .fold(0.0f32, f32::max);
        let width = if width.is_finite() && width > 0.0 {
            width
        } else {
            font_size * 0.6
        };
        // Terminal cells are snapped to the same integer advance hinted
        // shaping uses so rows shaped as one run stay on the grid.
        (width.round().max(1.0), font_size * 1.2)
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

        // Reuse the persistent instance buffers; only upload when non-empty.
        let quad_instances: Vec<QuadInstance> = scene
            .quads
            .iter()
            .copied()
            .filter_map(quad_instance)
            .collect();
        let quad_count = quad_instances.len() as u32;
        if quad_count > 0 {
            self.quad_buffer
                .write(device, queue, bytemuck::cast_slice(&quad_instances));
        }
        let ui_quad_instances: Vec<QuadInstance> = scene
            .ui_quads
            .iter()
            .copied()
            .filter_map(quad_instance)
            .collect();
        let ui_quad_count = ui_quad_instances.len() as u32;
        if ui_quad_count > 0 {
            self.ui_quad_buffer
                .write(device, queue, bytemuck::cast_slice(&ui_quad_instances));
        }
        let overlay_instances: Vec<QuadInstance> = scene
            .overlays
            .iter()
            .copied()
            .filter_map(quad_instance)
            .collect();
        let overlay_count = overlay_instances.len() as u32;
        if overlay_count > 0 {
            self.overlay_buffer
                .write(device, queue, bytemuck::cast_slice(&overlay_instances));
        }

        // Image instances (only those whose texture exists).
        let mut image_instances: Vec<ImageInstance> = Vec::new();
        let mut image_owners: Vec<u64> = Vec::new();
        for draw in &scene.images {
            if !self.images.contains_key(&draw.image_id) {
                continue;
            }
            image_instances.push(ImageInstance {
                pos: [draw.x, draw.y],
                size: [draw.w, draw.h],
                uv: draw.uv,
                alpha: draw.alpha,
                _pad: [0.0; 3],
                clip: draw.clip,
            });
            image_owners.push(draw.image_id);
        }
        let image_count = image_instances.len() as u32;
        if image_count > 0 {
            self.image_buffer
                .write(device, queue, bytemuck::cast_slice(&image_instances));
        }

        // Negative z-index placements: uploaded to their own buffer and
        // drawn before the glyphs.
        let mut below_instances: Vec<ImageInstance> = Vec::new();
        let mut below_owners: Vec<u64> = Vec::new();
        for draw in &scene.images_below {
            if !self.images.contains_key(&draw.image_id) {
                continue;
            }
            below_instances.push(ImageInstance {
                pos: [draw.x, draw.y],
                size: [draw.w, draw.h],
                uv: draw.uv,
                alpha: draw.alpha,
                _pad: [0.0; 3],
                clip: draw.clip,
            });
            below_owners.push(draw.image_id);
        }
        let below_count = below_instances.len() as u32;
        if below_count > 0 {
            self.below_image_buffer
                .write(device, queue, bytemuck::cast_slice(&below_instances));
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
                &below_owners,
                &image_owners,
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
                &below_owners,
                &image_owners,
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
        self.atlas.trim();
    }

    pub fn needs_redraw_on_image_change(&self, images: &[(u64, &Image)]) -> bool {
        images.iter().any(|(id, image)| match self.images.get(id) {
            Some(existing) => existing.generation != image.generation,
            None => true,
        })
    }
}

fn can_render_direct(transparent: bool, format: TextureFormat) -> bool {
    !transparent && format == OFFSCREEN_FORMAT
}

fn pick_family(name: &str, installed: bool, mono: bool) -> Family<'_> {
    if mono && name.eq_ignore_ascii_case("monospace") {
        if cfg!(target_os = "android") {
            return Family::Name("JetBrains Mono");
        }
        return Family::Monospace;
    }
    if installed {
        return Family::Name(name);
    }
    if cfg!(target_os = "android") {
        return Family::Name(if mono { "JetBrains Mono" } else { "Vazirmatn" });
    }
    if mono {
        Family::Monospace
    } else {
        Family::SansSerif
    }
}

/// Choose the surface alpha mode. Android has no translucent compositor
/// guarantee and a translucent surface hurts full-screen presentation, so
/// prefer opaque whenever the backend offers it.
fn choose_alpha_mode(modes: &[CompositeAlphaMode]) -> CompositeAlphaMode {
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

/// Prefer `OFFSCREEN_FORMAT` so opaque surfaces can take the single-pass
/// direct path instead of an extra offscreen texture + composite pass.
fn choose_surface_format(formats: &[TextureFormat]) -> TextureFormat {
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

fn globals_uniform(width: u32, height: u32, radius: f32, encode_srgb: bool) -> [f32; 4] {
    [
        width as f32,
        height as f32,
        radius,
        if encode_srgb { 1.0 } else { 0.0 },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_metrics_snap_to_physical_pixels() {
        assert_eq!(snap_px(13.2), 13.0);
        assert_eq!(snap_px(13.6), 14.0);
        assert_eq!(snap_px(0.1), 1.0);
        assert_eq!(snap_px(f32::NAN), 1.0);
        assert_eq!(snap_coord(14.4), 14.0);
        assert_eq!(snap_coord(14.6), 15.0);
        assert_eq!(snap_coord(f32::NAN), 0.0);
    }

    #[test]
    fn ui_font_candidates_are_ordered_by_preference() {
        assert_eq!(UI_FONT_CANDIDATES[0], "Inter");
        assert!(UI_FONT_CANDIDATES.contains(&"Adwaita Sans"));
        assert!(UI_FONT_CANDIDATES.contains(&"Noto Sans"));
    }

    #[test]
    fn globals_uniform_matches_shader_layout() {
        let globals = globals_uniform(980, 620, 12.0, false);
        assert_eq!(globals, [980.0, 620.0, 12.0, 0.0]);
        assert!(globals[2] > 0.0);
        assert_eq!(globals_uniform(980, 620, 12.0, true)[3], 1.0);
        assert_eq!(std::mem::size_of::<[f32; 4]>(), 16);
    }

    #[test]
    fn rotated_quads_keep_rotation_and_skip_pixel_snap() {
        let angle = std::f32::consts::FRAC_PI_4;
        let quad = Quad::rect(1.2, 2.3, 10.0, 1.5, [1.0; 4])
            .rounded(0.75)
            .rotated(angle);
        let instance = quad_instance(quad).expect("visible quad");
        assert_eq!(instance.pos, [1.2, 2.3]);
        assert_eq!(instance.size, [10.0, 1.5]);
        assert_eq!(instance.params[2], angle);
    }

    #[test]
    fn zero_size_quads_are_skipped() {
        let mut quad = Quad::rect(2.0, 3.0, 0.0, 4.0, [1.0; 4]);
        assert!(quad_instance(quad).is_none());
        quad.w = 4.0;
        quad.h = 0.0;
        assert!(quad_instance(quad).is_none());
        quad.w = -1.0;
        assert!(quad_instance(quad).is_none());
        quad.w = 4.0;
        quad.h = 4.0;
        assert!(quad_instance(quad).is_some());
        // Non-finite extents must never reach the GPU instance buffer.
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            quad.w = bad;
            quad.h = 4.0;
            assert!(quad_instance(quad).is_none(), "width {bad} must be skipped");
            quad.w = 4.0;
            quad.h = bad;
            assert!(
                quad_instance(quad).is_none(),
                "height {bad} must be skipped"
            );
        }
    }

    #[test]
    fn procedural_quad_passes_kind_and_pattern() {
        use crate::procedural::ProceduralKind;
        assert_eq!(std::mem::size_of::<QuadInstance>(), 96);
        let quad = Quad::rect(0.0, 0.0, 8.0, 16.0, [1.0; 4]).procedural(
            ProceduralKind::BoxDrawing,
            [0x055 as f32, 1.5, 0x253C as f32, 0.0],
        );
        let instance = quad_instance(quad).expect("visible quad");
        assert_eq!(instance.params[3], 1.0);
        assert_eq!(instance.pattern, [0x055 as f32, 1.5, 0x253C as f32, 0.0]);
        let curl = Quad::rect(0.0, 0.0, 8.0, 4.0, [1.0; 4])
            .procedural(ProceduralKind::Undercurl, [1.2, 1.0, 1.0, 0.0]);
        assert_eq!(quad_instance(curl).expect("curl").params[3], 5.0);
    }

    #[test]
    fn shaped_key_hash_and_match_track_every_shaping_input() {
        use crate::scene::{TextItem, TextSpan};
        let mut item = TextItem::single(
            0.0,
            0.0,
            14.0,
            [0.9, 0.9, 0.9, 1.0],
            FontFamily::Mono,
            "hello",
        );
        let h1 = shaped_key_hash(&item, "JetBrains Mono", 14.0, 19.0, None);
        let h2 = shaped_key_hash(&item, "JetBrains Mono", 14.0, 19.0, None);
        assert_eq!(h1, h2);
        let key = ShapedKey {
            family: "JetBrains Mono".to_string(),
            font_size_bits: 14.0f32.to_bits(),
            line_height_bits: 19.0f32.to_bits(),
            width_bits: None,
            spans: item
                .spans
                .iter()
                .map(|span| ShapedSpan {
                    text: span.text.clone(),
                    color_bits: span.color.map(f32::to_bits),
                    bold: span.bold,
                    italic: span.italic,
                })
                .collect(),
        };
        assert!(shaped_key_matches(
            &key,
            &item,
            "JetBrains Mono",
            14.0,
            19.0,
            None
        ));
        item.spans.push(TextSpan::new("!", [1.0, 0.0, 0.0, 1.0]));
        assert_ne!(
            h1,
            shaped_key_hash(&item, "JetBrains Mono", 14.0, 19.0, None)
        );
        assert!(!shaped_key_matches(
            &key,
            &item,
            "JetBrains Mono",
            14.0,
            19.0,
            None
        ));
        assert_ne!(
            h1,
            shaped_key_hash(&item, "JetBrains Mono", 14.0, 19.0, Some(120.0))
        );
    }

    #[test]
    fn shape_cache_tag_keys_distinguish_row_style_and_run() {
        use std::collections::HashSet;
        let base = ShapeTag {
            slot: 7,
            line_generation: 11,
            style_generation: 13,
            index: 17,
        };
        let keys = [
            ShapeCacheKey::Tag(base),
            ShapeCacheKey::Tag(ShapeTag { slot: 8, ..base }),
            ShapeCacheKey::Tag(ShapeTag {
                line_generation: 12,
                ..base
            }),
            ShapeCacheKey::Tag(ShapeTag {
                style_generation: 14,
                ..base
            }),
            ShapeCacheKey::Tag(ShapeTag { index: 18, ..base }),
            ShapeCacheKey::Text(base.index as u64),
        ];
        let unique: HashSet<ShapeCacheKey> = keys.iter().copied().collect();
        assert_eq!(unique.len(), keys.len());
        assert_ne!(
            ShapeCacheKey::Tag(base),
            ShapeCacheKey::Tag(ShapeTag { index: 18, ..base })
        );
        assert_eq!(
            ShapeCacheKey::Tag(base),
            ShapeCacheKey::Tag(ShapeTag { ..base })
        );
    }

    #[test]
    fn opaque_surfaces_render_directly_only_for_supported_formats() {
        assert!(can_render_direct(false, OFFSCREEN_FORMAT));
        assert!(!can_render_direct(true, OFFSCREEN_FORMAT));
        assert!(!can_render_direct(false, TextureFormat::Bgra8UnormSrgb));
        assert!(!can_render_direct(false, TextureFormat::Rgba8Unorm));
    }

    #[test]
    fn surface_format_prefers_offscreen_format_for_direct_rendering() {
        let formats = [
            TextureFormat::Bgra8UnormSrgb,
            TextureFormat::Rgba8UnormSrgb,
            TextureFormat::Rgba8Unorm,
        ];
        assert_eq!(choose_surface_format(&formats), OFFSCREEN_FORMAT);
        assert_eq!(
            choose_surface_format(&[TextureFormat::Bgra8UnormSrgb, TextureFormat::Rgba8Unorm]),
            TextureFormat::Bgra8UnormSrgb
        );
    }

    #[test]
    fn kawase_blur_levels_scale_and_respect_screen_size() {
        assert_eq!(kawase_levels(0.0, 1920, 1080), 0);
        assert_eq!(kawase_levels(f32::NAN, 1920, 1080), 0);
        assert_eq!(kawase_levels(0.01, 1920, 1080), 1);
        assert_eq!(kawase_levels(0.5, 1920, 1080), 3);
        assert_eq!(kawase_levels(1.0, 1920, 1080), 6);
        assert_eq!(kawase_levels(1.0, 2, 2), 1);
        assert_eq!(kawase_levels(1.0, 1, 1), 0);
        assert_eq!(blur_level_size(1920, 1080, 0), (960, 540));
        assert_eq!(blur_level_size(1920, 1080, 5), (30, 16));
        assert_eq!(blur_level_size(2, 2, 0), (1, 1));
    }
}
