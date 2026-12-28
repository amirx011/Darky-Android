//! GPU pipelines for solid rounded quads, textures and the final composite.

pub const QUAD_WGSL: &str = r#"
struct Globals {
    screen: vec2<f32>,
    radius: f32,
    _pad: f32,
};

@group(0) @binding(0) var<uniform> globals: Globals;

struct InstanceIn {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) params: vec4<f32>, // x = radius, y = border width, z = rotation, w = procedural kind
    @location(4) border_color: vec4<f32>,
    @location(5) clip: vec4<f32>,
    @location(6) pattern: vec4<f32>,
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) params: vec4<f32>,
    @location(4) border_color: vec4<f32>,
    @location(5) screen_pos: vec2<f32>,
    @location(6) @interpolate(flat) clip: vec4<f32>,
    @location(7) @interpolate(flat) pattern: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32, inst: InstanceIn) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let corner = corners[idx];
    let local = corner * inst.size;
    let center = inst.pos + inst.size * 0.5;
    let local_center = (corner - vec2<f32>(0.5, 0.5)) * inst.size;
    let c = cos(inst.params.z);
    let s = sin(inst.params.z);
    let rotated = vec2<f32>(
        local_center.x * c - local_center.y * s,
        local_center.x * s + local_center.y * c,
    );
    let px = center + rotated;
    let ndc = vec2<f32>(
        px.x / globals.screen.x * 2.0 - 1.0,
        1.0 - px.y / globals.screen.y * 2.0,
    );
    var out: VsOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.local = local;
    out.size = inst.size;
    out.color = inst.color;
    out.params = inst.params;
    out.border_color = inst.border_color;
    out.screen_pos = px;
    out.clip = inst.clip;
    out.pattern = inst.pattern;
    return out;
}

fn sdf_round_box(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

struct ProcResult {
    cov: f32,
    alpha: f32,
};

fn rect_cov(p: vec2<f32>, center: vec2<f32>, half_size: vec2<f32>) -> f32 {
    let q = abs(p - center) - half_size;
    let d = length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0);
    return clamp(0.5 - d, 0.0, 1.0);
}

fn circle_cov(p: vec2<f32>, center: vec2<f32>, radius: f32) -> f32 {
    let d = length(p - center) - radius;
    return clamp(0.5 - d, 0.0, 1.0);
}

fn seg_cov(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, thick: f32) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 0.00001), 0.0, 1.0);
    let d = length(pa - ba * h);
    return clamp(0.5 + thick * 0.5 - d, 0.0, 1.0);
}

fn arm_width(style: u32, light: f32) -> f32 {
    if (style == 2u) {
        return light * 2.0;
    }
    return light;
}

fn dash_mask(p: vec2<f32>, half: vec2<f32>, count: u32, horizontal: bool) -> f32 {
    if (count == 0u) {
        return 1.0;
    }
    let n = f32(count);
    let size_axis = select(half.y * 2.0, half.x * 2.0, horizontal);
    let coord = select(
        (p.y + half.y) / max(size_axis, 1.0),
        (p.x + half.x) / max(size_axis, 1.0),
        horizontal,
    );
    let period_px = size_axis / max(n, 1.0);
    let aa = max(1.0 / max(period_px, 1.0), 0.01);
    let phase = fract(coord * n);
    let start = smoothstep(0.0, aa, phase);
    let end = 1.0 - smoothstep(0.62, 0.62 + aa, phase);
    return start * end;
}

fn hseg_cov(p: vec2<f32>, x0: f32, x1: f32, y: f32, thick: f32) -> f32 {
    let lo = min(x0, x1);
    let hi = max(x0, x1);
    return rect_cov(
        p,
        vec2<f32>((lo + hi) * 0.5, y),
        vec2<f32>((hi - lo) * 0.5, thick * 0.5),
    );
}

fn vseg_cov(p: vec2<f32>, x: f32, y0: f32, y1: f32, thick: f32) -> f32 {
    let lo = min(y0, y1);
    let hi = max(y0, y1);
    return rect_cov(
        p,
        vec2<f32>(x, (lo + hi) * 0.5),
        vec2<f32>(thick * 0.5, (hi - lo) * 0.5),
    );
}

