//! RGBA framebuffer and clamped dirty-rectangle publication for RDP.

use darky_display::{DamageRect, DisplayFrame, FrameStore};
use ironrdp_pdu::geometry::InclusiveRectangle;
use ironrdp_session::image::DecodedImage;

/// CPU-side RGBA8 framebuffer mirroring IronRDP's decoded image.
pub struct RdpFramebuffer {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl RdpFramebuffer {
    pub fn new(width: u32, height: u32) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let mut rgba = vec![0u8; width as usize * height as usize * 4];
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        Self {
            width,
            height,
            rgba,
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn snapshot(&self) -> DisplayFrame {
        let mut frame = DisplayFrame::new(self.width, self.height);
        frame.rgba = self.rgba.clone();
        frame.damage = vec![DamageRect::full(self.width, self.height)];
        frame
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
        self.rgba.clear();
        self.rgba
            .resize(self.width as usize * self.height as usize * 4, 0);
        for pixel in self.rgba.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
    }

    /// Copy pixels from a decoded IronRDP image into this RGBA framebuffer.
    ///
    /// When `region` is `None` (or the image size changed), the whole image is
    /// copied and full-frame damage is returned. Otherwise only the clamped
    /// rectangle is copied and returned as damage.
    pub fn apply_image(&mut self, image: &DecodedImage, region: Option<InclusiveRectangle>) -> Vec<DamageRect> {
        self.apply_rgba32(image.data(), image.width(), image.height(), region)
    }

    /// Copy pixels from tightly packed 4-byte RGB(A) source data.
    pub fn apply_rgba32(
        &mut self,
        data: &[u8],
        width: u16,
        height: u16,
        region: Option<InclusiveRectangle>,
    ) -> Vec<DamageRect> {
        let width = u32::from(width);
        let height = u32::from(height);
        let resized = width != self.width || height != self.height;
        if resized {
            self.resize(width, height);
        }
        if resized || region.is_none() {
            self.copy_rect(data, width, height, 0, 0, width, height);
            return vec![DamageRect::full(self.width, self.height)];
        }
        let Some(rect) = region else {
            return Vec::new();
        };
        let Some(damage) = inclusive_to_damage(rect, width, height) else {
            return Vec::new();
        };
        self.copy_rect(
            data,
            width,
            height,
            damage.x,
            damage.y,
            damage.x + damage.width,
            damage.y + damage.height,
        );
        vec![damage]
    }

    #[allow(clippy::too_many_arguments)]
    fn copy_rect(
        &mut self,
        src: &[u8],
        src_width: u32,
        src_height: u32,
        x0: u32,
        y0: u32,
        x1: u32,
        y1: u32,
    ) {
        let (Ok(dst_width), Ok(src_stride)) = (usize::try_from(self.width), usize::try_from(src_width)) else {
            return;
        };
        let dst_stride = dst_width.saturating_mul(4);
        let src_stride = src_stride.saturating_mul(4);
        let x1 = x1.min(self.width).min(src_width);
        let y1 = y1.min(self.height).min(src_height);
        let x0 = x0.min(x1);
        let y0 = y0.min(y1);
        for y in y0..y1 {
            let Ok(row) = usize::try_from(y) else {
                continue;
            };
            for x in x0..x1 {
                let Ok(col) = usize::try_from(x) else {
                    continue;
                };
                let Some(src_offset) = row
                    .checked_mul(src_stride)
                    .and_then(|base| base.checked_add(col.saturating_mul(4)))
                else {
                    continue;
                };
                let Some(pixel) = src.get(src_offset..src_offset + 4) else {
                    continue;
                };
                let Some(dst_offset) = row
                    .checked_mul(dst_stride)
                    .and_then(|base| base.checked_add(col.saturating_mul(4)))
                else {
                    continue;
                };
                let Some(dst) = self.rgba.get_mut(dst_offset..dst_offset + 4) else {
                    continue;
                };
                dst[0] = pixel[0];
                dst[1] = pixel[1];
                dst[2] = pixel[2];
                dst[3] = 255;
            }
        }
    }

    /// Publish the current pixels and damage into the shared frame store.
    pub fn publish(&self, store: &FrameStore, damage: Vec<DamageRect>) {
        store.publish(self.rgba.clone(), self.width, self.height, damage);
    }
}

/// Convert an inclusive IronRDP rectangle into a clamped [`DamageRect`].
///
/// Returns `None` when the rectangle is empty or lies entirely outside the
/// `width x height` framebuffer.
pub fn inclusive_to_damage(rect: InclusiveRectangle, width: u32, height: u32) -> Option<DamageRect> {
    if width == 0 || height == 0 {
        return None;
    }
    let left = u32::from(rect.left);
    let top = u32::from(rect.top);
    let right = u32::from(rect.right).saturating_add(1);
    let bottom = u32::from(rect.bottom).saturating_add(1);
    if right <= left || bottom <= top {
        return None;
    }
    let x0 = left.min(width);
    let y0 = top.min(height);
    let x1 = right.min(width);
    let y1 = bottom.min(height);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(DamageRect::new(x0, y0, x1 - x0, y1 - y0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use darky_display::DamageRect;

    fn pattern_data(width: u16, height: u16) -> Vec<u8> {
        let len = usize::from(width) * usize::from(height) * 4;
        let mut data = vec![0u8; len];
        for (index, pixel) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let value = index as u8;
            pixel.copy_from_slice(&[value, value.wrapping_add(1), value.wrapping_add(2), 0]);
        }
        data
    }

    #[test]
    fn inclusive_to_damage_clamps_out_of_bounds_rects() {
        let rect = InclusiveRectangle {
            left: 6,
            top: 7,
            right: 20,
            bottom: 30,
        };
        assert_eq!(
            inclusive_to_damage(rect, 10, 10),
            Some(DamageRect::new(6, 7, 4, 3))
        );
        let outside = InclusiveRectangle {
            left: 10,
            top: 0,
            right: 20,
            bottom: 5,
        };
        assert_eq!(inclusive_to_damage(outside, 10, 10), None);
        let degenerate = InclusiveRectangle {
            left: 5,
            top: 5,
            right: 2,
            bottom: 8,
        };
        assert_eq!(inclusive_to_damage(degenerate, 10, 10), None);
    }

    #[test]
    fn framebuffer_copies_rgb_and_publishes_clamped_damage() {
        let data = pattern_data(4, 4);
        let mut framebuffer = RdpFramebuffer::new(4, 4);
        let store = FrameStore::new(4, 4);
        store.mark_presented();
        let damage = framebuffer.apply_rgba32(
            &data,
            4,
            4,
            Some(InclusiveRectangle {
                left: 3,
                top: 2,
                right: 9,
                bottom: 9,
            }),
        );
        assert_eq!(damage, vec![DamageRect::new(3, 2, 1, 2)]);
        framebuffer.publish(&store, damage);
        let frame = store.snapshot();
        // Pixel (3,2) is index 2*4 + 3 = 11 in the 4x4 image.
        assert_eq!(frame.pixel(3, 2), Some([11, 12, 13, 255]));
        assert_eq!(frame.damage, vec![DamageRect::new(3, 2, 1, 2)]);
    }

    #[test]
    fn framebuffer_resizes_and_publishes_full_frame() {
        let mut framebuffer = RdpFramebuffer::new(4, 4);
        let store = FrameStore::new(4, 4);
        store.mark_presented();
        let data = pattern_data(8, 6);
        let damage = framebuffer.apply_rgba32(
            &data,
            8,
            6,
            Some(InclusiveRectangle {
                left: 7,
                top: 5,
                right: 7,
                bottom: 5,
            }),
        );
        assert_eq!(damage, vec![DamageRect::full(8, 6)]);
        framebuffer.publish(&store, damage);
        let frame = store.snapshot();
        assert_eq!((frame.width, frame.height), (8, 6));
        // Pixel (7,5) is index 5*8 + 7 = 47.
        assert_eq!(frame.pixel(7, 5), Some([47, 48, 49, 255]));
        assert_eq!(frame.pixel(0, 0), Some([0, 1, 2, 255]));
        assert_eq!(frame.damage, vec![DamageRect::full(8, 6)]);
    }

    #[test]
    fn framebuffer_full_update_copies_all_pixels() {
        let data = pattern_data(2, 2);
        let mut framebuffer = RdpFramebuffer::new(2, 2);
        let damage = framebuffer.apply_rgba32(&data, 2, 2, None);
        assert_eq!(damage, vec![DamageRect::full(2, 2)]);
        assert_eq!(&framebuffer.rgba()[0..4], &[0, 1, 2, 255]);
        assert_eq!(&framebuffer.rgba()[12..16], &[3, 4, 5, 255]);
        let snapshot = framebuffer.snapshot();
        assert_eq!(snapshot.pixel(1, 1), Some([3, 4, 5, 255]));
    }
}
