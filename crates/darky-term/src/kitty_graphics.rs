//! Kitty graphics protocol (APC `G`) parser and image store.

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use flate2::read::ZlibDecoder;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_IMAGE_DIM: u32 = 16_384;
// Phones have a much tighter per-app budget than desktops and Android's LMK
// kills the whole terminal if the graphics image store balloons.
const MAX_IMAGE_BYTES: usize = if cfg!(target_os = "android") {
    24 * 1024 * 1024
} else {
    128 * 1024 * 1024
};
const MAX_TOTAL_BYTES: usize = if cfg!(target_os = "android") {
    80 * 1024 * 1024
} else {
    320 * 1024 * 1024
};
const MAX_PAYLOAD_B64: usize = if cfg!(target_os = "android") {
    40 * 1024 * 1024
} else {
    180 * 1024 * 1024
};
const MAX_PLACEMENTS: usize = 1024;
const MAX_ANIMATION_FRAMES: usize = 1024;
/// Gapless (gap_ms == 0, requested with negative `z`) frames must still yield
/// to the event loop instead of scheduling an immediate re-entry forever.
const MIN_ANIMATION_FRAME_MS: u64 = 10;

fn animation_delay_ms(gap_ms: u32) -> Duration {
    Duration::from_millis(gap_ms.max(MIN_ANIMATION_FRAME_MS as u32) as u64)
}

fn projected_total_with_frame(current_total: usize, evicted: usize, frame_len: usize) -> usize {
    current_total
        .saturating_sub(evicted)
        .saturating_add(frame_len)
}

fn frame_quota_exceeded(current_total: usize, evicted: usize, frame_len: usize) -> bool {
    frame_len > MAX_IMAGE_BYTES
        || projected_total_with_frame(current_total, evicted, frame_len) > MAX_TOTAL_BYTES
}

fn frame_quota_error(current_total: usize, evicted: usize, frame_len: usize) -> Option<&'static str> {
    frame_quota_exceeded(current_total, evicted, frame_len)
        .then_some("ENOSPC:frame quota exceeded")
}

#[derive(Clone, Debug)]
pub struct AnimationFrame {
    pub pixels: Vec<u8>,
    pub gap_ms: u32,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub compose_mode: u8,
}

#[derive(Clone, Debug, Default)]
pub enum AnimState {
    #[default]
    Stopped,
    Loading,
    Running {
        current_frame: usize,
        next_tick: Instant,
        loops_left: Option<u32>,
    },
}

#[derive(Clone, Debug)]
pub struct Image {
    pub id: u32,
    pub width: u32,
    pub height: u32,
    pub generation: u64,
    pub pixels: Vec<u8>,
    pub frames: Vec<AnimationFrame>,
    pub anim_state: AnimState,
    pub root_pixels: Option<Vec<u8>>,
    pub root_gap_ms: u32,
    pub displayed_frame: usize,
    pub loading_next_tick: Option<Instant>,
}

impl Image {
    fn root_slice(&self) -> &[u8] {
        self.root_pixels.as_deref().unwrap_or(&self.pixels)
    }

    fn ensure_root(&mut self) {
        if self.root_pixels.is_none() {
            self.root_pixels = Some(self.pixels.clone());
        }
    }

    fn root_mut(&mut self) -> &mut Vec<u8> {
        self.ensure_root();
        self.root_pixels.as_mut().unwrap()
    }

    fn frame_count(&self) -> usize {
        1 + self.frames.len()
    }

    fn frame_pixels(&self, idx: usize) -> Option<&[u8]> {
        if idx == 0 {
            Some(self.root_slice())
        } else {
            self.frames.get(idx - 1).map(|f| f.pixels.as_slice())
        }
    }

    fn frame_gap(&self, idx: usize) -> u32 {
        if idx == 0 {
            self.root_gap_ms
        } else {
            self.frames.get(idx - 1).map(|f| f.gap_ms).unwrap_or(0)
        }
    }

    fn show_frame(&mut self, idx: usize) -> bool {
        if idx != 0 && self.root_pixels.is_none() {
            self.root_pixels = Some(self.pixels.clone());
        }
        let Some(pixels) = self.frame_pixels(idx).map(|p| p.to_vec()) else {
            return false;
        };
        self.pixels = pixels;
        self.displayed_frame = idx;
        self.generation = self.generation.wrapping_add(1).max(1);
        true
    }

    fn total_bytes(&self) -> usize {
        let root_extra = self.root_pixels.as_ref().map_or(0, Vec::len);
        let frames_bytes: usize = self.frames.iter().map(|f| f.pixels.len()).sum();
        self.pixels
            .len()
            .saturating_add(root_extra)
            .saturating_add(frames_bytes)
    }

    fn clear_animation(&mut self) {
        self.frames.clear();
        self.anim_state = AnimState::Stopped;
        self.displayed_frame = 0;
        self.loading_next_tick = None;
        self.root_gap_ms = 100;
        if let Some(root) = self.root_pixels.take() {
            self.pixels = root;
            self.generation = self.generation.wrapping_add(1).max(1);
        }
    }
}

#[derive(Clone, Debug)]
pub struct Placement {
    pub image_id: u32,
    pub placement_id: u32,
    pub cell_x: usize,
    pub cell_y: usize,
    pub abs_row: u64,
    pub x_offset: i32,
    pub y_offset: i32,
    pub cols: u32,
    pub rows: u32,
    pub src_x: u32,
    pub src_y: u32,
    pub src_w: u32,
    pub src_h: u32,
    pub z_index: i32,
    pub cursor_moved: bool,
    pub alt_screen: bool,
    pub parent_image_id: u32,
    pub parent_placement_id: u32,
    pub rel_col_offset: i32,
    pub rel_row_offset: i32,
    pub virtual_placeholder: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct PlacementParams {
    x_offset: i32,
    y_offset: i32,
    cols: u32,
    rows: u32,
    src_x: u32,
    src_y: u32,
    src_w: u32,
    src_h: u32,
    z_index: i32,
    cursor_moved: bool,
    parent_image_id: u32,
    parent_placement_id: u32,
    rel_col_offset: i32,
    rel_row_offset: i32,
    virtual_placeholder: bool,
}

#[derive(Default, Debug)]
struct ChunkState {
    control: Vec<(String, String)>,
    payload: String,
}

pub struct KittyGraphics {
    next_placement_id: u32,
    next_image_id: u32,
    next_generation: u64,
    pub images: HashMap<u32, Image>,
    pub placements: Vec<Placement>,
    number_to_id: HashMap<u32, u32>,
    chunk: Option<ChunkState>,
    chunk_aborted: bool,
    pub responses: Vec<Vec<u8>>,
    pub path_resolver: Option<Box<dyn Fn(&str) -> Option<PathBuf> + Send>>,
}

impl Default for KittyGraphics {
    fn default() -> Self {
        Self {
            next_placement_id: 0,
            next_image_id: 0,
            next_generation: 0,
            images: HashMap::new(),
            placements: Vec::new(),
            number_to_id: HashMap::new(),
            chunk: None,
            chunk_aborted: false,
            responses: Vec::new(),
            path_resolver: None,
        }
    }
}

impl fmt::Debug for KittyGraphics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KittyGraphics")
            .field("images", &self.images.len())
            .field("placements", &self.placements.len())
            .field("has_resolver", &self.path_resolver.is_some())
            .finish()
    }
}