fn box_coverage(p: vec2<f32>, half: vec2<f32>, pattern: vec4<f32>) -> f32 {
    let code = u32(pattern.z + 0.5);
    let light = max(pattern.y, 1.0);

    // Rounded arcs U+256D..=U+2570.
    if (code >= 0x256Du && code <= 0x2570u) {
        let dx = select(-1.0, 1.0, code == 0x256Du || code == 0x2570u);
        let dy = select(-1.0, 1.0, code == 0x256Du || code == 0x256Eu);
        let r = min(half.x, half.y) * 0.65;
        let center = vec2<f32>(dx * r, dy * r);
        let h_stub = rect_cov(
            p,
            vec2<f32>(dx * (r + half.x) * 0.5, 0.0),
            vec2<f32>((half.x - r) * 0.5, light * 0.5),
        );
        let v_stub = rect_cov(
            p,
            vec2<f32>(0.0, dy * (r + half.y) * 0.5),
            vec2<f32>(light * 0.5, (half.y - r) * 0.5),
        );
        let q = p - center;
        let arc_d = abs(length(q) - r) - light * 0.5;
        let in_quad = select(0.0, 1.0, q.x * dx <= 0.0 && q.y * dy <= 0.0);
        let arc = clamp(0.5 - arc_d, 0.0, 1.0) * in_quad;
        return max(max(h_stub, v_stub), arc);
    }

    // Diagonals U+2571..=U+2573.
    if (code >= 0x2571u && code <= 0x2573u) {
        var cov = 0.0;
        if (code == 0x2571u || code == 0x2573u) {
            cov = max(
                cov,
                seg_cov(p, vec2<f32>(half.x, -half.y), vec2<f32>(-half.x, half.y), light),
            );
        }
        if (code == 0x2572u || code == 0x2573u) {
            cov = max(
                cov,
                seg_cov(p, vec2<f32>(-half.x, -half.y), vec2<f32>(half.x, half.y), light),
            );
        }
        return cov;
    }

    let desc = u32(pattern.x + 0.5);
    let ls = desc & 3u;
    let rs = (desc >> 2u) & 3u;
    let us = (desc >> 4u) & 3u;
    let ds = (desc >> 6u) & 3u;
    let dash_n = (desc >> 8u) & 7u;
    let hmask = dash_mask(p, half, dash_n, true);
    let vmask = dash_mask(p, half, dash_n, false);
    let off = min(max(light * 1.6, 2.0), min(half.x, half.y) * 0.45);
    let ls_d = ls == 3u;
    let rs_d = rs == 3u;
    let us_d = us == 3u;
    let ds_d = ds == 3u;
    let ls_single = ls == 1u || ls == 2u;
    let rs_single = rs == 1u || rs == 2u;
    let us_single = us == 1u || us == 2u;
    let ds_single = ds == 1u || ds == 2u;
    let double_h = ls_d || rs_d;
    let double_v = us_d || ds_d;

    var cov = 0.0;

    // Double horizontal arms. Each of the two parallel strokes stops at the
    // near vertical double stroke when a perpendicular double arm occupies
    // that side, or bridges across the vertical pair on the open/outer side.
    if (double_h) {
        var top_left_end = 0.0;
        var top_right_start = 0.0;
        var bot_left_end = 0.0;
        var bot_right_start = 0.0;
        if (us_d) {
            top_left_end = -off;
            top_right_start = off;
        } else if (ds_d) {
            top_left_end = off;
            top_right_start = -off;
        }
        if (ds_d) {
            bot_left_end = -off;
            bot_right_start = off;
        } else if (us_d) {
            bot_left_end = off;
            bot_right_start = -off;
        }
        if (ls_d) {
            cov = max(cov, hseg_cov(p, -half.x, top_left_end, -off, light) * hmask);
            cov = max(cov, hseg_cov(p, -half.x, bot_left_end, off, light) * hmask);
        }
        if (rs_d) {
            cov = max(cov, hseg_cov(p, top_right_start, half.x, -off, light) * hmask);
            cov = max(cov, hseg_cov(p, bot_right_start, half.x, off, light) * hmask);
        }
    }

    // Double vertical arms. A stroke on a side with a horizontal double arm
    // breaks between the horizontal pair; without one on that side it bridges
    // across (or meets at the centre when no horizontal doubles exist).
    if (double_v) {
        var left_up_end = 0.0;
        var left_down_start = 0.0;
        var right_up_end = 0.0;
        var right_down_start = 0.0;
        if (ls_d) {
            left_up_end = -off;
            left_down_start = off;
        } else if (rs_d) {
            left_up_end = off;
            left_down_start = -off;
        }
        if (rs_d) {
            right_up_end = -off;
            right_down_start = off;
        } else if (ls_d) {
            right_up_end = off;
            right_down_start = -off;
        }
        if (us_d) {
            cov = max(cov, vseg_cov(p, -off, -half.y, left_up_end, light) * vmask);
            cov = max(cov, vseg_cov(p, off, -half.y, right_up_end, light) * vmask);
        }
        if (ds_d) {
            cov = max(cov, vseg_cov(p, -off, left_down_start, half.y, light) * vmask);
            cov = max(cov, vseg_cov(p, off, right_down_start, half.y, light) * vmask);
        }
    }

    // Single/light/heavy horizontal arms attach to the near vertical double
    // stroke, bridge the vertical pair on a mixed corner, or meet at centre.
    if (ls_single || rs_single) {
        var left_end = 0.0;
        var right_start = 0.0;
        if (double_v && !(ls_single && rs_single)) {
            if (us_d && ds_d) {
                left_end = -off;
                right_start = off;
            } else {
                left_end = off;
                right_start = -off;
            }
        }
        if (ls_single) {
            let th = arm_width(ls, light);
            cov = max(cov, hseg_cov(p, -half.x, left_end, 0.0, th) * hmask);
        }
        if (rs_single) {
            let th = arm_width(rs, light);
            cov = max(cov, hseg_cov(p, right_start, half.x, 0.0, th) * hmask);
        }
    }

    // Single/light/heavy vertical arms mirror the horizontal rules.
    if (us_single || ds_single) {
        var up_end = 0.0;
        var down_start = 0.0;
        if (double_h && !(us_single && ds_single)) {
            if (ls_d && rs_d) {
                up_end = -off;
                down_start = off;
            } else {
                up_end = off;
                down_start = -off;
            }
        }
        if (us_single) {
            let th = arm_width(us, light);
            cov = max(cov, vseg_cov(p, 0.0, -half.y, up_end, th) * vmask);
        }
        if (ds_single) {
            let th = arm_width(ds, light);
            cov = max(cov, vseg_cov(p, 0.0, down_start, half.y, th) * vmask);
        }
    }

    return cov;
}

