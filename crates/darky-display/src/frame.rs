//! CPU-side display framebuffer snapshots shared with `darky-app`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Dirty rectangle in framebuffer pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct DamageRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl DamageRect {
    pub fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn right(&self) -> u32 {
        self.x.saturating_add(self.width)
    }

    pub fn bottom(&self) -> u32 {
        self.y.saturating_add(self.height)
    }

    /// Clip to a `width x height` framebuffer, returning `None` if empty.
    pub fn clip(&self, width: u32, height: u32) -> Option<Self> {
        if self.is_empty() || width == 0 || height == 0 {
            return None;
        }
        let x0 = self.x.min(width);
        let y0 = self.y.min(height);
        let x1 = self.right().min(width);
        let y1 = self.bottom().min(height);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        Some(Self::new(x0, y0, x1 - x0, y1 - y0))
    }

    pub fn intersects(&self, other: &DamageRect) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// Bounding box union of two damage rectangles.
    pub fn union(&self, other: &DamageRect) -> Self {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        let x0 = self.x.min(other.x);
        let y0 = self.y.min(other.y);
        let x1 = self.right().max(other.right());
        let y1 = self.bottom().max(other.bottom());
        Self::new(x0, y0, x1 - x0, y1 - y0)
    }
}

/// Add `rect` to an accumulated damage list, merging overlapping rectangles
/// to keep the list small enough for partial texture uploads.
pub fn accumulate_damage(list: &mut Vec<DamageRect>, rect: DamageRect) {
    if rect.is_empty() {
        return;
    }
    let mut merged = rect;
    let mut index = 0;
    while index < list.len() {
        if list[index].intersects(&merged) {
            merged = list[index].union(&merged);
            list.swap_remove(index);
        } else {
            index += 1;
        }
    }
    list.push(merged);
}

/// Immutable snapshot of the composited output.
#[derive(Clone, Debug)]
pub struct DisplayFrame {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 pixels (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
    /// Monotonic generation counter incremented on every published commit.
    pub generation: u64,
    /// Damage accumulated since the client app last presented this frame.
    pub damage: Vec<DamageRect>,
}

impl DisplayFrame {
    pub fn new(width: u32, height: u32) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let mut rgba = vec![0u8; width as usize * height as usize * 4];
        for pixel in rgba.chunks_mut(4) {
            pixel[3] = 255;
        }
        let damage = vec![DamageRect::full(width, height)];
        Self {
            width,
            height,
            rgba,
            generation: 0,
            damage,
        }
    }

    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = ((y * self.width + x) * 4) as usize;
        let pixel = self.rgba.get(offset..offset + 4)?;
        Some([pixel[0], pixel[1], pixel[2], pixel[3]])
    }
}

struct FrameInner {
    frame: Arc<DisplayFrame>,
    generation: u64,
}

/// Double-buffered frame slot: the compositor publishes new immutable
/// snapshots while `darky-app` clones the current `Arc` without blocking on
/// pixel copies.
pub struct FrameStore {
    inner: Mutex<FrameInner>,
    generation: AtomicU64,
}

impl FrameStore {
    pub fn new(width: u32, height: u32) -> Self {
        let frame = DisplayFrame::new(width, height);
        Self {
            inner: Mutex::new(FrameInner {
                frame: Arc::new(frame),
                generation: 0,
            }),
            generation: AtomicU64::new(0),
        }
    }

    pub fn snapshot(&self) -> Arc<DisplayFrame> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .frame
            .clone()
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn size(&self) -> (u32, u32) {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (guard.frame.width, guard.frame.height)
    }

    /// Publish `rgba` as a new generation, accumulating `damage` on top of
    /// damage that has not been presented yet.
    pub fn publish(&self, rgba: Vec<u8>, width: u32, height: u32, damage: Vec<DamageRect>) {
        let width = width.max(1);
        let height = height.max(1);
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let next_generation = guard.generation.saturating_add(1);
        let mut accumulated = guard.frame.damage.clone();
        for rect in damage {
            if let Some(clipped) = rect.clip(width, height) {
                accumulate_damage(&mut accumulated, clipped);
            }
        }
        *guard = FrameInner {
            frame: Arc::new(DisplayFrame {
                width,
                height,
                rgba,
                generation: next_generation,
                damage: accumulated,
            }),
            generation: next_generation,
        };
        self.generation.store(next_generation, Ordering::Release);
    }

    /// Clear the accumulated damage list after `darky-app` presented the
    /// frame. The pixel snapshot keeps its generation.
    pub fn clear_damage(&self) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.frame.damage.is_empty() {
            return;
        }
        let old = guard.frame.clone();
        guard.frame = Arc::new(DisplayFrame {
            width: old.width,
            height: old.height,
            rgba: old.rgba.clone(),
            generation: old.generation,
            damage: Vec::new(),
        });
    }

    pub fn mark_presented(&self) {
        self.clear_damage();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_rects_clip_and_merge() {
        let r = DamageRect::new(5, 5, 20, 20);
        assert_eq!(r.clip(10, 10), Some(DamageRect::new(5, 5, 5, 5)));
        assert_eq!(DamageRect::new(10, 0, 1, 1).clip(10, 10), None);
        assert_eq!(DamageRect::new(0, 0, 0, 4).clip(10, 10), None);

        let mut list = Vec::new();
        accumulate_damage(&mut list, DamageRect::new(0, 0, 4, 4));
        accumulate_damage(&mut list, DamageRect::new(3, 3, 4, 4));
        assert_eq!(list, vec![DamageRect::new(0, 0, 7, 7)]);
        accumulate_damage(&mut list, DamageRect::new(20, 20, 2, 2));
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn frame_store_accumulates_pending_damage_until_presented() {
        let store = FrameStore::new(8, 8);
        assert_eq!(store.generation(), 0);
        let initial = store.snapshot();
        assert_eq!(initial.width, 8);
        assert_eq!(initial.pixel(0, 0), Some([0, 0, 0, 255]));
        // Initial clear damage is full-frame, then presented.
        assert_eq!(initial.damage, vec![DamageRect::full(8, 8)]);
        store.mark_presented();

        let mut pixels = vec![0u8; 8 * 8 * 4];
        pixels[0..4].copy_from_slice(&[10, 20, 30, 255]);
        store.publish(pixels.clone(), 8, 8, vec![DamageRect::new(0, 0, 1, 1)]);
        assert_eq!(store.generation(), 1);
        store.publish(pixels, 8, 8, vec![DamageRect::new(4, 4, 2, 2)]);
        let frame = store.snapshot();
        assert_eq!(frame.generation, 2);
        assert_eq!(frame.pixel(0, 0), Some([10, 20, 30, 255]));
        // Both commits' damage is still present because the app has not
        // presented yet.
        assert!(frame.damage.contains(&DamageRect::new(0, 0, 1, 1)));
        assert!(frame.damage.contains(&DamageRect::new(4, 4, 2, 2)));
        assert_eq!(frame.damage.len(), 2);
        store.mark_presented();
        assert!(store.snapshot().damage.is_empty());
        assert_eq!(store.snapshot().generation, 2);
    }
}