impl KittyGraphics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.images.clear();
        self.placements.clear();
        self.number_to_id.clear();
        self.chunk = None;
        self.chunk_aborted = false;
    }

    fn total_image_bytes(&self, exclude_id: Option<u32>) -> usize {
        self.images
            .iter()
            .filter(|(k, _)| exclude_id != Some(**k))
            .map(|(_, img)| img.total_bytes())
            .sum()
    }

    fn next_image_id(&mut self) -> u32 {
        self.next_image_id = self.next_image_id.wrapping_add(1).max(1);
        while self.images.contains_key(&self.next_image_id) {
            self.next_image_id = self.next_image_id.wrapping_add(1).max(1);
        }
        self.next_image_id
    }

    fn next_placement_id(&mut self) -> u32 {
        self.next_placement_id = self.next_placement_id.wrapping_add(1).max(1);
        self.next_placement_id
    }

    fn reply(&mut self, id: Option<u32>, quiet: u8, ok: bool, message: &str) {
        if (ok && quiet >= 1) || (!ok && quiet >= 2) {
            return;
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"\x1b_G");
        if let Some(id) = id {
            out.extend_from_slice(format!("i={id};").as_bytes());
        }
        out.extend_from_slice(message.as_bytes());
        out.extend_from_slice(b"\x1b\\");
        self.responses.push(out);
    }

    pub fn next_animation_deadline(&self) -> Option<Instant> {
        self.images
            .values()
            .filter_map(|image| match image.anim_state {
                AnimState::Running { next_tick, .. } => Some(next_tick),
                AnimState::Loading => image.loading_next_tick,
                AnimState::Stopped => None,
            })
            .min()
    }

    pub fn advance_animations(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for image in self.images.values_mut() {
            match image.anim_state {
                AnimState::Running {
                    mut current_frame,
                    next_tick,
                    mut loops_left,
                } => {
                    let mut next_tick = next_tick;
                    let mut steps = 0usize;
                    while now >= next_tick && steps < 1024 {
                        let total = image.frame_count();
                        if total <= 1 {
                            image.anim_state = AnimState::Stopped;
                            break;
                        }
                        let mut next = current_frame + 1;
                        if next >= total {
                            match loops_left {
                                Some(left) if left <= 1 => {
                                    image.anim_state = AnimState::Stopped;
                                    break;
                                }
                                Some(left) => {
                                    loops_left = Some(left - 1);
                                    next = 0;
                                }
                                None => next = 0,
                            }
                        }
                        if !image.show_frame(next) {
                            image.anim_state = AnimState::Stopped;
                            break;
                        }
                        changed = true;
                        current_frame = next;
                        let gap = image.frame_gap(current_frame);
                        next_tick = now + animation_delay_ms(gap);
                        image.anim_state = AnimState::Running {
                            current_frame,
                            next_tick,
                            loops_left,
                        };
                        steps += 1;
                    }
                }
                AnimState::Loading => {
                    let mut steps = 0usize;
                    while let Some(tick) = image.loading_next_tick {
                        if now < tick || steps >= 1024 {
                            break;
                        }
                        let total = image.frame_count();
                        if total <= 1 {
                            image.loading_next_tick = None;
                            break;
                        }
                        let next = image.displayed_frame + 1;
                        if next >= total {
                            image.loading_next_tick = None;
                            break;
                        }
                        if !image.show_frame(next) {
                            image.loading_next_tick = None;
                            break;
                        }
                        changed = true;
                        let gap = image.frame_gap(next);
                        image.loading_next_tick = Some(now + animation_delay_ms(gap));
                        steps += 1;
                    }
                }
                AnimState::Stopped => {}
            }
        }
        changed
    }

    pub fn insert_raw_placement(
        &mut self,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
        cursor: (usize, usize),
        abs_row: u64,
        cell_px: (u32, u32),
        alt_screen: bool,
    ) -> Option<(u32, u32)> {
        if width == 0 || height == 0 || width > MAX_IMAGE_DIM || height > MAX_IMAGE_DIM {
            return None;
        }
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if expected > MAX_IMAGE_BYTES || pixels.len() != expected {
            return None;
        }
        let used = self.total_image_bytes(None);
        if used.saturating_add(pixels.len()) > MAX_TOTAL_BYTES {
            return None;
        }
        let id = self.next_image_id();
        self.next_generation += 1;
        self.images.insert(
            id,
            Image {
                id,
                width,
                height,
                generation: self.next_generation,
                pixels,
                frames: Vec::new(),
                anim_state: AnimState::Stopped,
                root_pixels: None,
                root_gap_ms: 100,
                displayed_frame: 0,
                loading_next_tick: None,
            },
        );
        self.put_placement(
            id,
            0,
            cursor,
            abs_row,
            cell_px,
            alt_screen,
            PlacementParams {
                cursor_moved: true,
                ..Default::default()
            },
        )
        .ok()
    }

    pub fn handle_apc(
        &mut self,
        payload: &[u8],
        cursor: (usize, usize),
        abs_row: u64,
        cell_px: (u32, u32),
        alt_screen: bool,
    ) -> Option<(u32, u32, bool)> {
        if payload.first() != Some(&b'G') {
            return None;
        }
        let body = &payload[1..];
        let (control_bytes, data_bytes) = match body.iter().position(|&b| b == b';') {
            Some(idx) => (&body[..idx], &body[idx + 1..]),
            None => (body, &[][..]),
        };
        let control_text = String::from_utf8_lossy(control_bytes);
        let control: Vec<(String, String)> = control_text
            .split(',')
            .filter(|part| !part.is_empty())
            .filter_map(|part| {
                let (k, v) = part.split_once('=')?;
                Some((k.trim().to_string(), v.trim().to_string()))
            })
            .collect();
        let more = control
            .iter()
            .find(|(k, _)| k == "m")
            .and_then(|(_, v)| v.parse::<u8>().ok())
            .map(|v| v == 1)
            .unwrap_or(false);

        if self.chunk_aborted {
            if !more {
                self.chunk_aborted = false;
            }
            return None;
        }

        if self.chunk.is_some() {
            let action_conflict = control
                .iter()
                .find(|(k, _)| k == "a")
                .is_some_and(|(_, v)| {
                    let existing = self
                        .chunk
                        .as_ref()
                        .and_then(|c| c.control.iter().find(|(ck, _)| ck == "a"))
                        .map(|(_, old)| old.as_str())
                        .unwrap_or("t");
                    v != existing
                });
            let control_conflict = control.iter().any(|(k, v)| {
                k != "m"
                    && self
                        .chunk
                        .as_ref()
                        .and_then(|c| c.control.iter().find(|(ck, _)| ck == k))
                        .is_some_and(|(_, old)| old != v)
            });
            if action_conflict || control_conflict {
                self.chunk = None;
            }
        }

        let data = String::from_utf8_lossy(data_bytes);
        let state = self.chunk.get_or_insert_with(ChunkState::default);
        if state.control.is_empty() {
            state.control = control.clone();
        }
        state.payload.push_str(&data);
        if state.payload.len() > MAX_PAYLOAD_B64 {
            // Quiet mode may have been sent only on the first chunk.
            let quiet = control
                .iter()
                .find(|(k, _)| k == "q")
                .or_else(|| state.control.iter().find(|(k, _)| k == "q"))
                .and_then(|(_, v)| v.parse::<u8>().ok())
                .unwrap_or(0);
            self.chunk = None;
            self.chunk_aborted = true;
            self.reply(None, quiet, false, "EFBIG:payload too large");
            return None;
        }
        if more {
            return None;
        }
        let state = self.chunk.take().unwrap_or_default();
        let control = if control.is_empty() {
            state.control
        } else {
            let mut merged = state.control;
            for (k, v) in control {
                if k != "m" {
                    merged.retain(|(existing, _)| existing != &k);
                    merged.push((k, v));
                }
            }
            merged
        };
        let payload = state.payload;

        let get = |key: &str| -> Option<&str> {
            control
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str())
        };
        // Chunked commands commonly carry `q=1`/`q=2` only on the first
        // chunk, so resolve quiet mode after merging all control keys.
        let quiet = get("q").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0);
        let get_u32 = |key: &str| get(key).and_then(|v| v.parse::<u32>().ok());
        let get_i32 = |key: &str| get(key).and_then(|v| v.parse::<i32>().ok());
        let action = get("a").unwrap_or("t");
        let explicit_image_id = get_u32("i").unwrap_or(0);
        let image_number = get_u32("I").unwrap_or(0);
        let mut image_id = explicit_image_id;
        if image_id == 0 && image_number != 0 {
            image_id = self.number_to_id.get(&image_number).copied().unwrap_or(0);
        }
        let placement_id = get_u32("p").unwrap_or(0);
        let z_index = get_i32("z").unwrap_or(0);
        let cursor_moved = get("C").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0) != 1;
        let params = PlacementParams {
            x_offset: get_i32("X").unwrap_or(0),
            y_offset: get_i32("Y").unwrap_or(0),
            cols: get_u32("c").unwrap_or(0),
            rows: get_u32("r").unwrap_or(0),
            src_x: get_u32("x").unwrap_or(0),
            src_y: get_u32("y").unwrap_or(0),
            src_w: get_u32("w").unwrap_or(0),
            src_h: get_u32("h").unwrap_or(0),
            z_index,
            cursor_moved,
            parent_image_id: get_u32("P").unwrap_or(0),
            parent_placement_id: get_u32("Q").unwrap_or(0),
            rel_col_offset: get_i32("H").unwrap_or(0),
            rel_row_offset: get_i32("V").unwrap_or(0),
            virtual_placeholder: get_u32("U").unwrap_or(0) == 1,
        };
        let mut params = params;
        if params.parent_image_id != 0 || params.parent_placement_id != 0 {
            params.cursor_moved = false;
        }
        if explicit_image_id != 0 && image_number != 0 {
            self.reply(None, quiet, false, "EINVAL:cannot specify both i and I");
            return None;
        }
        let mut created = None;

        match action {
            "q" => {
                let id = if image_id == 0 { None } else { Some(image_id) };
                if image_id != 0 && image_number != 0 {
                    self.reply(
                        None,
                        quiet,
                        true,
                        &format!("i={image_id},I={image_number};OK"),
                    );
                } else {
                    self.reply(id, quiet, true, "OK");
                }
            }
            "t" | "T" => {
                let decoded = match decode_payload(
                    &control,
                    &payload,
                    self.path_resolver.as_deref(),
                ) {
                    Ok(decoded) => decoded,
                    Err(err) => {
                        let id = if image_id == 0 { None } else { Some(image_id) };
                        self.reply(id, quiet, false, err);
                        return None;
                    }
                };
                let (width, height, pixels) = decoded;
                let id = if explicit_image_id != 0 {
                    explicit_image_id
                } else {
                    self.next_image_id()
                };
                if !self.insert_image(id, width, height, pixels) {
                    self.reply(Some(id), quiet, false, "ENOSPC:image quota exceeded");
                    return None;
                }
                if image_number != 0 {
                    self.number_to_id.insert(image_number, id);
                }
                if action == "T" {
                    let size = match self.put_placement(
                        id,
                        placement_id,
                        cursor,
                        abs_row,
                        cell_px,
                        alt_screen,
                        params,
                    ) {
                        Ok(size) => size,
                        Err(err) => {
                            self.reply(Some(id), quiet, false, err);
                            return None;
                        }
                    };
                    created = Some((size, params.cursor_moved));
                }
                if image_number != 0 {
                    self.reply(
                        None,
                        quiet,
                        true,
                        &format!("i={id},I={image_number};OK"),
                    );
                } else {
                    self.reply(Some(id), quiet, true, "OK");
                }
            }
            "p" => {
                if image_id == 0 {
                    self.reply(None, quiet, false, "EINVAL:image id required");
                    return None;
                }
                if !self.images.contains_key(&image_id) {
                    self.reply(Some(image_id), quiet, false, "ENOENT:unknown image");
                    return None;
                }
                let size = match self.put_placement(
                    image_id,
                    placement_id,
                    cursor,
                    abs_row,
                    cell_px,
                    alt_screen,
                    params,
                ) {
                    Ok(size) => size,
                    Err(err) => {
                        self.reply(Some(image_id), quiet, false, err);
                        return None;
                    }
                };
                created = Some((size, params.cursor_moved));
                if placement_id != 0 {
                    self.reply(
                        None,
                        quiet,
                        true,
                        &format!("i={image_id},p={placement_id};OK"),
                    );
                } else {
                    self.reply(Some(image_id), quiet, true, "OK");
                }
            }
            "f" => {
                if image_id == 0 || !self.images.contains_key(&image_id) {
                    self.reply(
                        if image_id == 0 { None } else { Some(image_id) },
                        quiet,
                        false,
                        "ENOENT:unknown image",
                    );
                    return None;
                }
                let decoded = match decode_payload(
                    &control,
                    &payload,
                    self.path_resolver.as_deref(),
                ) {
                    Ok(decoded) => decoded,
                    Err(err) => {
                        self.reply(Some(image_id), quiet, false, err);
                        return None;
                    }
                };
                let (w, h, src_pixels) = decoded;
                let x_off = get_u32("x").unwrap_or(0);
                let y_off = get_u32("y").unwrap_or(0);
                let (img_w, img_h) = {
                    let image = self.images.get(&image_id).unwrap();
                    (image.width, image.height)
                };
                if w == 0
                    || h == 0
                    || x_off.checked_add(w).is_none_or(|v| v > img_w)
                    || y_off.checked_add(h).is_none_or(|v| v > img_h)
                {
                    self.reply(Some(image_id), quiet, false, "EINVAL:frame out of bounds");
                    return None;
                }
                let gap_ms = match get_i32("z") {
                    Some(z) if z < 0 => 0,
                    Some(z) if z > 0 => z as u32,
                    _ => 100,
                };
                let compose_mode = (get_u32("X").unwrap_or(0) == 1) as u8;
                let src_frame = get_u32("c").map(|c| c.saturating_sub(1) as usize);
                let edit_frame = get_u32("r").map(|r| r.saturating_sub(1) as usize);
                let bg_color = get("Y").and_then(|v| v.parse::<u32>().ok());
                {
                    let image = self.images.get(&image_id).unwrap();
                    let total = image.frame_count();
                    if src_frame.is_some_and(|idx| idx >= total)
                        || edit_frame.is_some_and(|idx| idx >= total)
                    {
                        self.reply(Some(image_id), quiet, false, "ENOENT:unknown frame");
                        return None;
                    }
                }
                let current_total_bytes = self.total_image_bytes(None);
                let image = self.images.get_mut(&image_id).unwrap();
                let pixel_bytes = (img_w as usize)
                    .saturating_mul(img_h as usize)
                    .saturating_mul(4);
                let mut canvas = if let Some(idx) = edit_frame {
                    image.frame_pixels(idx).unwrap().to_vec()
                } else if let Some(color) = bg_color {
                    let pixel = [
                        (color >> 24) as u8,
                        (color >> 16) as u8,
                        (color >> 8) as u8,
                        color as u8,
                    ];
                    let mut buf = Vec::with_capacity(pixel_bytes);
                    for _ in 0..(img_w as usize * img_h as usize) {
                        buf.extend_from_slice(&pixel);
                    }
                    buf
                } else if let Some(idx) = src_frame {
                    image.frame_pixels(idx).unwrap().to_vec()
                } else {
                    vec![0u8; pixel_bytes]
                };
                composite_rect(
                    &mut canvas,
                    img_w,
                    img_h,
                    &src_pixels,
                    w,
                    h,
                    0,
                    0,
                    x_off,
                    y_off,
                    w,
                    h,
                    compose_mode,
                );
                if let Some(idx) = edit_frame {
                    if idx == 0 {
                        image.root_pixels = Some(canvas.clone());
                        image.root_gap_ms = gap_ms;
                        if image.displayed_frame == 0 {
                            image.pixels = canvas;
                            image.generation = image.generation.wrapping_add(1).max(1);
                        }
                    } else {
                        {
                            let frame = &mut image.frames[idx - 1];
                            frame.pixels = canvas;
                            frame.gap_ms = gap_ms;
                            frame.x = x_off;
                            frame.y = y_off;
                            frame.w = w;
                            frame.h = h;
                            frame.compose_mode = compose_mode;
                        }
                        if image.displayed_frame == idx {
                            image.pixels = image.frames[idx - 1].pixels.clone();
                            image.generation = image.generation.wrapping_add(1).max(1);
                        }
                    }
                } else {
                    let evicted_bytes = if image.frames.len() >= MAX_ANIMATION_FRAMES {
                        image.frames.first().map_or(0, |f| f.pixels.len())
                    } else {
                        0
                    };
                    if let Some(err) =
                        frame_quota_error(current_total_bytes, evicted_bytes, canvas.len())
                    {
                        self.reply(Some(image_id), quiet, false, err);
                        return None;
                    }
                    if image.frames.len() >= MAX_ANIMATION_FRAMES {
                        image.frames.remove(0);
                        if image.displayed_frame > 0 {
                            image.displayed_frame = image.displayed_frame.saturating_sub(1);
                        }
                    }
                    image.frames.push(AnimationFrame {
                        pixels: canvas,
                        gap_ms,
                        x: x_off,
                        y: y_off,
                        w,
                        h,
                        compose_mode,
                    });
                    if matches!(image.anim_state, AnimState::Loading)
                        && image.loading_next_tick.is_none()
                    {
                        let gap = image.frame_gap(image.displayed_frame);
                        image.loading_next_tick =
                            Some(Instant::now() + animation_delay_ms(gap));
                    }
                }
                self.reply(Some(image_id), quiet, true, "OK");
            }
            "a" => {
                if image_id == 0 || !self.images.contains_key(&image_id) {
                    self.reply(
                        if image_id == 0 { None } else { Some(image_id) },
                        quiet,
                        false,
                        "ENOENT:unknown image",
                    );
                    return None;
                }
                let now = Instant::now();
                let mut err: Option<&'static str> = None;
                if let Some(image) = self.images.get_mut(&image_id) {
                    let total = image.frame_count();
                    let c_idx = if let Some(c) = get_u32("c") {
                        if c == 0 {
                            err = Some("EINVAL:invalid frame");
                            None
                        } else if (c - 1) as usize >= total {
                            err = Some("ENOENT:unknown frame");
                            None
                        } else {
                            Some((c - 1) as usize)
                        }
                    } else {
                        None
                    };
                    if err.is_none() {
                        if let (Some(r), Some(z)) = (get_u32("r"), get_i32("z")) {
                            if r == 0 {
                                err = Some("ENOENT:unknown frame");
                            } else {
                                let idx = (r - 1) as usize;
                                if idx >= total {
                                    err = Some("ENOENT:unknown frame");
                                } else if idx == 0 {
                                    image.root_gap_ms = z.max(0) as u32;
                                } else {
                                    image.frames[idx - 1].gap_ms = z.max(0) as u32;
                                }
                            }
                        }
                    }
                    if err.is_none() {
                        if let Some(idx) = c_idx {
                            if !image.show_frame(idx) {
                                err = Some("ENOENT:unknown frame");
                            } else {
                                let gap = image.frame_gap(idx);
                                match image.anim_state.clone() {
                                    AnimState::Running { loops_left, .. } => {
                                        image.anim_state = AnimState::Running {
                                            current_frame: idx,
                                            next_tick: now + animation_delay_ms(gap),
                                            loops_left,
                                        };
                                    }
                                    AnimState::Loading => {
                                        image.loading_next_tick =
                                            Some(now + animation_delay_ms(gap));
                                    }
                                    AnimState::Stopped => {}
                                }
                            }
                        }
                    }
                    if err.is_none() {
                        match get("s").and_then(|v| v.parse::<u8>().ok()) {
                            Some(1) => {
                                image.anim_state = AnimState::Stopped;
                                image.loading_next_tick = None;
                            }
                            Some(2) => {
                                let idx = c_idx
                                    .unwrap_or(image.displayed_frame)
                                    .min(image.frame_count() - 1);
                                if idx != image.displayed_frame {
                                    image.show_frame(idx);
                                }
                                let gap = image.frame_gap(idx);
                                image.anim_state = AnimState::Loading;
                                image.loading_next_tick =
                                    Some(now + animation_delay_ms(gap));
                            }
                            Some(3) => {
                                let idx = c_idx
                                    .unwrap_or(image.displayed_frame)
                                    .min(image.frame_count() - 1);
                                if idx != image.displayed_frame {
                                    image.show_frame(idx);
                                }
                                let loops_left = match get_u32("v") {
                                    Some(v) if v > 1 => Some(v - 1),
                                    _ => None,
                                };
                                let gap = image.frame_gap(idx);
                                image.anim_state = AnimState::Running {
                                    current_frame: idx,
                                    next_tick: now + animation_delay_ms(gap),
                                    loops_left,
                                };
                                image.loading_next_tick = None;
                            }
                            Some(_) => {}
                            None => {}
                        }
                    }
                }
                if let Some(message) = err {
                    self.reply(Some(image_id), quiet, false, message);
                    return None;
                }
                self.reply(Some(image_id), quiet, true, "OK");
            }
            "c" => {
                if image_id == 0 || !self.images.contains_key(&image_id) {
                    self.reply(
                        if image_id == 0 { None } else { Some(image_id) },
                        quiet,
                        false,
                        "ENOENT:unknown image",
                    );
                    return None;
                }
                let (img_w, img_h) = {
                    let image = self.images.get(&image_id).unwrap();
                    (image.width, image.height)
                };
                let src_idx = get_u32("r").unwrap_or(1);
                let dst_idx = get_u32("c").unwrap_or(1);
                let w = get_u32("w").filter(|v| *v > 0).unwrap_or(img_w);
                let h = get_u32("h").filter(|v| *v > 0).unwrap_or(img_h);
                let sx = get_u32("X").unwrap_or(0);
                let sy = get_u32("Y").unwrap_or(0);
                let dx = get_u32("x").unwrap_or(0);
                let dy = get_u32("y").unwrap_or(0);
                let mode = (get_u32("C").unwrap_or(0) == 1) as u8;
                {
                    let total = self.images.get(&image_id).unwrap().frame_count() as u32;
                    if src_idx == 0 || dst_idx == 0 || src_idx > total || dst_idx > total {
                        self.reply(Some(image_id), quiet, false, "ENOENT:unknown frame");
                        return None;
                    }
                    if w == 0
                        || h == 0
                        || sx.checked_add(w).is_none_or(|v| v > img_w)
                        || sy.checked_add(h).is_none_or(|v| v > img_h)
                        || dx.checked_add(w).is_none_or(|v| v > img_w)
                        || dy.checked_add(h).is_none_or(|v| v > img_h)
                    {
                        self.reply(
                            Some(image_id),
                            quiet,
                            false,
                            "EINVAL:composition rectangle out of bounds",
                        );
                        return None;
                    }
                    let src_i = (src_idx - 1) as usize;
                    let dst_i = (dst_idx - 1) as usize;
                    if src_i == dst_i
                        && sx < dx.saturating_add(w)
                        && dx < sx.saturating_add(w)
                        && sy < dy.saturating_add(h)
                        && dy < sy.saturating_add(h)
                    {
                        self.reply(
                            Some(image_id),
                            quiet,
                            false,
                            "EINVAL:overlapping composition rectangles",
                        );
                        return None;
                    }
                }
                let src_i = (src_idx - 1) as usize;
                let dst_i = (dst_idx - 1) as usize;
                let image = self.images.get_mut(&image_id).unwrap();
                if dst_i != 0 && image.root_pixels.is_none() {
                    image.root_pixels = Some(image.pixels.clone());
                }
                let src_pixels = image.frame_pixels(src_i).unwrap().to_vec();
                if dst_i == 0 {
                    let updated = {
                        let dest = image.root_mut();
                        composite_rect(
                            dest,
                            img_w,
                            img_h,
                            &src_pixels,
                            img_w,
                            img_h,
                            sx,
                            sy,
                            dx,
                            dy,
                            w,
                            h,
                            mode,
                        );
                        dest.clone()
                    };
                    if image.displayed_frame == 0 {
                        image.pixels = updated;
                        image.generation = image.generation.wrapping_add(1).max(1);
                    }
                } else {
                    let updated = {
                        let dest = &mut image.frames[dst_i - 1].pixels;
                        composite_rect(
                            dest,
                            img_w,
                            img_h,
                            &src_pixels,
                            img_w,
                            img_h,
                            sx,
                            sy,
                            dx,
                            dy,
                            w,
                            h,
                            mode,
                        );
                        dest.clone()
                    };
                    if image.displayed_frame == dst_i {
                        image.pixels = updated;
                        image.generation = image.generation.wrapping_add(1).max(1);
                    }
                }
                self.reply(Some(image_id), quiet, true, "OK");
            }
            "d" => {
                let what = get("d").unwrap_or("a");
                self.delete(
                    what,
                    &get,
                    cursor,
                    abs_row,
                    cell_px,
                    alt_screen,
                    image_id,
                    image_number,
                );
                self.reply(
                    if image_id == 0 { None } else { Some(image_id) },
                    quiet,
                    true,
                    "OK",
                );
            }
            _ => {
                let id = if image_id == 0 { None } else { Some(image_id) };
                self.reply(id, quiet, false, "ENOTSUP:unsupported action");
            }
        }
        created.map(|((cols, rows), moved)| (cols, rows, moved))
    }

    fn insert_image(&mut self, id: u32, width: u32, height: u32, pixels: Vec<u8>) -> bool {
        let used = self.total_image_bytes(Some(id));
        if used.saturating_add(pixels.len()) > MAX_TOTAL_BYTES {
            return false;
        }
        self.next_generation += 1;
        self.images.insert(
            id,
            Image {
                id,
                width,
                height,
                generation: self.next_generation,
                pixels,
                frames: Vec::new(),
                anim_state: AnimState::Stopped,
                root_pixels: None,
                root_gap_ms: 100,
                displayed_frame: 0,
                loading_next_tick: None,
            },
        );
        self.prune_orphan_relatives();
        true
    }

    fn delete<'a>(
        &mut self,
        what: &str,
        get: &dyn Fn(&str) -> Option<&'a str>,
        cursor: (usize, usize),
        abs_row: u64,
        cell_px: (u32, u32),
        alt_screen: bool,
        image_id: u32,
        image_number: u32,
    ) {
        let parse_usize = |key: &str| -> Option<usize> {
            get(key).and_then(|v| v.parse::<usize>().ok())
        };
        let parse_u32_key = |key: &str| -> Option<u32> {
            get(key).and_then(|v| v.parse::<u32>().ok())
        };
        let base_abs = abs_row.saturating_sub(cursor.1 as u64);
        match what {
            "a" | "A" => {
                let mut affected = Vec::new();
                self.placements.retain(|p| {
                    if p.virtual_placeholder || p.alt_screen != alt_screen {
                        true
                    } else {
                        affected.push(p.image_id);
                        false
                    }
                });
                if what == "A" {
                    self.free_unused_for(&affected);
                }
            }
            "i" | "I" => {
                if image_id != 0 {
                    let pid = parse_u32_key("p").unwrap_or(0);
                    self.placements.retain(|p| {
                        !(p.image_id == image_id && (pid == 0 || p.placement_id == pid))
                    });
                    if what == "I"
                        && (pid == 0 || !self.placements.iter().any(|p| p.image_id == image_id))
                    {
                        self.images.remove(&image_id);
                    }
                }
            }
            "n" | "N" => {
                if let Some(&id) = self.number_to_id.get(&image_number) {
                    let pid = parse_u32_key("p").unwrap_or(0);
                    self.placements.retain(|p| {
                        !(p.image_id == id && (pid == 0 || p.placement_id == pid))
                    });
                    if what == "N"
                        && (pid == 0 || !self.placements.iter().any(|p| p.image_id == id))
                    {
                        self.images.remove(&id);
                    }
                }
            }
            "p" | "P" => {
                let mut affected = Vec::new();
                let x_key = parse_usize("x");
                let y_key = parse_usize("y");
                let target_id = if image_id != 0 {
                    Some(image_id)
                } else if image_number != 0 {
                    self.number_to_id.get(&image_number).copied()
                } else {
                    None
                };
                if x_key.is_none() && y_key.is_none() && target_id.is_some() {
                    let id = target_id.unwrap();
                    self.placements.retain(|p| {
                        if p.image_id == id
                            && !p.virtual_placeholder
                            && p.alt_screen == alt_screen
                        {
                            affected.push(p.image_id);
                            false
                        } else {
                            true
                        }
                    });
                } else {
                    let col = x_key.unwrap_or(1).saturating_sub(1);
                    let row = base_abs + y_key.unwrap_or(1).saturating_sub(1) as u64;
                    let images = &self.images;
                    self.placements.retain(|p| {
                        if p.virtual_placeholder || p.alt_screen != alt_screen {
                            return true;
                        }
                        if placement_intersects_cell(p, images, cell_px, col, row) {
                            affected.push(p.image_id);
                            false
                        } else {
                            true
                        }
                    });
                }
                if what == "P" {
                    self.free_unused_for(&affected);
                }
            }
            "q" | "Q" => {
                let col = parse_usize("x").unwrap_or(1).saturating_sub(1);
                let row = base_abs + parse_usize("y").unwrap_or(1).saturating_sub(1) as u64;
                let z_filter = get("z").and_then(|v| v.parse::<i32>().ok());
                let mut affected = Vec::new();
                let images = &self.images;
                self.placements.retain(|p| {
                    let same_z = z_filter.is_none_or(|z| p.z_index == z);
                    if !p.virtual_placeholder
                        && p.alt_screen == alt_screen
                        && same_z
                        && placement_intersects_cell(p, images, cell_px, col, row)
                    {
                        affected.push(p.image_id);
                        false
                    } else {
                        true
                    }
                });
                if what == "Q" {
                    self.free_unused_for(&affected);
                }
            }
            "r" | "R" => {
                let lo = parse_u32_key("x").unwrap_or(0);
                let hi = parse_u32_key("y").unwrap_or(u32::MAX);
                let mut affected = Vec::new();
                self.placements.retain(|p| {
                    if p.image_id >= lo && p.image_id <= hi {
                        affected.push(p.image_id);
                        false
                    } else {
                        true
                    }
                });
                if what == "R" {
                    self.images
                        .retain(|id, _| !(*id >= lo && *id <= hi));
                    self.prune_number_map();
                }
            }
            "x" | "X" => {
                let target = parse_usize("x").unwrap_or(1).saturating_sub(1);
                let mut affected = Vec::new();
                let images = &self.images;
                self.placements.retain(|p| {
                    if p.virtual_placeholder || p.alt_screen != alt_screen {
                        return true;
                    }
                    let (cell_x, _, cols, _) = placement_grid_rect(p, images, cell_px);
                    if target >= cell_x && target < cell_x.saturating_add(cols) {
                        affected.push(p.image_id);
                        false
                    } else {
                        true
                    }
                });
                if what == "X" {
                    self.free_unused_for(&affected);
                }
            }
            "y" | "Y" => {
                let target_abs =
                    base_abs + parse_usize("y").unwrap_or(1).saturating_sub(1) as u64;
                let mut affected = Vec::new();
                let images = &self.images;
                self.placements.retain(|p| {
                    if p.virtual_placeholder || p.alt_screen != alt_screen {
                        return true;
                    }
                    let (_, _, _, rows) = placement_grid_rect(p, images, cell_px);
                    if target_abs >= p.abs_row
                        && target_abs < p.abs_row.saturating_add(rows as u64)
                    {
                        affected.push(p.image_id);
                        false
                    } else {
                        true
                    }
                });
                if what == "Y" {
                    self.free_unused_for(&affected);
                }
            }
            "z" | "Z" => {
                let z = get("z").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
                let mut affected = Vec::new();
                self.placements.retain(|p| {
                    if !p.virtual_placeholder
                        && p.alt_screen == alt_screen
                        && p.z_index == z
                    {
                        affected.push(p.image_id);
                        false
                    } else {
                        true
                    }
                });
                if what == "Z" {
                    self.free_unused_for(&affected);
                }
            }
            "f" | "F" => {
                if image_id != 0 {
                    if let Some(image) = self.images.get_mut(&image_id) {
                        image.clear_animation();
                    }
                } else if image_number != 0 {
                    if let Some(&id) = self.number_to_id.get(&image_number) {
                        if let Some(image) = self.images.get_mut(&id) {
                            image.clear_animation();
                        }
                    }
                } else if what == "F" {
                    for image in self.images.values_mut() {
                        image.clear_animation();
                    }
                }
            }
            "c" | "C" => {
                let mut affected = Vec::new();
                let images = &self.images;
                self.placements.retain(|p| {
                    if !p.virtual_placeholder
                        && p.alt_screen == alt_screen
                        && placement_intersects_cell(p, images, cell_px, cursor.0, abs_row)
                    {
                        affected.push(p.image_id);
                        false
                    } else {
                        true
                    }
                });
                if what == "C" {
                    self.free_unused_for(&affected);
                }
            }
            _ => {}
        }
        self.prune_orphan_relatives();
    }

    fn free_unused_for(&mut self, candidates: &[u32]) {
        let used: HashSet<u32> = self.placements.iter().map(|p| p.image_id).collect();
        for id in candidates {
            if !used.contains(id) {
                self.images.remove(id);
            }
        }
        self.prune_number_map();
    }

    fn prune_orphan_relatives(&mut self) {
        loop {
            let pairs: HashSet<(u32, u32)> = self
                .placements
                .iter()
                .map(|p| (p.image_id, p.placement_id))
                .collect();
            let before = self.placements.len();
            let mut removed_images = Vec::new();
            self.placements.retain(|p| {
                if p.parent_image_id != 0
                    && !pairs.contains(&(p.parent_image_id, p.parent_placement_id))
                {
                    removed_images.push(p.image_id);
                    false
                } else {
                    true
                }
            });
            if self.placements.len() == before {
                break;
            }
            for id in removed_images {
                if !self.placements.iter().any(|p| p.image_id == id) {
                    self.images.remove(&id);
                }
            }
        }
        self.prune_number_map();
    }

    fn prune_number_map(&mut self) {
        let images = &self.images;
        self.number_to_id.retain(|_, id| images.contains_key(id));
    }

    fn validate_relative(
        &self,
        image_id: u32,
        placement_id: u32,
        params: &PlacementParams,
    ) -> Result<(), &'static str> {
        let has_parent = params.parent_image_id != 0 || params.parent_placement_id != 0;
        if !has_parent {
            return Ok(());
        }
        if params.virtual_placeholder {
            return Err("EINVAL:virtual placement cannot be relative");
        }
        if params.parent_image_id == 0 || params.parent_placement_id == 0 {
            return Err("ENOPARENT:parent placement not found");
        }
        let mut cur_img = params.parent_image_id;
        let mut cur_pid = params.parent_placement_id;
        let mut depth = 0usize;
        loop {
            if cur_img == image_id && cur_pid == placement_id {
                return Err("ECYCLE:relative placement cycle");
            }
            let Some(parent) = self
                .placements
                .iter()
                .rev()
                .find(|p| p.image_id == cur_img && p.placement_id == cur_pid)
            else {
                return Err("ENOPARENT:parent placement not found");
            };
            depth += 1;
            if depth > 64 {
                return Err("ETOODEEP:relative placement chain too deep");
            }
            if parent.parent_image_id == 0 && parent.parent_placement_id == 0 {
                break;
            }
            cur_img = parent.parent_image_id;
            cur_pid = parent.parent_placement_id;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn put_placement(
        &mut self,
        image_id: u32,
        placement_id: u32,
        cursor: (usize, usize),
        abs_row: u64,
        cell_px: (u32, u32),
        alt_screen: bool,
        params: PlacementParams,
    ) -> Result<(u32, u32), &'static str> {
        let pid = if placement_id != 0 {
            placement_id
        } else {
            self.next_placement_id()
        };
        self.validate_relative(image_id, pid, &params)?;
        let image = self.images.get(&image_id);
        let (w, h) = image.map(|img| (img.width, img.height)).unwrap_or((0, 0));
        let (cw, ch) = (cell_px.0.max(1), cell_px.1.max(1));
        let effective_cols = if params.cols > 0 {
            params.cols
        } else {
            w.div_ceil(cw).max(1)
        };
        let effective_rows = if params.rows > 0 {
            params.rows
        } else {
            h.div_ceil(ch).max(1)
        };
        let src_w = if params.src_w == 0 {
            w.saturating_sub(params.src_x)
        } else {
            params.src_w.min(w.saturating_sub(params.src_x))
        };
        let src_h = if params.src_h == 0 {
            h.saturating_sub(params.src_y)
        } else {
            params.src_h.min(h.saturating_sub(params.src_y))
        };
        if placement_id != 0 {
            self.placements
                .retain(|p| !(p.image_id == image_id && p.placement_id == pid));
        }
        if self.placements.len() >= MAX_PLACEMENTS {
            self.placements.remove(0);
        }
        self.placements.push(Placement {
            image_id,
            placement_id: pid,
            cell_x: cursor.0,
            cell_y: cursor.1,
            abs_row,
            x_offset: params.x_offset,
            y_offset: params.y_offset,
            cols: params.cols,
            rows: params.rows,
            src_x: params.src_x,
            src_y: params.src_y,
            src_w,
            src_h,
            z_index: params.z_index,
            cursor_moved: params.cursor_moved,
            alt_screen,
            parent_image_id: params.parent_image_id,
            parent_placement_id: params.parent_placement_id,
            rel_col_offset: params.rel_col_offset,
            rel_row_offset: params.rel_row_offset,
            virtual_placeholder: params.virtual_placeholder,
        });
        Ok((effective_cols, effective_rows))
    }
}

