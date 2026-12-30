//! Pure geometry for placing the embedded Wayland display inside a pane.
//!
//! The local display framebuffer is a fixed-size RGBA image. In a pane it is
//! aspect-fitted, optionally zoomed and panned, and drawn pixel-snapped so
//! unscaled guest surfaces stay crisp. All math lives here so GPU rendering
//! and pointer/touch input share the exact same coordinate transform.

/// Smallest and largest supported display zoom factors.
pub const MIN_DISPLAY_ZOOM: f32 = 1.0;
pub const MAX_DISPLAY_ZOOM: f32 = 8.0;

/// Whether `zoom` is finite and within the supported range.
pub fn clamp_display_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(MIN_DISPLAY_ZOOM, MAX_DISPLAY_ZOOM)
    } else {
        MIN_DISPLAY_ZOOM
    }
}

fn valid_pane(pane: [f32; 4]) -> bool {
    pane.iter().all(|v| v.is_finite()) && pane[2] > 0.0 && pane[3] > 0.0
}

/// Uniform scale that contains a `src_w x src_h` image in a `pane_w x pane_h`
/// viewport at zoom 1.
pub fn display_fit_scale(src_w: u32, src_h: u32, pane_w: f32, pane_h: f32) -> f32 {
    if src_w == 0
        || src_h == 0
        || !pane_w.is_finite()
        || pane_w <= 0.0
        || !pane_h.is_finite()
        || pane_h <= 0.0
    {
        return 0.0;
    }
    (pane_w / src_w as f32).min(pane_h / src_h as f32)
}

/// Viewport state for a display pane: zoom factor and the normalised source
/// coordinate `(0..1, 0..1)` kept at the centre of the pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayViewport {
    pub zoom: f32,
    pub center: [f32; 2],
}

impl Default for DisplayViewport {
    fn default() -> Self {
        Self::new()
    }
}

impl DisplayViewport {
    pub fn new() -> Self {
        Self {
            zoom: 1.0,
            center: [0.5, 0.5],
        }
    }

    pub fn is_default(&self) -> bool {
        (self.zoom - 1.0).abs() < 1e-4
            && (self.center[0] - 0.5).abs() < 1e-4
            && (self.center[1] - 0.5).abs() < 1e-4
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = clamp_display_zoom(zoom);
    }

    pub fn zoom_by(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.zoom = clamp_display_zoom(self.zoom * factor);
        }
    }

    /// Clamp zoom and centre so the viewport never shows past the source
    /// image beyond its fit rectangle.
    pub fn clamp(&mut self, src_w: u32, src_h: u32, pane: [f32; 4]) {
        self.zoom = clamp_display_zoom(self.zoom);
        if src_w == 0 || src_h == 0 || !valid_pane(pane) {
            self.center = [0.5, 0.5];
            return;
        }
        let this = *self;
        self.center = clamp_display_center(this.center, self.zoom, src_w, src_h, pane);
    }

    /// Pan by a screen-space delta (physical pixels). Dragging content right
    /// moves the viewport centre left in source coordinates.
    pub fn pan_screen(&mut self, dx: f32, dy: f32, src_w: u32, src_h: u32, pane: [f32; 4]) {
        let Some(geometry) = display_geometry(src_w, src_h, pane, *self) else {
            return;
        };
        if geometry.rect[2] > 0.0 && geometry.rect[3] > 0.0 && dx.is_finite() && dy.is_finite() {
            self.center[0] -= dx / geometry.rect[2];
            self.center[1] -= dy / geometry.rect[3];
        }
        self.clamp(src_w, src_h, pane);
    }

    /// Multiply zoom by `factor`, keeping the source pixel under `anchor`
    /// (screen coordinates) fixed under the fingers.
    pub fn zoom_around(
        &mut self,
        factor: f32,
        anchor: [f32; 2],
        src_w: u32,
        src_h: u32,
        pane: [f32; 4],
    ) {
        if !factor.is_finite() || factor <= 0.0 || src_w == 0 || src_h == 0 || !valid_pane(pane) {
            return;
        }
        let Some(before) = display_geometry(src_w, src_h, pane, *self) else {
            return;
        };
        let source = before.screen_to_source(anchor[0], anchor[1], src_w, src_h);
        let zoom = clamp_display_zoom(self.zoom * factor);
        let base = display_fit_scale(src_w, src_h, pane[2], pane[3]);
        let full_w = src_w as f32 * base * zoom;
        let full_h = src_h as f32 * base * zoom;
        let pane_cx = pane[0] + pane[2] * 0.5;
        let pane_cy = pane[1] + pane[3] * 0.5;
        self.zoom = zoom;
        if full_w > 0.0 && full_h > 0.0 {
            let raw = [
                source[0] - (anchor[0] - pane_cx) / full_w,
                source[1] - (anchor[1] - pane_cy) / full_h,
            ];
            self.center = clamp_display_center_with_scale(
                raw, zoom, base, src_w, src_h, pane[2], pane[3],
            );
        }
    }
}

