//! Sixel (DCS `q`) raster decoder.

const MAX_SIXEL_DIM: usize = 4096;
const MAX_SIXEL_BYTES: usize = if cfg!(target_os = "android") {
    24 * 1024 * 1024
} else {
    64 * 1024 * 1024
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SixelImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct Canvas {
    width: usize,
    height: usize,
    cap_w: usize,
    cap_h: usize,
    data: Vec<u8>,
    bg: [u8; 4],
}

impl Canvas {
    fn new(bg: [u8; 4]) -> Self {
        Self {
            width: 0,
            height: 0,
            cap_w: 0,
            cap_h: 0,
            data: Vec::new(),
            bg,
        }
    }

    fn ensure(&mut self, width: usize, height: usize) -> bool {
        let width = width.min(MAX_SIXEL_DIM);
        let height = height.min(MAX_SIXEL_DIM);
        if width.saturating_mul(height).saturating_mul(4) > MAX_SIXEL_BYTES {
            return false;
        }
        let req_w = self.width.max(width);
        let req_h = self.height.max(height);
        if req_w.saturating_mul(req_h).saturating_mul(4) > MAX_SIXEL_BYTES {
            return false;
        }
        if req_w <= self.cap_w && req_h <= self.cap_h {
            self.width = req_w;
            self.height = req_h;
            return true;
        }
        let mut new_cap_w = if req_w > self.cap_w {
            self.cap_w
                .saturating_mul(2)
                .max(req_w)
                .clamp(64, MAX_SIXEL_DIM)
        } else {
            self.cap_w
        };
        let mut new_cap_h = if req_h > self.cap_h {
            self.cap_h
                .saturating_mul(2)
                .max(req_h)
                .clamp(64, MAX_SIXEL_DIM)
        } else {
            self.cap_h
        };
        if new_cap_w.saturating_mul(new_cap_h).saturating_mul(4) > MAX_SIXEL_BYTES {
            new_cap_w = req_w;
            new_cap_h = req_h;
        }
        let mut next = vec![0u8; new_cap_w * new_cap_h * 4];
        for px in next.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&self.bg);
        }
        for y in 0..self.height {
            let src = y * self.cap_w * 4;
            let dst = y * new_cap_w * 4;
            next[dst..dst + self.width * 4]
                .copy_from_slice(&self.data[src..src + self.width * 4]);
        }
        self.width = req_w;
        self.height = req_h;
        self.cap_w = new_cap_w;
        self.cap_h = new_cap_h;
        self.data = next;
        true
    }

    fn set_pixel(&mut self, x: usize, y: usize, color: [u8; 4]) {
        if x >= MAX_SIXEL_DIM || y >= MAX_SIXEL_DIM {
            return;
        }
        if !self.ensure(x + 1, y + 1) || x >= self.width || y >= self.height {
            return;
        }
        let idx = (y * self.cap_w + x) * 4;
        self.data[idx..idx + 4].copy_from_slice(&color);
    }

    fn finish(mut self, min_w: usize, min_h: usize) -> Option<SixelImage> {
        let w = self.width.max(min_w.min(MAX_SIXEL_DIM));
        let h = self.height.max(min_h.min(MAX_SIXEL_DIM));
        if w == 0 || h == 0 {
            return None;
        }
        if (w > self.width || h > self.height) && !self.ensure(w, h) {
            return None;
        }
        let rgba = if self.cap_w == self.width && self.cap_h == self.height {
            self.data
        } else {
            let mut compact = vec![0u8; self.width * self.height * 4];
            for y in 0..self.height {
                let src = y * self.cap_w * 4;
                let dst = y * self.width * 4;
                compact[dst..dst + self.width * 4]
                    .copy_from_slice(&self.data[src..src + self.width * 4]);
            }
            compact
        };
        Some(SixelImage {
            width: self.width as u32,
            height: self.height as u32,
            rgba,
        })
    }
}