fn block_coverage(p: vec2<f32>, half: vec2<f32>, pattern: vec4<f32>) -> ProcResult {
    let code = u32(pattern.z + 0.5);
    let u = (p.x + half.x) / max(half.x * 2.0, 1.0);
    let v = (p.y + half.y) / max(half.y * 2.0, 1.0);
    var inside = false;
    var alpha = 1.0;
    switch (code) {
        case 0x2580u: { inside = v <= 0.5; }
        case 0x2581u: { inside = v >= 0.875; }
        case 0x2582u: { inside = v >= 0.75; }
        case 0x2583u: { inside = v >= 0.625; }
        case 0x2584u: { inside = v >= 0.5; }
        case 0x2585u: { inside = v >= 0.375; }
        case 0x2586u: { inside = v >= 0.25; }
        case 0x2587u: { inside = v >= 0.125; }
        case 0x2588u: { inside = true; }
        case 0x2589u: { inside = u <= 0.875; }
        case 0x258Au: { inside = u <= 0.75; }
        case 0x258Bu: { inside = u <= 0.625; }
        case 0x258Cu: { inside = u <= 0.5; }
        case 0x258Du: { inside = u <= 0.375; }
        case 0x258Eu: { inside = u <= 0.25; }
        case 0x258Fu: { inside = u <= 0.125; }
        case 0x2590u: { inside = u >= 0.5; }
        case 0x2591u: { inside = true; alpha = 0.25; }
        case 0x2592u: { inside = true; alpha = 0.5; }
        case 0x2593u: { inside = true; alpha = 0.75; }
        case 0x2594u: { inside = v <= 0.125; }
        case 0x2595u: { inside = u >= 0.875; }
        case 0x2596u: { inside = u <= 0.5 && v >= 0.5; }
        case 0x2597u: { inside = u >= 0.5 && v >= 0.5; }
        case 0x2598u: { inside = u <= 0.5 && v <= 0.5; }
        case 0x2599u: { inside = !(u >= 0.5 && v <= 0.5); }
        case 0x259Au: { inside = (u <= 0.5 && v <= 0.5) || (u >= 0.5 && v >= 0.5); }
        case 0x259Bu: { inside = !(u >= 0.5 && v >= 0.5); }
        case 0x259Cu: { inside = !(u <= 0.5 && v >= 0.5); }
        case 0x259Du: { inside = u >= 0.5 && v <= 0.5; }
        case 0x259Eu: { inside = (u >= 0.5 && v <= 0.5) || (u <= 0.5 && v >= 0.5); }
        case 0x259Fu: { inside = !(u <= 0.5 && v <= 0.5); }
        default: { inside = false; }
    }
    return ProcResult(select(0.0, 1.0, inside), alpha);
}

