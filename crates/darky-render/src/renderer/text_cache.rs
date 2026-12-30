use super::*;



#[cfg(not(target_os = "android"))]
pub(super) const UI_FONT_CANDIDATES: &[&str] = &[
    "Inter",
    "Adwaita Sans",
    "Noto Sans",
    "Cantarell",
    "Open Sans",
    "DejaVu Sans",
];



#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ShapeCacheKey {
    /// Untagged UI text: content hash of all shaping inputs.
    Text(u64),
    /// Terminal row run: stable generation tag, no per-frame hashing.
    Tag(ShapeTag),
}



pub(super) struct ShapedEntry {
    /// Full shaping key for untagged text entries. Terminal rows keyed by a
    /// `ShapeTag` store `None` so tagged rows never clone span text.
    pub(super) key: Option<ShapedKey>,
    pub(super) buffer: Buffer,
    pub(super) last_used: u64,
}



#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct ShapedKey {
    pub(super) family: String,
    pub(super) font_size_bits: u32,
    pub(super) line_height_bits: u32,
    pub(super) width_bits: Option<u32>,
    pub(super) spans: Vec<ShapedSpan>,
}



#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct ShapedSpan {
    pub(super) text: String,
    pub(super) color_bits: [u32; 4],
    pub(super) bold: bool,
    pub(super) italic: bool,
}



/// Fast non-cryptographic FNV-1a hasher used by the shaped-text cache. The
/// cache key is content-addressed and every hash hit is verified against the
/// full `ShapedKey`, so SipHash's collision resistance is unnecessary here and
/// this keeps per-frame cache lookups cheap on mobile CPUs.
pub(super) struct ShapedHasher(u64);



/// Android has no fontconfig and `fontdb` does not scan `/system/fonts`, so
/// the app carries its terminal, UI and Persian faces in the APK and loads
/// bounded system fallbacks (emoji, CJK, symbols/Nerd, Arabic) at startup.
pub(super) fn create_font_system() -> FontSystem {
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
pub(super) fn spawn_system_font_loader(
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



pub(super) fn pick_installed_ui_font(font_system: &FontSystem) -> String {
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



pub(super) fn glyphon_color(color: [f32; 4]) -> Color {
    // glyphon (ColorMode::Accurate) expects sRGB input and converts itself.
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::rgba(
        c(color[0]),
        c(color[1]),
        c(color[2]),
        (color[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}



impl ShapedHasher {
    #[inline]
    pub(super) fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    #[inline]
    pub(super) fn write_bytes(&mut self, bytes: &[u8]) {
        let mut hash = self.0;
        for &byte in bytes {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = hash;
    }

    #[inline]
    pub(super) fn write_u8(&mut self, value: u8) {
        self.write_bytes(&[value]);
    }

    #[inline]
    pub(super) fn write_u32(&mut self, value: u32) {
        self.write_bytes(&value.to_le_bytes());
    }

    #[inline]
    pub(super) fn write_usize(&mut self, value: usize) {
        self.write_bytes(&(value as u64).to_le_bytes());
    }

    #[inline]
    pub(super) fn write_str(&mut self, value: &str) {
        self.write_usize(value.len());
        self.write_bytes(value.as_bytes());
    }

    #[inline]
    pub(super) fn finish(self) -> u64 {
        // Mix the high bits down so small tables don't suffer clustering on
        // keys that share prefixes (very common for aligned UI labels).
        let mut hash = self.0;
        hash ^= hash >> 33;
        hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
        hash ^= hash >> 33;
        hash
    }
}

pub(super) fn shaped_key_hash(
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



pub(super) fn shaped_key_matches(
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
pub(super) fn shape_items(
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
                match (&entry.key, item.shape_tag.is_some()) {
                    (None, true) => true,
                    (Some(key), false) => shaped_key_matches(
                        key,
                        item,
                        family_name,
                        font_size,
                        line_height,
                        item.width,
                    ),
                    _ => false,
                }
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
        let key = if item.shape_tag.is_none() {
            Some(ShapedKey {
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
            })
        } else {
            None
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



pub(super) fn build_text_areas<'a>(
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
pub(super) fn prepare_text_areas(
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
pub(super) fn prepare_frame_text_layers(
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



pub(super) fn pick_family(name: &str, installed: bool, mono: bool) -> Family<'_> {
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



impl Renderer {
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

    pub(super) fn is_installed(&mut self, name: &str) -> bool {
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

    pub(super) fn sweep_shaped_cache(&mut self, frame: u64) {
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
}
