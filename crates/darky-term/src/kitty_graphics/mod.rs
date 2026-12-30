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

fn frame_quota_error(
    current_total: usize,
    evicted: usize,
    frame_len: usize,
) -> Option<&'static str> {
    frame_quota_exceeded(current_total, evicted, frame_len).then_some("ENOSPC:frame quota exceeded")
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

pub type PathResolver = dyn Fn(&str) -> Option<PathBuf> + Send;

#[derive(Default)]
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
    pub path_resolver: Option<Box<PathResolver>>,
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

    #[allow(clippy::too_many_arguments)]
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
        let parse_usize =
            |key: &str| -> Option<usize> { get(key).and_then(|v| v.parse::<usize>().ok()) };
        let parse_u32_key =
            |key: &str| -> Option<u32> { get(key).and_then(|v| v.parse::<u32>().ok()) };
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
                    self.placements
                        .retain(|p| !(p.image_id == id && (pid == 0 || p.placement_id == pid)));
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
                if let Some(id) = target_id.filter(|_| x_key.is_none() && y_key.is_none()) {
                    self.placements.retain(|p| {
                        if p.image_id == id && !p.virtual_placeholder && p.alt_screen == alt_screen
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
                    self.images.retain(|id, _| !(*id >= lo && *id <= hi));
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
                let target_abs = base_abs + parse_usize("y").unwrap_or(1).saturating_sub(1) as u64;
                let mut affected = Vec::new();
                let images = &self.images;
                self.placements.retain(|p| {
                    if p.virtual_placeholder || p.alt_screen != alt_screen {
                        return true;
                    }
                    let (_, _, _, rows) = placement_grid_rect(p, images, cell_px);
                    if target_abs >= p.abs_row && target_abs < p.abs_row.saturating_add(rows as u64)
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
                    if !p.virtual_placeholder && p.alt_screen == alt_screen && p.z_index == z {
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

mod apc;
mod util;
use util::*;

#[cfg(test)]
mod tests;