fn braille_coverage(p: vec2<f32>, half: vec2<f32>, pattern: vec4<f32>) -> f32 {
    let bits = u32(pattern.z + 0.5) & 0xFFu;
    if (bits == 0u) {
        return 0.0;
    }
    let rad = max(min(half.x * 0.20, half.y * 0.10), 0.8);
    let cx = half.x * 0.5;
    let cy = half.y * 0.25;
    let pos = array<vec2<f32>, 8>(
        vec2<f32>(-cx, -half.y * 0.75),
        vec2<f32>(-cx, -cy),
        vec2<f32>(-cx, cy),
        vec2<f32>(cx, -half.y * 0.75),
        vec2<f32>(cx, -cy),
        vec2<f32>(cx, cy),
        vec2<f32>(-cx, half.y * 0.75),
        vec2<f32>(cx, half.y * 0.75),
    );
    var cov = 0.0;
    for (var i = 0u; i < 8u; i = i + 1u) {
        if (((bits >> i) & 1u) != 0u) {
            cov = max(cov, circle_cov(p, pos[i], rad));
        }
    }
    return cov;
}

fn powerline_coverage(p: vec2<f32>, half: vec2<f32>, pattern: vec4<f32>) -> f32 {
    let code = u32(pattern.z + 0.5);
    let q = vec2<f32>(select(p.x, -p.x, code == 0xE0B2u || code == 0xE0B3u), p.y);
    let hx = half.x;
    let hy = half.y;
    let len = sqrt(hy * hy + 4.0 * hx * hx);
    let d_top = ((q.x + hx) * hy - (q.y + hy) * (2.0 * hx)) / len;
    let d_bot = ((q.x + hx) * hy + (q.y - hy) * (2.0 * hx)) / len;
    let d_left = -hx - q.x;
    let d = max(max(d_top, d_bot), d_left);
    let filled = code == 0xE0B0u || code == 0xE0B2u;
    if (filled) {
        return clamp(0.5 - d, 0.0, 1.0);
    }
    let th = max(pattern.y, 1.0);
    let outer = clamp(0.5 - d, 0.0, 1.0);
    let inner = clamp(0.5 - (d + th), 0.0, 1.0);
    return outer - inner;
}

fn undercurl_coverage(p: vec2<f32>, half: vec2<f32>, pattern: vec4<f32>) -> f32 {
    let amp = max(pattern.x, 0.0);
    let thick = max(pattern.y, 1.0);
    let cycles = max(pattern.z, 1.0);
    let width = max(half.x * 2.0, 1.0);
    let tau = 6.283185307179586;
    let phase = ((p.x + half.x) / width) * cycles * tau;
    let y = -amp * sin(phase);
    let slope = -amp * cycles * tau / width * cos(phase);
    let d = abs(p.y - y) / sqrt(1.0 + slope * slope);
    return clamp(0.5 + thick * 0.5 - d, 0.0, 1.0);
}

