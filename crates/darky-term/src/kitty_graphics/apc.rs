use super::*;

impl KittyGraphics {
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
                let decoded =
                    match decode_payload(&control, &payload, self.path_resolver.as_deref()) {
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
                    self.reply(None, quiet, true, &format!("i={id},I={image_number};OK"));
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
                let decoded =
                    match decode_payload(&control, &payload, self.path_resolver.as_deref()) {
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
                        image.loading_next_tick = Some(Instant::now() + animation_delay_ms(gap));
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
                                image.loading_next_tick = Some(now + animation_delay_ms(gap));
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

    #[allow(clippy::too_many_arguments)]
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
}