fn placement_intersects_cell(
    placement: &Placement,
    images: &HashMap<u32, Image>,
    cell_px: (u32, u32),
    col: usize,
    abs_row: u64,
) -> bool {
    let (cell_x, _, cols, rows) = placement_grid_rect(placement, images, cell_px);
    col >= cell_x
        && col < cell_x.saturating_add(cols)
        && abs_row >= placement.abs_row
        && abs_row < placement.abs_row.saturating_add(rows as u64)
}

fn placement_grid_rect(
    placement: &Placement,
    images: &HashMap<u32, Image>,
    cell_px: (u32, u32),
) -> (usize, usize, usize, usize) {
    let cw = cell_px.0.max(1);
    let ch = cell_px.1.max(1);
    let (w, h) = images
        .get(&placement.image_id)
        .map(|img| (img.width, img.height))
        .unwrap_or((0, 0));
    let cols = if placement.cols > 0 {
        placement.cols
    } else {
        w.div_ceil(cw).max(1)
    };
    let rows = if placement.rows > 0 {
        placement.rows
    } else {
        h.div_ceil(ch).max(1)
    };
    (
        placement.cell_x,
        placement.cell_y,
        cols as usize,
        rows as usize,
    )
}

#[allow(clippy::too_many_arguments)]
fn composite_rect(
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    src: &[u8],
    src_w: u32,
    src_h: u32,
    src_x: u32,
    src_y: u32,
    dst_x: u32,
    dst_y: u32,
    w: u32,
    h: u32,
    mode: u8,
) {
    let dst_w = dst_w as usize;
    let dst_h = dst_h as usize;
    let src_w = src_w as usize;
    let src_h = src_h as usize;
    let w = w as usize;
    let h = h as usize;
    if w == 0 || h == 0 {
        return;
    }
    let src_x = src_x as usize;
    let src_y = src_y as usize;
    let dst_x = dst_x as usize;
    let dst_y = dst_y as usize;
    if src_x + w > src_w || src_y + h > src_h || dst_x + w > dst_w || dst_y + h > dst_h {
        return;
    }
    if src.len() < src_w.saturating_mul(src_h).saturating_mul(4)
        || dst.len() < dst_w.saturating_mul(dst_h).saturating_mul(4)
    {
        return;
    }
    for fy in 0..h {
        for fx in 0..w {
            let si = ((src_y + fy) * src_w + (src_x + fx)) * 4;
            let di = ((dst_y + fy) * dst_w + (dst_x + fx)) * 4;
            if mode == 1 {
                dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
                continue;
            }
            let sa = src[si + 3] as u32;
            if sa == 0 {
                continue;
            }
            if sa == 255 {
                dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
                continue;
            }
            let da = dst[di + 3] as u32;
            let inv_sa = 255 - sa;
            let out_a = sa + (da * inv_sa + 127) / 255;
            if out_a == 0 {
                dst[di..di + 4].fill(0);
                continue;
            }
            let denom = 255 * out_a;
            for c in 0..3 {
                let num = src[si + c] as u32 * sa * 255
                    + dst[di + c] as u32 * da * inv_sa;
                dst[di + c] = ((num + denom / 2) / denom).min(255) as u8;
            }
            dst[di + 3] = out_a.min(255) as u8;
        }
    }
}