fn procedural(kind: u32, p: vec2<f32>, half: vec2<f32>, pattern: vec4<f32>) -> ProcResult {
    if (kind == 1u) {
        return ProcResult(box_coverage(p, half, pattern), 1.0);
    }
    if (kind == 2u) {
        return block_coverage(p, half, pattern);
    }
    if (kind == 3u) {
        return ProcResult(braille_coverage(p, half, pattern), 1.0);
    }
    if (kind == 4u) {
        return ProcResult(powerline_coverage(p, half, pattern), 1.0);
    }
    if (kind == 5u) {
        return ProcResult(undercurl_coverage(p, half, pattern), 1.0);
    }
    return ProcResult(1.0, 1.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (in.screen_pos.x < in.clip.x || in.screen_pos.y < in.clip.y || in.screen_pos.x > in.clip.z || in.screen_pos.y > in.clip.w) {
        discard;
    }
    let half = in.size * 0.5;
    let p = in.local - half;
    let kind = u32(in.params.w + 0.5);
    var coverage = 1.0;
    var alpha_scale = 1.0;
    var color = in.color;
    if (kind == 0u) {
        let radius = min(in.params.x, min(half.x, half.y));
        let d = sdf_round_box(p, half, radius);
        let aa = 0.75;
        coverage = clamp(0.5 - d / aa, 0.0, 1.0);
        let border = in.params.y;
        if (border > 0.0) {
            let inner = clamp(-d / border, 0.0, 1.0);
            color = mix(in.border_color, in.color, smoothstep(0.0, 1.0, inner));
        }
    } else {
        let res = procedural(kind, p, half, in.pattern);
        coverage = res.cov;
        alpha_scale = res.alpha;
    }
    let a = color.a * alpha_scale * coverage;
    return vec4<f32>(color.rgb * a, a);
}
"#;

pub const IMAGE_WGSL: &str = r#"
struct Globals {
    screen: vec2<f32>,
    radius: f32,
    _pad: f32,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct ImageIn {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) uv: vec4<f32>,
    @location(3) alpha: f32,
    @location(4) clip: vec4<f32>,
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
    @location(2) @interpolate(flat) clip: vec4<f32>,
    @location(3) screen_pos: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32, inst: ImageIn) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let corner = corners[idx];
    let px = inst.pos + corner * inst.size;
    let ndc = vec2<f32>(
        px.x / globals.screen.x * 2.0 - 1.0,
        1.0 - px.y / globals.screen.y * 2.0,
    );
    var out: VsOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = mix(inst.uv.xy, inst.uv.zw, corner);
    out.alpha = inst.alpha;
    out.clip = inst.clip;
    out.screen_pos = px;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (in.screen_pos.x < in.clip.x || in.screen_pos.y < in.clip.y || in.screen_pos.x > in.clip.z || in.screen_pos.y > in.clip.w) {
        discard;
    }
    let c = textureSample(tex, samp, in.uv);
    let a = c.a * in.alpha;
    return vec4<f32>(c.rgb * a, a);
}
"#;

/// Dual Kawase blur pass shader. `fs_down` is used when shrinking by two and
/// `fs_up` when expanding back up; both use the classic 5-tap diagonal kernel
/// (centre * 4 + four corners) / 8 with linear filtering. `fs_down_cover` is
/// the first downsample pass: it applies the same aspect-preserving cover crop
/// as the full-window background shader before sampling so the blur chain has
/// the screen aspect ratio without stretching the wallpaper.
pub const KAWASE_WGSL: &str = r#"
struct Globals {
    screen: vec2<f32>,
    radius: f32,
    _pad: f32,
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let corner = corners[idx];
    var out: VsOut;
    out.position = vec4<f32>(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0, 0.0, 1.0);
    out.uv = corner;
    return out;
}