fn default_palette() -> [[u8; 3]; 256] {
    let mut palette = [[0u8; 3]; 256];
    let base: [[u8; 3]; 16] = [
        [0, 0, 0],
        [205, 0, 0],
        [0, 205, 0],
        [205, 205, 0],
        [0, 0, 238],
        [205, 0, 205],
        [0, 205, 205],
        [229, 229, 229],
        [127, 127, 127],
        [255, 0, 0],
        [0, 255, 0],
        [255, 255, 0],
        [92, 92, 255],
        [255, 0, 255],
        [0, 255, 255],
        [255, 255, 255],
    ];
    palette[..16].copy_from_slice(&base);
    let levels = [0u8, 95, 135, 175, 215, 255];
    for (i, slot) in palette.iter_mut().enumerate().take(232).skip(16) {
        let idx = i - 16;
        *slot = [
            levels[idx / 36],
            levels[(idx / 6) % 6],
            levels[idx % 6],
        ];
    }
    for (i, slot) in palette.iter_mut().skip(232).take(24).enumerate() {
        let v = (8 + i * 10) as u8;
        *slot = [v, v, v];
    }
    palette
}

fn hsl_to_rgb(h: f64, l: f64, s: f64) -> [u8; 3] {
    let l = l.clamp(0.0, 1.0);
    let s = s.clamp(0.0, 1.0);
    if s == 0.0 {
        let v = (l * 255.0).round() as u8;
        return [v, v, v];
    }
    let h = ((h % 360.0) + 360.0) % 360.0 / 360.0;
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |mut t: f64| -> u8 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    [
        channel(h + 1.0 / 3.0),
        channel(h),
        channel(h - 1.0 / 3.0),
    ]
}

fn read_number(data: &[u8], i: &mut usize) -> Option<u32> {
    let start = *i;
    let mut value: u32 = 0;
    while *i < data.len() && data[*i].is_ascii_digit() {
        value = value
            .saturating_mul(10)
            .saturating_add((data[*i] - b'0') as u32);
        *i += 1;
    }
    if *i == start {
        None
    } else {
        Some(value)
    }
}

fn read_numbers(data: &[u8], i: &mut usize, max: usize) -> Vec<u32> {
    let mut out = Vec::new();
    while out.len() < max {
        match read_number(data, i) {
            Some(n) => out.push(n),
            None => break,
        }
        if data.get(*i) == Some(&b';') {
            *i += 1;
        } else {
            break;
        }
    }
    out
}