fn decode_base64_ws(input: &str) -> Result<Vec<u8>, &'static str> {
    let filtered: Vec<u8> = input
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    STANDARD
        .decode(&filtered)
        .map_err(|_| "EBADB64:invalid base64 payload")
}

fn decode_payload(
    control: &[(String, String)],
    payload: &str,
    resolver: Option<&(dyn Fn(&str) -> Option<PathBuf> + Send)>,
) -> Result<(u32, u32, Vec<u8>), &'static str> {
    let get = |key: &str| -> Option<&str> {
        control
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    let format = get("f")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(32);
    let transmit = get("t").unwrap_or("d");
    let compressed = get("o").is_some_and(|v| v == "z");
    let bytes = if transmit == "d" {
        decode_base64_ws(payload)?
    } else {
        let size_limit = get("S")
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|v| *v > 0);
        let offset = get("O").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        load_external_payload(transmit, payload, size_limit, offset, resolver)?
    };
    let bytes = if compressed {
        let mut decoder = ZlibDecoder::new(bytes.as_slice()).take((MAX_IMAGE_BYTES + 1) as u64);
        let mut decompressed = Vec::new();
        decoder
            .read_to_end(&mut decompressed)
            .map_err(|_| "EDECODE:invalid zlib payload")?;
        if decompressed.len() > MAX_IMAGE_BYTES {
            return Err("EFBIG:decompressed payload exceeds limit");
        }
        decompressed
    } else {
        bytes
    };
    match format {
        24 | 32 => decode_raw(&bytes, format, get("s"), get("v"))
            .ok_or("EDECODE:could not decode image"),
        100 => decode_png(&bytes).ok_or("EDECODE:could not decode image"),
        _ => Err("EDECODE:could not decode image"),
    }
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn lexical_normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(Path::new("/")),
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::Normal(part) => normalized.push(part),
        }
    }
    if normalized.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        normalized
    }
}