fn kawase(uv: vec2<f32>, offset: vec2<f32>) -> vec4<f32> {
    let o = offset * 0.5;
    var sum = textureSample(tex, samp, uv) * 4.0;
    sum += textureSample(tex, samp, uv + vec2<f32>(o.x, o.y));
    sum += textureSample(tex, samp, uv + vec2<f32>(-o.x, o.y));
    sum += textureSample(tex, samp, uv + vec2<f32>(o.x, -o.y));
    sum += textureSample(tex, samp, uv + vec2<f32>(-o.x, -o.y));
    return sum / 8.0;
}

@fragment
fn fs_down(in: VsOut) -> @location(0) vec4<f32> {
    let texel = vec2<f32>(1.0) / max(vec2<f32>(textureDimensions(tex)), vec2<f32>(1.0));
    return kawase(in.uv, texel);
}

@fragment
fn fs_down_cover(in: VsOut) -> @location(0) vec4<f32> {
    let tex_size = max(vec2<f32>(textureDimensions(tex)), vec2<f32>(1.0));
    let cover_scale = max(
        globals.screen.x / tex_size.x,
        globals.screen.y / tex_size.y,
    );
    let visible = min(
        globals.screen / (tex_size * max(cover_scale, 0.00001)),
        vec2<f32>(1.0),
    );
    let uv = (in.uv - vec2<f32>(0.5)) * visible + vec2<f32>(0.5);
    let half_visible = visible * 0.5;
    let lo = vec2<f32>(0.5) - half_visible;
    let hi = vec2<f32>(0.5) + half_visible;
    let o = (vec2<f32>(1.0) / tex_size) * 0.5;
    var sum = textureSample(tex, samp, clamp(uv, lo, hi)) * 4.0;
    sum += textureSample(tex, samp, clamp(uv + vec2<f32>(o.x, o.y), lo, hi));
    sum += textureSample(tex, samp, clamp(uv + vec2<f32>(-o.x, o.y), lo, hi));
    sum += textureSample(tex, samp, clamp(uv + vec2<f32>(o.x, -o.y), lo, hi));
    sum += textureSample(tex, samp, clamp(uv + vec2<f32>(-o.x, -o.y), lo, hi));
    return sum / 8.0;
}

@fragment
fn fs_up(in: VsOut) -> @location(0) vec4<f32> {
    let texel = vec2<f32>(1.0) / max(vec2<f32>(textureDimensions(tex)), vec2<f32>(1.0));
    return kawase(in.uv, texel);
}
"#;

/// Full-window background image shader with aspect-preserving cover crop and
/// rounded-corner mask. It writes linear premultiplied colour into the sRGB
/// offscreen target; the composite pass encodes non-sRGB surfaces.
pub const BACKGROUND_WGSL: &str = r#"
struct Globals {
    screen: vec2<f32>,
    radius: f32,
    _pad: f32,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let corner = corners[idx];
    var out: VsOut;
    out.position = vec4<f32>(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0, 0.0, 1.0);
    out.uv = corner;
    return out;
}

fn sdf_round_box(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let tex_size = max(vec2<f32>(textureDimensions(tex)), vec2<f32>(1.0));
    let cover_scale = max(globals.screen.x / tex_size.x, globals.screen.y / tex_size.y);
    let visible = min(globals.screen / (tex_size * max(cover_scale, 0.00001)), vec2<f32>(1.0));
    let uv = (in.uv - vec2<f32>(0.5)) * visible + vec2<f32>(0.5);
    let c = textureSample(tex, samp, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)));
    var mask = 1.0;
    if (globals.radius > 0.0) {
        let px = in.uv * globals.screen;
        let half = globals.screen * 0.5;
        let d = sdf_round_box(px - half, half, globals.radius);
        mask = clamp(0.5 - d, 0.0, 1.0);
    }
    let a = c.a * mask;
    return vec4<f32>(c.rgb * a, a);
}
"#;

pub const COMPOSITE_WGSL: &str = r#"
struct Globals {
    screen: vec2<f32>,
    radius: f32,
    _pad: f32,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let corner = corners[idx];
    let ndc = vec2<f32>(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0);
    var out: VsOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = corner;
    return out;
}

