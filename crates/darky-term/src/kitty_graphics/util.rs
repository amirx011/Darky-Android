use super::*;

pub(super) fn placement_intersects_cell(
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

pub(super) fn placement_grid_rect(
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
pub(super) fn composite_rect(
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
                let num = src[si + c] as u32 * sa * 255 + dst[di + c] as u32 * da * inv_sa;
                dst[di + c] = ((num + denom / 2) / denom).min(255) as u8;
            }
            dst[di + 3] = out_a.min(255) as u8;
        }
    }
}

pub(super) fn decode_base64_ws(input: &str) -> Result<Vec<u8>, &'static str> {
    let filtered: Vec<u8> = input
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    STANDARD
        .decode(&filtered)
        .map_err(|_| "EBADB64:invalid base64 payload")
}

pub(super) fn decode_payload(
    control: &[(String, String)],
    payload: &str,
    resolver: Option<&PathResolver>,
) -> Result<(u32, u32, Vec<u8>), &'static str> {
    let get = |key: &str| -> Option<&str> {
        control
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    let format = get("f").and_then(|v| v.parse::<u32>().ok()).unwrap_or(32);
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
        24 | 32 => {
            decode_raw(&bytes, format, get("s"), get("v")).ok_or("EDECODE:could not decode image")
        }
        100 => decode_png(&bytes).ok_or("EDECODE:could not decode image"),
        _ => Err("EDECODE:could not decode image"),
    }
}

pub(super) fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub(super) fn lexical_normalize(path: &Path) -> PathBuf {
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

pub(super) fn temp_host_roots() -> Vec<PathBuf> {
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

pub(super) fn allowed_host_roots() -> Vec<PathBuf> {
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

pub(super) fn path_allowed_by_roots(path: &Path, roots: &[PathBuf], reject_hidden: bool) -> bool {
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
                    std::path::Component::Normal(part) => part.to_string_lossy().starts_with('.'),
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

pub(super) fn allowed_host_path(path: &Path) -> bool {
    path_allowed_by_roots(path, &allowed_host_roots(), true)
}

pub(super) fn allowed_temp_path(path: &Path) -> bool {
    path_allowed_by_roots(path, &temp_host_roots(), true)
}

pub(super) fn path_contains_parent_dir(raw: &str) -> bool {
    raw.split('/').any(|part| part == "..")
}

pub(super) fn load_external_payload(
    transmit: &str,
    b64_path: &str,
    size_limit: Option<usize>,
    offset: u64,
    resolver: Option<&PathResolver>,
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
            let host_filename = host_path.file_name().and_then(|name| name.to_str());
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

pub(super) fn decode_raw(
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

pub(super) fn decode_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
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