fn temp_host_roots() -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/tmp"), PathBuf::from("/dev/shm")];
    if let Some(tmpdir) = env_path("TMPDIR") {
        roots.push(tmpdir);
    }
    if let Some(guest_tmp) = env_path("DARKY_ANDROID_GUEST_TMP") {
        roots.push(guest_tmp.join("shm"));
        roots.push(guest_tmp.join("tmp"));
        roots.push(guest_tmp);
    }
    roots
}

fn allowed_host_roots() -> Vec<PathBuf> {
    let mut roots = temp_host_roots();
    roots.push(PathBuf::from("/root"));
    roots.push(PathBuf::from("/sdcard"));
    for key in ["HOME", "DARKY_ANDROID_GUEST_HOME"] {
        if let Some(path) = env_path(key) {
            roots.push(path);
        }
    }
    if let Some(rootfs) = env_path("DARKY_ANDROID_GUEST_ROOTFS") {
        roots.push(rootfs.join("root"));
    }
    roots
}

fn path_allowed_by_roots(path: &Path, roots: &[PathBuf], reject_hidden: bool) -> bool {
    let path = lexical_normalize(path);
    for root in roots {
        let lexical_root = lexical_normalize(root);
        let mut variants = vec![lexical_root.clone()];
        if let Ok(canonical_root) = fs::canonicalize(&lexical_root) {
            if canonical_root != lexical_root {
                variants.push(canonical_root);
            }
        }
        for root in variants {
            let Ok(relative) = path.strip_prefix(&root) else {
                continue;
            };
            if reject_hidden
                && relative.components().any(|component| match component {
                    std::path::Component::Normal(part) => {
                        part.to_string_lossy().starts_with('.')
                    }
                    _ => false,
                })
            {
                return false;
            }
            return true;
        }
    }
    false
}