fn sdf_round_box(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv);
    var mask = 1.0;
    if (globals.radius > 0.0) {
        let px = in.uv * globals.screen;
        let half = globals.screen * 0.5;
        let d = sdf_round_box(px - half, half, globals.radius);
        mask = clamp(0.5 - d, 0.0, 1.0);
    }
    var rgb = c.rgb;
    // If the window surface is not an sRGB format, encode the linear
    // offscreen result ourselves so colours are not displayed too dark.
    if (globals._pad > 0.5) {
        let a = max(c.a, 0.00001);
        let straight = clamp(rgb / a, vec3<f32>(0.0), vec3<f32>(1.0));
        let hi = 1.055 * pow(max(straight, vec3<f32>(0.00001)), vec3<f32>(1.0 / 2.4)) - 0.055;
        let lo = straight * 12.92;
        rgb = select(lo, hi, straight > vec3<f32>(0.0031308)) * a;
    }
    return vec4<f32>(rgb * mask, c.a * mask);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn globals_block(shader: &str) -> &str {
        let start = shader.find("struct Globals").expect("Globals struct");
        let end = shader[start..].find("};").expect("Globals end");
        &shader[start..start + end + 2]
    }

    #[test]
    fn all_shaders_share_the_same_globals_layout() {
        for shader in [
            QUAD_WGSL,
            IMAGE_WGSL,
            COMPOSITE_WGSL,
            BACKGROUND_WGSL,
            KAWASE_WGSL,
        ] {
            let block = globals_block(shader);
            let screen = block.find("screen: vec2<f32>").expect("screen");
            let radius = block.find("radius: f32").expect("radius");
            let pad = block.find("_pad: f32").expect("pad");
            assert!(screen < radius && radius < pad, "{block}");
            assert!(!block.contains("opacity"), "{block}");
        }
    }

    #[test]
    fn image_shader_clips_and_composite_uses_radius() {
        assert!(IMAGE_WGSL.contains("clip: vec4<f32>"));
        assert!(IMAGE_WGSL.contains("discard"));
        assert!(COMPOSITE_WGSL.contains("globals.radius > 0.0"));
        assert!(COMPOSITE_WGSL.contains("globals._pad > 0.5"));
        assert!(COMPOSITE_WGSL.contains("max(straight, vec3<f32>(0.00001))"));
        assert!(QUAD_WGSL.contains("in.clip"));
    }

    #[test]
    fn quad_shader_covers_procedural_glyphs_and_undercurl() {
        for needle in [
            "kind == 1u",
            "kind == 2u",
            "kind == 3u",
            "kind == 4u",
            "kind == 5u",
            "box_coverage",
            "hseg_cov",
            "vseg_cov",
            "double_h",
            "double_v",
            "block_coverage",
            "braille_coverage",
            "powerline_coverage",
            "undercurl_coverage",
            "0x259Fu",
        ] {
            assert!(QUAD_WGSL.contains(needle), "missing {needle}");
        }
    }

    #[test]
    fn background_and_kawase_shaders_have_expected_paths() {
        assert!(BACKGROUND_WGSL.contains("textureDimensions(tex)"));
        assert!(BACKGROUND_WGSL.contains("cover_scale"));
        assert!(KAWASE_WGSL.contains("fn kawase"));
        assert!(KAWASE_WGSL.contains("fs_down"));
        assert!(KAWASE_WGSL.contains("fs_down_cover"));
        assert!(KAWASE_WGSL.contains("fs_up"));
        assert!(KAWASE_WGSL.contains("cover_scale"));
        assert!(KAWASE_WGSL.contains("visible"));
        assert!(KAWASE_WGSL.contains("textureSample(tex, samp"));
        assert!(!BACKGROUND_WGSL.contains("globals._pad > 0.5"));
    }

    #[test]
    fn shaders_parse_and_validate_with_naga() {
        for (name, source) in [
            ("quad", QUAD_WGSL),
            ("image", IMAGE_WGSL),
            ("composite", COMPOSITE_WGSL),
            ("background", BACKGROUND_WGSL),
            ("kawase", KAWASE_WGSL),
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(source).unwrap_or_else(|err| {
                panic!("{name} parse failed: {}", err.emit_to_string(source))
            });
            let mut validator = wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            );
            validator
                .validate(&module)
                .unwrap_or_else(|err| panic!("{name} validation failed: {err:?}"));
        }
    }
}