/// Decode a Sixel DCS payload (without `ESC P` / `ESC \`).
/// `default_bg` is used for opaque sixel canvases (`Pb != 1`).
pub fn decode_sixel(dcs_body: &[u8], default_bg: [u8; 3]) -> Option<SixelImage> {
    let q_pos = dcs_body.iter().position(|&b| b == b'q')?;
    let header = std::str::from_utf8(&dcs_body[..q_pos]).ok()?;
    let mut header_params = header
        .split(';')
        .map(|s| s.trim().parse::<u32>().unwrap_or(0));
    let _pa = header_params.next().unwrap_or(0);
    let pb = header_params.next().unwrap_or(0);
    let transparent_bg = pb == 1;
    let bg = if transparent_bg {
        [0, 0, 0, 0]
    } else {
        [default_bg[0], default_bg[1], default_bg[2], 255]
    };
    let max_colors = header_params
        .next()
        .filter(|&n| n > 0)
        .map(|n| n as usize)
        .unwrap_or(256)
        .clamp(2, 256);

    let mut palette = default_palette();
    let mut active_color: usize = 0;
    let mut canvas = Canvas::new(bg);
    let mut x: usize = 0;
    let mut y: usize = 0;
    let mut raster_w: usize = 0;
    let mut raster_h: usize = 0;

    let data = &dcs_body[q_pos + 1..];
    let mut i = 0usize;
    while i < data.len() {
        let b = data[i];
        match b {
            b'#' => {
                i += 1;
                let pc = read_number(data, &mut i).unwrap_or(0) as usize;
                if pc < max_colors {
                    active_color = pc;
                }
                if data.get(i) == Some(&b';') {
                    i += 1;
                    let mode = read_number(data, &mut i).unwrap_or(0);
                    if mode == 1 || mode == 2 {
                        if data.get(i) == Some(&b';') {
                            i += 1;
                        }
                        let a = read_number(data, &mut i).unwrap_or(0);
                        if data.get(i) == Some(&b';') {
                            i += 1;
                        }
                        let c = read_number(data, &mut i).unwrap_or(0);
                        if data.get(i) == Some(&b';') {
                            i += 1;
                        }
                        let d = read_number(data, &mut i).unwrap_or(0);
                        if pc < max_colors {
                            palette[pc] = if mode == 2 {
                                let scale = |v: u32| ((v.min(100) * 255 + 50) / 100) as u8;
                                [scale(a), scale(c), scale(d)]
                            } else {
                                hsl_to_rgb(
                                    a as f64,
                                    c as f64 / 100.0,
                                    d as f64 / 100.0,
                                )
                            };
                        }
                    }
                }
            }
            b'!' => {
                i += 1;
                let repeat = read_number(data, &mut i).unwrap_or(1).max(1) as usize;
                if i >= data.len() {
                    break;
                }
                let ch = data[i];
                i += 1;
                if (0x3f..=0x7e).contains(&ch) {
                    let mask = ch - 0x3f;
                    let remaining = MAX_SIXEL_DIM.saturating_sub(x);
                    for _ in 0..repeat.min(remaining).min(MAX_SIXEL_DIM) {
                        let color = palette[active_color.min(palette.len() - 1)];
                        let color = [color[0], color[1], color[2], 255];
                        for bit in 0..6 {
                            if mask & (1 << bit) != 0 {
                                canvas.set_pixel(x, y + bit, color);
                            }
                        }
                        x += 1;
                    }
                    x = x.min(MAX_SIXEL_DIM);
                }
            }
            b'$' => {
                x = 0;
                i += 1;
            }
            b'-' => {
                x = 0;
                y = y.saturating_add(6);
                i += 1;
            }
            b'"' => {
                i += 1;
                let params = read_numbers(data, &mut i, 4);
                if params.len() >= 3 {
                    raster_w = raster_w.max(params[2] as usize);
                }
                if params.len() >= 4 {
                    raster_h = raster_h.max(params[3] as usize);
                }
                if raster_w > 0 && raster_h > 0 {
                    let _ = canvas.ensure(raster_w, raster_h);
                }
            }
            0x3f..=0x7e => {
                let mask = b - 0x3f;
                let color = palette[active_color.min(palette.len() - 1)];
                let color = [color[0], color[1], color[2], 255];
                for bit in 0..6 {
                    if mask & (1 << bit) != 0 {
                        canvas.set_pixel(x, y + bit, color);
                    }
                }
                x = x.saturating_add(1).min(MAX_SIXEL_DIM);
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    canvas.finish(raster_w, raster_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_rgb_rle_and_transparency() {
        let img = decode_sixel(b"0;1q\"1;1;2;6#0;2;100;0;0#0!2@", [0, 0, 0]).unwrap();
        assert_eq!((img.width, img.height), (2, 6));
        assert_eq!(&img.rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&img.rgba[4..8], &[255, 0, 0, 255]);
        assert_eq!(&img.rgba[8..12], &[0, 0, 0, 0]);
    }

    #[test]
    fn decodes_hls_and_opaque_background() {
        let img = decode_sixel(b"0;0q\"1;1;2;6#1;1;0;50;100#1@", [10, 20, 30]).unwrap();
        assert_eq!((img.width, img.height), (2, 6));
        assert_eq!(&img.rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&img.rgba[4..8], &[10, 20, 30, 255]);
    }

    #[test]
    fn raster_attributes_grow_canvas_and_codepoints_cap() {
        let img = decode_sixel(b"0;1q\"1;1;10;12#0;2;0;100;0#0@", [0, 0, 0]).unwrap();
        assert_eq!((img.width, img.height), (10, 12));
        assert_eq!(&img.rgba[0..4], &[0, 255, 0, 255]);
        assert_eq!(&img.rgba[9 * 4..9 * 4 + 4], &[0, 0, 0, 0]);
        // Huge repeats are clamped to the sixel dimension cap.
        let huge = decode_sixel(b"0;1q!999999999~", [0, 0, 0]).unwrap();
        assert!(huge.width <= 4096);
    }
}