fn allowed_host_path(path: &Path) -> bool {
    path_allowed_by_roots(path, &allowed_host_roots(), true)
}

fn allowed_temp_path(path: &Path) -> bool {
    path_allowed_by_roots(path, &temp_host_roots(), true)
}

fn path_contains_parent_dir(raw: &str) -> bool {
    raw.split('/').any(|part| part == "..")
}

fn load_external_payload(
    transmit: &str,
    b64_path: &str,
    size_limit: Option<usize>,
    offset: u64,
    resolver: Option<&(dyn Fn(&str) -> Option<PathBuf> + Send)>,
) -> Result<Vec<u8>, &'static str> {
    let raw_bytes = decode_base64_ws(b64_path).map_err(|_| "EBADB64:invalid path")?;
    let raw_str = std::str::from_utf8(&raw_bytes).map_err(|_| "EINVAL:non-utf8 path")?;
    if raw_str.contains('\0') {
        return Err("EINVAL:nul in path");
    }
    if path_contains_parent_dir(raw_str) {
        return Err(if transmit == "f" {
            "EPERM:path not allowed"
        } else {
            "EINVAL:invalid path"
        });
    }
    let guest_path = match transmit {
        "s" => {
            let name = raw_str.strip_prefix('/').unwrap_or(raw_str);
            if name.is_empty() || name.contains('/') || name.contains("..") {
                return Err("EINVAL:invalid shm name");
            }
            format!("/dev/shm/{name}")
        }
        "t" => {
            let filename = Path::new(raw_str)
                .file_name()
                .and_then(|name| name.to_str());
            if !filename.is_some_and(|name| name.contains("tty-graphics-protocol")) {
                return Err("EPERM:temp file must contain tty-graphics-protocol");
            }
            raw_str.to_string()
        }
        "f" => raw_str.to_string(),
        _ => return Err("ENOTSUP:unknown medium"),
    };
    let host_path = resolver
        .and_then(|f| f(&guest_path))
        .unwrap_or_else(|| PathBuf::from(&guest_path));
    if matches!(transmit, "t" | "s") {
        if transmit == "t" {
            let host_filename = host_path
                .file_name()
                .and_then(|name| name.to_str());
            if !host_filename.is_some_and(|name| name.contains("tty-graphics-protocol")) {
                return Err("EPERM:temp file must contain tty-graphics-protocol");
            }
        }
        if !allowed_temp_path(&host_path) {
            return Err("EPERM:path not allowed");
        }
    } else if transmit == "f" && !allowed_host_path(&host_path) {
        return Err("EPERM:path not allowed");
    }
    // Reject symlinks before canonicalizing or opening; cleanup must never
    // follow a link to delete its target.
    match fs::symlink_metadata(&host_path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err("EPERM:symlinks not allowed");
        }
        Ok(_) => {}
        Err(_) if matches!(transmit, "t" | "s") => {
            return Err("ENOENT:file not found");
        }
        Err(_) => {}
    }
    let canonical = fs::canonicalize(&host_path).map_err(|_| "ENOENT:file not found")?;
    let allowed = if matches!(transmit, "t" | "s") {
        allowed_temp_path(&canonical)
    } else {
        allowed_host_path(&canonical)
    };
    if !allowed {
        return Err("EPERM:path not allowed");
    }
    let meta = fs::metadata(&canonical).map_err(|_| "ENOENT:file not found")?;
    if !meta.is_file() {
        return Err("EINVAL:not a regular file");
    }
    let mut file = fs::File::open(&canonical).map_err(|_| "EACCES:cannot open")?;
    if offset > 0 {
        file.seek(SeekFrom::Start(offset))
            .map_err(|_| "EIO:seek failed")?;
    }
    let max_read = size_limit.unwrap_or(MAX_IMAGE_BYTES).min(MAX_IMAGE_BYTES);
    let mut buf = Vec::new();
    file.take((max_read as u64).saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|_| "EIO:read failed")?;
    if buf.len() > max_read {
        return Err("EFBIG:file exceeds limit");
    }
    if matches!(transmit, "t" | "s") {
        // Only unlink the path we validated; never resolve and delete a
        // separate canonical target.
        let _ = fs::remove_file(&host_path);
    }
    Ok(buf)
}