fn clamp_display_center_with_scale(
    center: [f32; 2],
    zoom: f32,
    base_scale: f32,
    src_w: u32,
    src_h: u32,
    pane_w: f32,
    pane_h: f32,
) -> [f32; 2] {
    let full_w = src_w as f32 * base_scale * zoom;
    let full_h = src_h as f32 * base_scale * zoom;
    let frac_x = if full_w > 0.0 {
        (pane_w / full_w).min(1.0)
    } else {
        1.0
    };
    let frac_y = if full_h > 0.0 {
        (pane_h / full_h).min(1.0)
    } else {
        1.0
    };
    let clamp_axis = |value: f32, frac: f32| -> f32 {
        if !value.is_finite() || frac >= 1.0 {
            0.5
        } else {
            let half = frac * 0.5;
            value.clamp(half, 1.0 - half)
        }
    };
    [
        clamp_axis(center[0], frac_x),
        clamp_axis(center[1], frac_y),
    ]
}

/// Clamp a normalised source centre for `zoom` within `pane`.
pub fn clamp_display_center(
    center: [f32; 2],
    zoom: f32,
    src_w: u32,
    src_h: u32,
    pane: [f32; 4],
) -> [f32; 2] {
    let zoom = clamp_display_zoom(zoom);
    if src_w == 0 || src_h == 0 || !valid_pane(pane) {
        return [0.5, 0.5];
    }
    let base = display_fit_scale(src_w, src_h, pane[2], pane[3]);
    clamp_display_center_with_scale(center, zoom, base, src_w, src_h, pane[2], pane[3])
}

/// Concrete on-screen placement of a display image inside a pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayGeometry {
    /// Pixel-snapped destination rectangle for the full source image
    /// `[x, y, w, h]` in physical pixels.
    pub rect: [f32; 4],
    /// Screen-space clip rectangle `[x, y, w, h]` (the pane).
    pub clip: [f32; 4],
    /// Effective destination pixels per source pixel after snapping.
    pub scale: f32,
    /// Zoom and centre actually applied after clamping.
    pub viewport: DisplayViewport,
}

impl DisplayGeometry {
    /// Map a normalised source coordinate to screen space.
    pub fn normalized_to_screen(&self, u: f32, v: f32) -> [f32; 2] {
        [
            self.rect[0] + u * self.rect[2],
            self.rect[1] + v * self.rect[3],
        ]
    }

    /// Map a source pixel coordinate to screen space.
    pub fn source_to_screen(&self, sx: f32, sy: f32, src_w: u32, src_h: u32) -> [f32; 2] {
        if src_w == 0 || src_h == 0 {
            return [self.rect[0], self.rect[1]];
        }
        self.normalized_to_screen(sx / src_w as f32, sy / src_h as f32)
    }

    /// Map a screen coordinate to normalised source coordinates. The result
    /// can fall outside `0..=1` when the pointer is in the letterbox area.
    pub fn screen_to_source(&self, px: f32, py: f32, src_w: u32, src_h: u32) -> [f32; 2] {
        let _ = (src_w, src_h);
        if self.rect[2] <= 0.0 || self.rect[3] <= 0.0 {
            return [0.5, 0.5];
        }
        [
            (px - self.rect[0]) / self.rect[2],
            (py - self.rect[1]) / self.rect[3],
        ]
    }

    /// Whether `(px, py)` lies inside the drawn source rectangle.
    pub fn contains_screen(&self, px: f32, py: f32) -> bool {
        px >= self.rect[0]
            && py >= self.rect[1]
            && px < self.rect[0] + self.rect[2]
            && py < self.rect[1] + self.rect[3]
    }

    /// Whether `(px, py)` lies inside the pane clip rectangle.
    pub fn contains_clip(&self, px: f32, py: f32) -> bool {
        px >= self.clip[0]
            && py >= self.clip[1]
            && px < self.clip[0] + self.clip[2]
            && py < self.clip[1] + self.clip[3]
    }

    /// Intersection of the destination rectangle with the pane clip, or
    /// `None` when fully clipped.
    pub fn visible_rect(&self) -> Option<[f32; 4]> {
        let x0 = self.rect[0].max(self.clip[0]);
        let y0 = self.rect[1].max(self.clip[1]);
        let x1 = (self.rect[0] + self.rect[2]).min(self.clip[0] + self.clip[2]);
        let y1 = (self.rect[1] + self.rect[3]).min(self.clip[1] + self.clip[3]);
        if x1 <= x0 || y1 <= y0 {
            None
        } else {
            Some([x0, y0, x1 - x0, y1 - y0])
        }
    }
}

/// Compute the snapped destination rectangle and clipping for the display
/// image inside `pane` (`[x, y, w, h]` in physical pixels).
pub fn display_geometry(
    src_w: u32,
    src_h: u32,
    pane: [f32; 4],
    viewport: DisplayViewport,
) -> Option<DisplayGeometry> {
    if src_w == 0 || src_h == 0 || !valid_pane(pane) {
        return None;
    }
    let zoom = clamp_display_zoom(viewport.zoom);
    let base = display_fit_scale(src_w, src_h, pane[2], pane[3]);
    if !base.is_finite() || base <= 0.0 {
        return None;
    }
    let center = clamp_display_center_with_scale(
        viewport.center,
        zoom,
        base,
        src_w,
        src_h,
        pane[2],
        pane[3],
    );
    let full_w = src_w as f32 * base * zoom;
    let full_h = src_h as f32 * base * zoom;
    let pane_cx = pane[0] + pane[2] * 0.5;
    let pane_cy = pane[1] + pane[3] * 0.5;
    let left = (pane_cx - center[0] * full_w).round();
    let top = (pane_cy - center[1] * full_h).round();
    let right = (pane_cx + (1.0 - center[0]) * full_w).round();
    let bottom = (pane_cy + (1.0 - center[1]) * full_h).round();
    let width = (right - left).max(1.0);
    let height = (bottom - top).max(1.0);
    let scale = (width / src_w as f32 + height / src_h as f32) * 0.5;
    Some(DisplayGeometry {
        rect: [left, top, width, height],
        clip: pane,
        scale,
        viewport: DisplayViewport { zoom, center },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_centers_and_preserves_aspect_ratio() {
        let pane = [10.0, 20.0, 400.0, 300.0];
        let geom = display_geometry(1280, 800, pane, DisplayViewport::new()).unwrap();
        // 1280x800 (1.6) in 400x300 (1.33) is width-limited: 400 x 250.
        assert_eq!(geom.rect, [10.0, 45.0, 400.0, 250.0]);
        assert_eq!(geom.clip, pane);
        let ratio = geom.rect[2] / geom.rect[3];
        assert!((ratio - 1.6).abs() < 0.01, "{ratio}");
    }

    #[test]
    fn fit_handles_tall_pane_and_snaps_to_pixels() {
        let pane = [0.0, 0.0, 300.0, 800.0];
        let geom = display_geometry(800, 600, pane, DisplayViewport::new()).unwrap();
        // Width-limited: 300 x 225, centred vertically at 287.5 -> snapped.
        assert_eq!(geom.rect[2], 300.0);
        assert_eq!(geom.rect[3], 225.0);
        assert_eq!(geom.rect[0], 0.0);
        assert_eq!(geom.rect[1].round(), geom.rect[1]);
        assert!(geom.clip[1] <= geom.rect[1]);
        assert!(geom.rect[1] + geom.rect[3] <= geom.clip[1] + geom.clip[3]);
    }

    #[test]
    fn zoom_is_clamped_and_center_clamps_inside_source() {
        let pane = [0.0, 0.0, 640.0, 400.0];
        let mut vp = DisplayViewport::new();
        vp.set_zoom(100.0);
        assert_eq!(vp.zoom, MAX_DISPLAY_ZOOM);
        vp.set_zoom(f32::NAN);
        assert_eq!(vp.zoom, MIN_DISPLAY_ZOOM);
        vp.zoom = 4.0;
        vp.center = [-2.0, 9.0];
        vp.clamp(1280, 800, pane);
        assert_eq!(vp.center, [0.125, 0.875]);
        vp.center = [0.5, 0.5];
        vp.clamp(1280, 800, pane);
        assert_eq!(vp.center, [0.5, 0.5]);
    }

    #[test]
    fn pan_moves_viewport_and_rejects_letterbox_drift() {
        let pane = [0.0, 0.0, 640.0, 400.0];
        let mut vp = DisplayViewport::new();
        // At zoom 1 panning is a no-op: centre stays 0.5.
        vp.pan_screen(120.0, -80.0, 1280, 800, pane);
        assert_eq!(vp.center, [0.5, 0.5]);
        vp.set_zoom(2.0);
        // Dragging content left moves the viewport centre right.
        vp.pan_screen(-160.0, 0.0, 1280, 800, pane);
        // Rect width is 1280 at zoom 2, so 160px is 0.125 source units.
        assert!((vp.center[0] - 0.625).abs() < 1e-3, "{:?}", vp.center);
        // Panning far past the edge clamps at 0.75 (half visible = 0.25).
        vp.pan_screen(-5000.0, -5000.0, 1280, 800, pane);
        assert!((vp.center[0] - 0.75).abs() < 1e-3);
        assert!((vp.center[1] - 0.75).abs() < 1e-3);
    }

    #[test]
    fn zoom_around_keeps_source_point_under_anchor() {
        let pane = [0.0, 0.0, 640.0, 400.0];
        let mut vp = DisplayViewport::new();
        let anchor = [160.0, 300.0];
        let before = display_geometry(1280, 800, pane, vp).unwrap();
        let src_before = before.screen_to_source(anchor[0], anchor[1], 1280, 800);
        vp.zoom_around(2.0, anchor, 1280, 800, pane);
        let after = display_geometry(1280, 800, pane, vp).unwrap();
        let screen_after = after.normalized_to_screen(src_before[0], src_before[1]);
        // Pixel snapping allows half a pixel of drift.
        assert!((screen_after[0] - anchor[0]).abs() <= 1.0, "{screen_after:?}");
        assert!((screen_after[1] - anchor[1]).abs() <= 1.0, "{screen_after:?}");
        assert_eq!(vp.zoom, 2.0);
    }

    #[test]
    fn inverse_mapping_round_trips_and_reports_bounds() {
        let pane = [20.0, 30.0, 500.0, 300.0];
        let mut vp = DisplayViewport::new();
        vp.set_zoom(3.0);
        vp.center = [0.4, 0.6];
        let geom = display_geometry(1024, 768, pane, vp).unwrap();
        let screen = geom.source_to_screen(512.0, 384.0, 1024, 768);
        let norm = geom.screen_to_source(screen[0], screen[1], 1024, 768);
        assert!((norm[0] - 0.5).abs() < 1e-3, "{norm:?}");
        assert!((norm[1] - 0.5).abs() < 1e-3, "{norm:?}");
        assert!(geom.contains_screen(screen[0], screen[1]));
        assert!(geom.contains_clip(screen[0], screen[1]));
        assert!(geom.visible_rect().is_some());
        // At zoom 1 the 4:3 source is height-limited in the 5:3 pane, so the
        // left letterbox point is inside the pane clip but outside the source.
        let unzoomed = display_geometry(1024, 768, pane, DisplayViewport::new()).unwrap();
        assert!(unzoomed.contains_clip(20.5, 30.5));
        assert!(!unzoomed.contains_screen(20.5, 30.5));
    }

    #[test]
    fn invalid_inputs_return_none() {
        assert!(display_geometry(0, 0, [0.0, 0.0, 100.0, 100.0], DisplayViewport::new()).is_none());
        assert!(display_geometry(100, 100, [0.0, 0.0, 0.0, 100.0], DisplayViewport::new()).is_none());
        assert!(display_geometry(100, 100, [f32::NAN, 0.0, 100.0, 100.0], DisplayViewport::new()).is_none());
        assert_eq!(display_fit_scale(0, 10, 100.0, 100.0), 0.0);
    }
}