fn decode_raw(
    bytes: &[u8],
    format: u32,
    width: Option<&str>,
    height: Option<&str>,
) -> Option<(u32, u32, Vec<u8>)> {
    let w: u32 = width?.parse().ok()?;
    let h: u32 = height?.parse().ok()?;
    if w == 0 || h == 0 || w > MAX_IMAGE_DIM || h > MAX_IMAGE_DIM {
        return None;
    }
    let pixels = (w as usize).checked_mul(h as usize)?;
    let rgba_bytes = pixels.checked_mul(4)?;
    let expected = pixels.checked_mul(if format == 24 { 3 } else { 4 })?;
    if rgba_bytes > MAX_IMAGE_BYTES || bytes.len() != expected {
        return None;
    }
    let mut rgba = Vec::with_capacity(rgba_bytes);
    if format == 24 {
        for chunk in bytes.as_chunks::<3>().0 {
            rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
        }
    } else {
        rgba.extend_from_slice(bytes);
    }
    Some((w, h, rgba))
}

fn decode_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new_with_limits(
        Cursor::new(bytes),
        png::Limits {
            bytes: MAX_IMAGE_BYTES,
        },
    );
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    {
        let hdr = reader.info();
        if hdr.width == 0
            || hdr.height == 0
            || hdr.width > MAX_IMAGE_DIM
            || hdr.height > MAX_IMAGE_DIM
        {
            return None;
        }
        let est_rgba = (hdr.width as usize)
            .checked_mul(hdr.height as usize)?
            .checked_mul(4)?;
        if est_rgba > MAX_IMAGE_BYTES {
            return None;
        }
    }
    if reader.output_buffer_size() > MAX_IMAGE_BYTES {
        return None;
    }
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let data = &buf[..info.buffer_size()];
    let pixels = (info.width as usize).checked_mul(info.height as usize)?;
    let rgba_bytes = pixels.checked_mul(4)?;
    if rgba_bytes > MAX_IMAGE_BYTES {
        return None;
    }
    let mut rgba = Vec::with_capacity(rgba_bytes);
    match info.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(data),
        png::ColorType::Rgb => {
            for chunk in data.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for chunk in data.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in data {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        png::ColorType::Indexed => return None,
    }
    if rgba.len() != rgba_bytes {
        return None;
    }
    Some((info.width, info.height, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(bytes: usize) -> AnimationFrame {
        AnimationFrame {
            pixels: vec![0; bytes],
            gap_ms: 100,
            x: 0,
            y: 0,
            w: 1,
            h: 1,
            compose_mode: 0,
        }
    }

    fn image(id: u32, pixels: usize, root: Option<usize>, frames: &[usize]) -> Image {
        Image {
            id,
            width: 1,
            height: 1,
            generation: 1,
            pixels: vec![0; pixels],
            frames: frames.iter().map(|&bytes| frame(bytes)).collect(),
            anim_state: AnimState::Stopped,
            root_pixels: root.map(|bytes| vec![0; bytes]),
            root_gap_ms: 100,
            displayed_frame: 0,
            loading_next_tick: None,
        }
    }

    #[test]
    fn total_image_bytes_counts_pixels_root_and_animation_frames() {
        let first = image(1, 10, Some(20), &[30, 40]);
        assert_eq!(first.total_bytes(), 100);
        let second = image(2, 5, None, &[7]);
        assert_eq!(second.total_bytes(), 12);

        let mut graphics = KittyGraphics::new();
        graphics.images.insert(1, first);
        graphics.images.insert(2, second);
        assert_eq!(graphics.total_image_bytes(None), 112);
        assert_eq!(graphics.total_image_bytes(Some(1)), 12);
        assert_eq!(graphics.total_image_bytes(Some(2)), 100);
    }

    #[test]
    fn animation_frame_quota_rejects_frames_over_the_total_cap() {
        // Without eviction, a frame that pushes the store past MAX_TOTAL_BYTES
        // must be rejected.
        assert!(frame_quota_exceeded(MAX_TOTAL_BYTES - 10, 0, 11));
        assert!(frame_quota_exceeded(0, 0, MAX_IMAGE_BYTES + 1));
        assert!(!frame_quota_exceeded(MAX_TOTAL_BYTES - 10, 0, 10));
        // When the animation ring is full, the evicted oldest frame is removed
        // before the new frame is admitted.
        assert!(!frame_quota_exceeded(MAX_TOTAL_BYTES, 64, 64));
        assert!(frame_quota_exceeded(MAX_TOTAL_BYTES, 64, 65));
        assert_eq!(
            frame_quota_error(MAX_TOTAL_BYTES - 10, 0, 11),
            Some("ENOSPC:frame quota exceeded")
        );
        assert_eq!(frame_quota_error(MAX_TOTAL_BYTES - 10, 0, 10), None);
    }

    #[test]
    fn placement_reply_with_id_and_placement_does_not_duplicate_image_id() {
        let mut graphics = KittyGraphics::new();
        graphics.handle_apc(b"Ga=t,f=24,s=2,v=1,i=1;/wAAAP8A", (0, 0), 0, (10, 10), false);
        graphics.responses.clear();
        graphics.handle_apc(b"Ga=p,i=1,p=2;", (0, 0), 0, (10, 10), false);
        assert_eq!(
            graphics.responses.concat(),
            b"\x1b_Gi=1,p=2;OK\x1b\\"
        );
    }

    #[test]
    fn chunked_quiet_mode_from_first_chunk_suppresses_reply() {
        let mut graphics = KittyGraphics::new();
        graphics.handle_apc(b"Ga=q,i=1,q=1,m=1;", (0, 0), 0, (10, 10), false);
        assert!(graphics.responses.is_empty());
        graphics.handle_apc(b"Gm=0;", (0, 0), 0, (10, 10), false);
        assert!(
            graphics.responses.is_empty(),
            "quiet=1 from first chunk should suppress final OK reply"
        );
    }

    fn unique_temp_entry(tag: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "darky-kitty-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        path
    }

    fn encoded(path: &Path) -> String {
        STANDARD.encode(path.to_string_lossy().as_bytes())
    }

    #[test]
    fn kitty_temp_payload_requires_marker_in_last_component_and_temp_root() {
        let dir = unique_temp_entry("tty-graphics-protocol-dir");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("payload.bin");
        fs::write(&file, [1u8, 2, 3]).unwrap();
        // Marker only in a parent directory name is not enough.
        assert_eq!(
            load_external_payload("t", &encoded(&file), None, 0, None),
            Err("EPERM:temp file must contain tty-graphics-protocol")
        );
        assert!(file.exists());

        let outside = Path::new("/root/tty-graphics-protocol-outside");
        assert_eq!(
            load_external_payload("t", &encoded(outside), None, 0, None),
            Err("EPERM:path not allowed")
        );
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join("tty-graphics-protocol-home"));
        if let Some(home) = home {
            assert_eq!(
                load_external_payload("t", &encoded(&home), None, 0, None),
                Err("EPERM:path not allowed")
            );
        }
        let _ = fs::remove_dir_all(&dir);

        let ok = unique_temp_entry("tty-graphics-protocol-ok");
        fs::write(&ok, [4u8, 5, 6]).unwrap();
        assert_eq!(
            load_external_payload("t", &encoded(&ok), None, 0, None),
            Ok(vec![4, 5, 6])
        );
        assert!(!ok.exists());
    }

    #[cfg(unix)]
    #[test]
    fn kitty_temp_payload_rejects_symlink_without_deleting_target() {
        let target = unique_temp_entry("symlink-target");
        let link = unique_temp_entry("tty-graphics-protocol-link");
        fs::write(&target, [9u8, 8, 7]).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(
            load_external_payload("t", &encoded(&link), None, 0, None),
            Err("EPERM:symlinks not allowed")
        );
        assert!(target.exists(), "symlink target must never be removed");
        assert!(fs::symlink_metadata(&link).is_ok());
        let _ = fs::remove_file(&target);
        let _ = fs::remove_file(&link);
    }

    #[test]
    fn kitty_regular_payload_rejects_hidden_paths_before_existence_check() {
        let hidden_missing = std::env::temp_dir().join(".darky-kitty-hidden-missing");
        assert_eq!(
            load_external_payload("f", &encoded(&hidden_missing), None, 0, None),
            Err("EPERM:path not allowed")
        );
        let visible_missing = unique_temp_entry("missing");
        assert_eq!(
            load_external_payload("f", &encoded(&visible_missing), None, 0, None),
            Err("ENOENT:file not found")
        );

        let hidden_dir = unique_temp_entry("hidden-dir");
        fs::create_dir_all(&hidden_dir).unwrap();
        let hidden_file = hidden_dir.join(".secret");
        fs::write(&hidden_file, [1u8]).unwrap();
        assert_eq!(
            load_external_payload("f", &encoded(&hidden_file), None, 0, None),
            Err("EPERM:path not allowed")
        );
        assert!(hidden_file.exists());
        let _ = fs::remove_dir_all(&hidden_dir);

        // Existing and non-existing paths outside allowlisted roots get the
        // same uniform EPERM before any size or existence oracle.
        let outside_existing = Path::new("/etc/hosts");
        let outside_missing = Path::new("/etc/darky-definitely-missing");
        assert_eq!(
            load_external_payload("f", &encoded(outside_existing), None, 0, None),
            Err("EPERM:path not allowed")
        );
        assert_eq!(
            load_external_payload("f", &encoded(outside_missing), None, 0, None),
            Err("EPERM:path not allowed")
        );
        let traversal = Path::new("/tmp/../etc/passwd");
        assert_eq!(
            load_external_payload("f", &encoded(traversal), None, 0, None),
            Err("EPERM:path not allowed")
        );
    }
}
