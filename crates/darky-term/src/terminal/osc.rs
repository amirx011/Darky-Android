use super::*;

impl Terminal {
    /// Drop hyperlink targets no live cell references. Without this the map
    /// grows for the lifetime of the terminal.
    pub(crate) fn prune_hyperlinks(&mut self) {
        if self.hyperlinks.len() < 4096 {
            return;
        }
        let mut used = std::collections::HashSet::new();
        let screens = [&self.primary.lines, &self.alt.lines];
        for lines in screens {
            for line in lines {
                for cell in &line.cells {
                    if let Some(id) = cell.hyperlink {
                        used.insert(id);
                    }
                }
            }
        }
        for line in &self.scrollback.lines {
            for cell in &line.cells {
                if let Some(id) = cell.hyperlink {
                    used.insert(id);
                }
            }
        }
        self.hyperlinks.retain(|id, _| used.contains(id));
        let hyperlinks = &self.hyperlinks;
        self.hyperlink_ids
            .retain(|_, id| hyperlinks.contains_key(id));
    }

    pub(crate) fn osc_dispatch(&mut self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        let mut parts = text.splitn(2, ';');
        let code = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("");
        // Titles are echoed back to the PTY by title-reporting queries, so they
        // must never carry control bytes (OSC terminators, CR/LF, etc.).
        let clean_title = |s: &str| -> String {
            s.chars().filter(|c| !c.is_control()).collect()
        };
        match code {
            "0" => {
                let title = clean_title(rest);
                self.title = title.clone();
                self.icon_title = title;
            }
            "1" => {
                self.icon_title = clean_title(rest);
            }
            "2" => {
                self.title = clean_title(rest);
            }
            "7" => {
                if let Some(cwd) = parse_osc7(rest) {
                    self.cwd = Some(cwd);
                }
            }
            "8" => {
                let mut it = rest.splitn(2, ';');
                let params = it.next().unwrap_or("");
                let uri = it.next().unwrap_or("");
                if uri.is_empty() {
                    self.current_hyperlink = None;
                    self.active_screen_mut().pen.hyperlink = None;
                } else {
                    let client_id = params
                        .split(':')
                        .find_map(|p| p.strip_prefix("id="))
                        .filter(|v| !v.is_empty());
                    self.prune_hyperlinks();
                    // Client ids are arbitrary strings and must never collide
                    // with internal ids; map them to private ones.
                    let link_id = match client_id {
                        Some(cid) => {
                            if let Some(&id) = self.hyperlink_ids.get(cid) {
                                self.hyperlinks.insert(id, uri.to_string());
                                id
                            } else {
                                let id = self.next_hyperlink;
                                self.next_hyperlink = self.next_hyperlink.wrapping_add(1).max(1);
                                self.hyperlinks.insert(id, uri.to_string());
                                self.hyperlink_ids.insert(cid.to_string(), id);
                                id
                            }
                        }
                        None => {
                            let id = self.next_hyperlink;
                            self.next_hyperlink = self.next_hyperlink.wrapping_add(1).max(1);
                            self.hyperlinks.insert(id, uri.to_string());
                            id
                        }
                    };
                    self.current_hyperlink = Some(link_id);
                    self.active_screen_mut().pen.hyperlink = Some(link_id);
                }
            }
            "10" | "11" | "12" | "17" | "19" | "110" | "111" | "112" | "117" | "119" => {
                self.handle_osc_color(code, rest);
            }
            "30001" => {
                // Kitty dynamic color stack: push palette and dynamic colours.
                if self.color_stack.len() >= 10 {
                    self.color_stack.remove(0);
                }
                self.color_stack.push(ColorSnapshot {
                    palette: self.palette,
                    default_fg: self.default_fg,
                    default_bg: self.default_bg,
                    cursor_color: self.cursor_color,
                    selection_bg: self.selection_bg,
                    selection_fg: self.selection_fg,
                });
            }
            "30101" => {
                // Kitty dynamic color stack pop.
                if let Some(snap) = self.color_stack.pop() {
                    self.palette = snap.palette;
                    self.default_fg = snap.default_fg;
                    self.default_bg = snap.default_bg;
                    self.cursor_color = snap.cursor_color;
                    self.selection_bg = snap.selection_bg;
                    self.selection_fg = snap.selection_fg;
                    self.touch_colors();
                    self.mark_all_dirty();
                }
            }
            "4" => {
                self.handle_osc_palette(rest);
            }
            "52" => {
                let mut it = rest.splitn(2, ';');
                let raw_targets = it.next().unwrap_or("c");
                let targets: String = raw_targets
                    .chars()
                    .filter(|c| matches!(c, 'c' | 'p' | 's' | '0'..='7'))
                    .take(16)
                    .collect();
                let targets = if targets.is_empty() {
                    "c".to_string()
                } else {
                    targets
                };
                let data = it.next().unwrap_or("");
                // Any program in the pane can reach this: cap payload size,
                // base64 length and queue depth.
                if self.clipboard_requests.len() >= 4 {
                    return;
                }
                if data == "?" {
                    self.clipboard_requests
                        .push(ClipboardRequest::Read { targets });
                } else if data.len() <= 1_400_000 {
                    use base64::engine::general_purpose::STANDARD;
                    use base64::Engine as _;
                    if let Ok(decoded) = STANDARD.decode(data) {
                        self.clipboard_requests.push(ClipboardRequest::Write {
                            targets,
                            data: decoded,
                        });
                    }
                }
            }
            "5522" => self.handle_osc5522(rest),
            "104" => {
                if rest.is_empty() {
                    self.palette = self.base_palette;
                } else {
                    for idx in rest.split(';').filter_map(|s| s.parse::<usize>().ok()) {
                        if idx < 256 {
                            self.palette[idx] = self.base_palette[idx];
                        }
                    }
                }
                self.touch_colors();
            }
            "133" => {
                // Shell integration markers: mark prompt rows for the UI.
                // Forms: `A`, `B`, `C`, `D`, `D;<exit_code>` (optionally with
                // extra `;aid=...` parameters after the exit code).
                let mut parts = rest.split(';');
                let marker = parts.next().and_then(|p| p.chars().next()).unwrap_or(' ');
                if matches!(marker, 'A' | 'B' | 'C' | 'D') {
                    let y = self.cursor_position().1;
                    let absolute = self.scrolled_lines + y as u64;
                    let oldest = self
                        .scrolled_lines
                        .saturating_sub(self.scrollback.len() as u64);
                    if marker == 'A' {
                        self.prompt_markers.push(absolute);
                        self.prompt_markers.retain(|&m| m >= oldest);
                        while self.prompt_markers.len() > 64 {
                            self.prompt_markers.remove(0);
                        }
                    }
                    let exit_code = if marker == 'D' {
                        parts
                            .next()
                            .and_then(|p| p.split(':').next())
                            .and_then(|p| p.trim().parse::<i32>().ok())
                    } else {
                        None
                    };
                    self.shell_marks.push(ShellMark {
                        kind: marker,
                        abs_row: absolute,
                        exit_code,
                    });
                    self.shell_marks.retain(|m| m.abs_row >= oldest);
                    while self.shell_marks.len() > 512 {
                        self.shell_marks.remove(0);
                    }
                }
            }
            "9" => {
                self.push_notification(String::new(), rest.to_string());
            }
            "66" => self.handle_osc66(rest),
            "99" => self.handle_osc99(rest),
            "777" => {
                let mut parts = rest.splitn(3, ';');
                if parts.next() == Some("notify") {
                    let title = parts.next().unwrap_or("");
                    let body = parts.next().unwrap_or("");
                    if !title.is_empty() || !body.is_empty() {
                        self.push_notification(title.to_string(), body.to_string());
                    }
                }
            }
            "22" => {
                let name = rest.split(';').next().unwrap_or("").trim();
                if name.is_empty() || name.eq_ignore_ascii_case("default") {
                    self.pointer_shape = PointerShape::Default;
                } else if let Some(shape) = PointerShape::from_name(name) {
                    self.pointer_shape = shape;
                }
            }
            "50" => {
                for part in rest.split(';') {
                    let part = part.trim();
                    if let Some(name) = part
                        .strip_prefix("Profile=")
                        .or_else(|| part.strip_prefix("SetProfile="))
                    {
                        let name = name.trim();
                        if !name.is_empty() {
                            self.profile_changes.push(format!("profile={name}"));
                        }
                    } else if let Some(theme) = part.strip_prefix("colors=") {
                        let theme = theme.trim();
                        if !theme.is_empty() {
                            self.profile_changes.push(format!("colors={theme}"));
                        }
                    }
                }
            }
            "633" => {}
            _ => {}
        }
    }

    pub(crate) fn push_notification(&mut self, title: String, body: String) {
        self.push_notification_event(NotificationEvent {
            title,
            body,
            id: None,
            urgency: 1,
            action: NotificationAction::Focus,
            close_reporting: false,
            occasion: NotificationOccasion::Always,
        });
    }

    pub(crate) fn push_notification_event(&mut self, mut event: NotificationEvent) {
        event.title = sanitize_notification(&event.title, 256);
        event.body = sanitize_notification(&event.body, 4096);
        if event.title.is_empty() && event.body.is_empty() {
            return;
        }
        if self.notification_events.len() >= 16 {
            self.notification_events.remove(0);
        }
        self.notification_events.push(event);
    }

    pub(crate) fn handle_osc66(&mut self, rest: &str) {
        use unicode_width::UnicodeWidthChar;

        let mut split = rest.splitn(2, ';');
        let metadata = split.next().unwrap_or("");
        let payload = split.next().unwrap_or("");
        if payload.is_empty() {
            return;
        }
        let mut scale: u8 = 1;
        let mut width: u8 = 0;
        let mut num: u8 = 1;
        let mut den: u8 = 1;
        let mut valign: u8 = 0;
        let mut halign: u8 = 0;
        for part in metadata.split(':') {
            let Some((key, value)) = part.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key {
                "s" => {
                    scale = value.parse::<u8>().unwrap_or(1).clamp(1, 7);
                }
                "w" => {
                    width = value.parse::<u8>().unwrap_or(0).min(255);
                }
                "n" => {
                    num = value.parse::<u8>().unwrap_or(1).max(1);
                }
                "d" => {
                    den = value.parse::<u8>().unwrap_or(1).max(1);
                }
                "v" => {
                    valign = value.parse::<u8>().unwrap_or(0).min(2);
                }
                "h" => {
                    halign = value.parse::<u8>().unwrap_or(0).min(2);
                }
                _ => {}
            }
        }
        let text: String = payload.chars().filter(|c| *c == '\t' || !c.is_control()).collect();
        if text.is_empty() {
            return;
        }
        let eff_scale = (scale as f32 * num as f32 / den as f32).max(1.0);
        let text_cols: usize = text
            .chars()
            .map(|c| c.width().unwrap_or(1).max(1))
            .sum::<usize>()
            .max(1);
        let cols = self.cols;
        let (left_m, right_m) = self.horizontal_margins();
        let usable = right_m.saturating_sub(left_m).max(1);
        let natural_span = if width > 0 {
            width as usize
        } else {
            (text_cols as f32 * eff_scale).ceil() as usize
        }
        .clamp(1, usable)
        .min(cols.max(1))
        .min(u16::MAX as usize);
        let span_rows = (scale as usize).clamp(1, self.rows.max(1));
        // Inline scaled text wraps to the next line when it does not fit.
        {
            let x = self.active_screen().cursor_x;
            if x + natural_span > right_m && self.auto_wrap {
                self.do_wrap();
            }
        }
        let x = self.active_screen().cursor_x.clamp(left_m, right_m.saturating_sub(1));
        let span_cols = natural_span.min(right_m.saturating_sub(x).max(1));
        let y = self.active_screen().cursor_y;
        let overflow = (y + span_rows).saturating_sub(self.rows);
        if overflow > 0 {
            self.scroll_up(overflow);
            // Scroll the cursor up with the content so the full block starts
            // at the pre-scroll row instead of pinning to the bottom row.
            let y = self.active_screen().cursor_y.saturating_sub(overflow);
            self.active_screen_mut().cursor_y = y;
        }
        let y = self.active_screen().cursor_y;
        let span_rows = span_rows.min(self.rows.saturating_sub(y).max(1));
        let pen = self.active_screen().pen;
        let origin_meta = TextScaleMeta {
            scale,
            width,
            num,
            den,
            valign,
            halign,
            is_origin: true,
            span_cols: span_cols as u16,
            span_rows: span_rows as u8,
            text: text.clone(),
        };
        let covered_meta = TextScaleMeta {
            scale,
            width,
            num,
            den,
            valign,
            halign,
            is_origin: false,
            span_cols: span_cols as u16,
            span_rows: span_rows as u8,
            text: String::new(),
        };
        let auto_wrap = self.auto_wrap;
        {
            let screen = self.active_screen_mut();
            for row_offset in 0..span_rows {
                let Some(line) = screen.lines.get_mut(y + row_offset) else {
                    break;
                };
                for col_offset in 0..span_cols {
                    let Some(cell) = line.cells.get_mut(x + col_offset) else {
                        break;
                    };
                    let mut fresh = Cell::blank(&pen);
                    if row_offset == 0 && col_offset == 0 {
                        fresh.ch = text.chars().next().unwrap_or(' ');
                        fresh.width = 1;
                        fresh.scale_meta = Some(Box::new(origin_meta.clone()));
                    } else {
                        fresh.ch = ' ';
                        fresh.width = 0;
                        fresh.scale_meta = Some(Box::new(covered_meta.clone()));
                    }
                    *cell = fresh;
                }
            }
            let end = x + span_cols;
            screen.cursor_x = if end >= right_m {
                right_m.saturating_sub(1).max(left_m)
            } else {
                end
            };
            screen.wrap_next = end >= right_m && auto_wrap;
        }
        self.mark_rows(y, y + span_rows.saturating_sub(1));
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
        self.last_printed = text.chars().last();
    }

    pub(crate) fn handle_osc99(&mut self, rest: &str) {
        use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
        use base64::Engine as _;

        let mut split = rest.splitn(2, ';');
        let metadata = split.next().unwrap_or("");
        let raw_payload = split.next().unwrap_or("");
        let mut id: Option<String> = None;
        let mut done = true;
        let mut part = "body";
        let mut base64_payload = false;
        let mut urgency: Option<u8> = None;
        let mut action: Option<NotificationAction> = None;
        let mut close_reporting: Option<bool> = None;
        let mut occasion: Option<NotificationOccasion> = None;
        for item in metadata.split(':') {
            let Some((key, value)) = item.split_once('=') else {
                continue;
            };
            match key {
                "i" => {
                    let clean: String = value
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(64)
                        .collect();
                    if !clean.is_empty() {
                        id = Some(clean);
                    }
                }
                "d" => done = value != "0",
                "p" => part = value,
                "e" => base64_payload = value == "1",
                "u" => {
                    urgency = match value {
                        "0" => Some(0),
                        "1" => Some(1),
                        "2" => Some(2),
                        _ => value.parse::<u8>().ok().map(|v| v.min(2)),
                    };
                }
                "a" => {
                    action = if value.split(',').any(|v| v.trim() == "report") {
                        Some(NotificationAction::Report)
                    } else if value.split(',').any(|v| v.trim() == "focus") {
                        Some(NotificationAction::Focus)
                    } else {
                        None
                    };
                }
                "c" => {
                    close_reporting = Some(matches!(value, "1" | "true" | "yes"));
                }
                "o" => {
                    occasion = match value {
                        "unfocused" => Some(NotificationOccasion::Unfocused),
                        "invisible" => Some(NotificationOccasion::Invisible),
                        "always" => Some(NotificationOccasion::Always),
                        _ => None,
                    };
                }
                _ => {}
            }
        }
        let reply_id = id.clone().unwrap_or_else(|| "0".to_string());
        match part {
            "?" => {
                self.push_response(
                    format!(
                        "\x1b]99;i={reply_id}:p=?;a=focus,report:o=always,unfocused:u=0,1,2:p=title,body,close,alive\x1b\\"
                    )
                    .as_bytes(),
                );
                return;
            }
            "close" => {
                if let Some(id) = &id {
                    self.osc99_pending.retain(|pending| &pending.id != id);
                } else {
                    self.osc99_pending.clear();
                }
                return;
            }
            "alive" => {
                return;
            }
            _ => {}
        }
        let decoded = if base64_payload {
            if raw_payload.is_empty() {
                String::new()
            } else if let Ok(bytes) = STANDARD.decode(raw_payload) {
                String::from_utf8_lossy(&bytes).into_owned()
            } else if let Ok(bytes) = STANDARD_NO_PAD.decode(raw_payload) {
                String::from_utf8_lossy(&bytes).into_owned()
            } else {
                return;
            }
        } else {
            raw_payload.to_string()
        };
        let payload: String = decoded
            .chars()
            .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
            .collect();

        if let Some(id) = id {
            let index = match self
                .osc99_pending
                .iter()
                .position(|pending| pending.id == id)
            {
                Some(index) => index,
                None => {
                    if self.osc99_pending.len() >= 8 {
                        self.osc99_pending.remove(0);
                    }
                    self.osc99_pending.push(PendingNotification {
                        id: id.clone(),
                        event: NotificationEvent {
                            title: String::new(),
                            body: String::new(),
                            id: Some(id.clone()),
                            urgency: 1,
                            action: NotificationAction::Focus,
                            close_reporting: false,
                            occasion: NotificationOccasion::Always,
                        },
                    });
                    self.osc99_pending.len() - 1
                }
            };
            {
                let event = &mut self.osc99_pending[index].event;
                if let Some(urgency) = urgency {
                    event.urgency = urgency;
                }
                if let Some(action) = action {
                    event.action = action;
                }
                if let Some(close_reporting) = close_reporting {
                    event.close_reporting = close_reporting;
                }
                if let Some(occasion) = occasion {
                    event.occasion = occasion;
                }
                if part == "title" {
                    append_capped(&mut event.title, &payload, 256);
                } else {
                    append_capped(&mut event.body, &payload, 4096);
                }
            }
            if done {
                let pending = self.osc99_pending.remove(index);
                self.push_notification_event(pending.event);
            }
        } else {
            let event = NotificationEvent {
                title: if part == "title" {
                    payload.clone()
                } else {
                    String::new()
                },
                body: if part == "title" {
                    String::new()
                } else {
                    payload
                },
                id: None,
                urgency: urgency.unwrap_or(1),
                action: action.unwrap_or(NotificationAction::Focus),
                close_reporting: close_reporting.unwrap_or(false),
                occasion: occasion.unwrap_or(NotificationOccasion::Always),
            };
            self.push_notification_event(event);
        }
    }

    pub(crate) fn handle_osc5522(&mut self, rest: &str) {
        use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
        use base64::Engine as _;

        let mut kind = "";
        let mut mime_raw = "";
        let mut id: Option<String> = None;
        let mut total: Option<usize> = None;
        let mut last = false;
        let mut pairs: Vec<(&str, &str)> = Vec::new();
        let mut legacy_payload = String::new();
        let mut colon_payload: Option<&str> = None;
        let mut data_value: Option<&str> = None;

        let colon_split = rest.split_once(';');
        let colon_style = match colon_split {
            Some((head, _)) => head.contains(':'),
            None => rest.contains(':') && rest.contains('='),
        };
        if colon_style {
            let head = colon_split.map_or(rest, |(head, _)| head);
            for field in head.split(':') {
                if let Some((key, value)) = field.split_once('=') {
                    pairs.push((key, value));
                }
            }
            colon_payload = colon_split.map(|(_, tail)| tail);
        } else {
            let mut payload_started = false;
            for field in rest.split(';') {
                if !payload_started {
                    if let Some((key, value)) = field.split_once('=') {
                        match key {
                            "type" | "mime" | "m" | "id" | "len" | "size" | "f"
                            | "final" | "last" | "done" | "end" | "loc" | "pw" | "name" => {
                                pairs.push((key, value));
                                continue;
                            }
                            "data" => {
                                legacy_payload.push_str(value);
                                payload_started = true;
                                continue;
                            }
                            _ => {}
                        }
                    }
                }
                payload_started = true;
                legacy_payload.push_str(field);
            }
        }

        for (key, value) in pairs {
            match key {
                "type" => kind = value,
                "mime" | "m" => mime_raw = value,
                "id" => {
                    if !value.is_empty() && value.len() <= 64 {
                        id = Some(value.to_string());
                    }
                }
                "len" | "size" => total = value.parse::<usize>().ok(),
                "f" | "final" | "last" | "done" | "end" => last = value != "0",
                "data" => data_value = Some(value),
                _ => {}
            }
        }

        let payload: &str = if colon_style {
            data_value.or(colon_payload).unwrap_or("")
        } else {
            &legacy_payload
        };
        let explicit_mime = if mime_raw.is_empty() {
            None
        } else {
            Some(decode_osc5522_mime(mime_raw))
        };
        let decoded = if payload.is_empty() {
            Some(Vec::new())
        } else if let Ok(bytes) = STANDARD.decode(payload) {
            Some(bytes)
        } else {
            STANDARD_NO_PAD.decode(payload).ok()
        };
        const MAX_MIME_BYTES: usize = 4 * 1024 * 1024;
        match kind {
            "write" => {
                if explicit_mime.is_none() {
                    // Standard Kitty multi-packet write initiation:
                    // `type=write;<base64-mime-list>` offers MIME types and the
                    // actual clipboard payload arrives in `type=wdata` chunks.
                    // Never treat the MIME list itself as clipboard content.
                    let offered_mime = decoded
                        .as_deref()
                        .and_then(|bytes| std::str::from_utf8(bytes).ok())
                        .and_then(|list| list.split_whitespace().next())
                        .map(sanitize_osc5522_mime)
                        .unwrap_or_default();
                    self.mime_write = Some((offered_mime, Vec::new(), total));
                    return;
                }
                let bytes = decoded.unwrap_or_default();
                let had_payload = !payload.is_empty() || !bytes.is_empty();
                self.mime_write = Some((
                    explicit_mime.unwrap_or_default(),
                    bytes,
                    total,
                ));
                let complete = last
                    || self
                        .mime_write
                        .as_ref()
                        .is_some_and(|(_, data, len)| match len {
                            Some(expected) => data.len() >= *expected,
                            None => had_payload,
                        });
                if complete {
                    if let Some((mime, data, _)) = self.mime_write.take() {
                        let mime = if mime.is_empty() {
                            "text/plain".to_string()
                        } else {
                            mime
                        };
                        self.push_mime_write(mime, data);
                    }
                }
            }
            "wdata" => {
                let Some(bytes) = decoded else { return };
                let incoming_mime = explicit_mime.clone();
                if let Some(incoming) = &incoming_mime {
                    if self
                        .mime_write
                        .as_ref()
                        .is_some_and(|(current, _, _)| !current.is_empty() && current != incoming)
                    {
                        if let Some((mime, data, _)) = self.mime_write.take() {
                            self.push_mime_write(mime, data);
                        }
                    }
                }
                if self.mime_write.is_none() {
                    self.mime_write = Some((
                        incoming_mime.clone().unwrap_or_default(),
                        Vec::new(),
                        total,
                    ));
                } else if let Some((current_mime, _, len)) = &mut self.mime_write {
                    if current_mime.is_empty() {
                        if let Some(incoming) = &incoming_mime {
                            *current_mime = incoming.clone();
                        }
                    }
                    if len.is_none() {
                        *len = total;
                    }
                }
                let end_packet = payload.is_empty() && mime_raw.is_empty();
                let mut flush = last || end_packet;
                if let Some((_, data, len)) = &mut self.mime_write {
                    if data.len().saturating_add(bytes.len()) <= MAX_MIME_BYTES {
                        data.extend_from_slice(&bytes);
                    } else {
                        flush = true;
                    }
                    if len.is_some_and(|n| data.len() >= n) {
                        flush = true;
                    }
                }
                if flush {
                    if let Some((mime, data, _)) = self.mime_write.take() {
                        let mime = if mime.is_empty() {
                            "text/plain".to_string()
                        } else {
                            mime
                        };
                        self.push_mime_write(mime, data);
                    }
                }
            }
            "read" => {
                if payload.is_empty() {
                    let mime = explicit_mime.unwrap_or_else(|| "text/plain".to_string());
                    if self.mime_clipboard_requests.len() < 4 {
                        self.mime_clipboard_requests
                            .push(MimeClipboardRequest::Read { mime, id });
                    }
                } else if let Some(bytes) = decoded {
                    if let Ok(list) = String::from_utf8(bytes) {
                        for token in list.split_whitespace() {
                            if self.mime_clipboard_requests.len() >= 4 {
                                break;
                            }
                            let mime = sanitize_osc5522_mime(token);
                            self.mime_clipboard_requests
                                .push(MimeClipboardRequest::Read { mime, id: id.clone() });
                        }
                    }
                }
            }
            // `rdata` is a terminal-to-application reply; apps may echo it in
            // tests but it carries no request for the host.
            "rdata" => {}
            _ => {}
        }
    }

    pub(crate) fn push_mime_write(&mut self, mime: String, data: Vec<u8>) {
        const MAX_MIME_BYTES: usize = 4 * 1024 * 1024;
        if data.len() <= MAX_MIME_BYTES && self.mime_clipboard_requests.len() < 4 {
            self.mime_clipboard_requests
                .push(MimeClipboardRequest::Write { mime, data });
        }
    }

    pub(crate) fn handle_osc_color(&mut self, code: &str, rest: &str) {
        // XTerm allows chaining dynamic colour parameters after the first
        // code: OSC 10 ; fg ; bg ; cursor ST sets 10, 11 and 12 in turn.
        if let Ok(base) = code.parse::<usize>() {
            if (10..=19).contains(&base) {
                let mut changed = false;
                let mut selection_changed = false;
                for (offset, spec) in rest.split(';').enumerate() {
                    let index = base + offset;
                    if index > 19 {
                        break;
                    }
                    if spec == "?" {
                        let Some(rgb) = self.dynamic_color(index) else {
                            continue;
                        };
                        self.push_response(
                            format!("\x1b]{};{}\x1b\\", index, format_rgb_osc(rgb)).as_bytes(),
                        );
                        continue;
                    }
                    let Some(rgb) = parse_osc_color(spec) else {
                        continue;
                    };
                    match index {
                        10 => {
                            self.default_fg = rgb;
                            changed = true;
                        }
                        11 => {
                            self.default_bg = rgb;
                            changed = true;
                        }
                        12 => {
                            self.cursor_color = rgb;
                            changed = true;
                        }
                        17 => {
                            self.selection_bg = Some(rgb);
                            changed = true;
                            selection_changed = true;
                        }
                        19 => {
                            self.selection_fg = Some(rgb);
                            changed = true;
                            selection_changed = true;
                        }
                        _ => {}
                    }
                }
                if changed {
                    self.touch_colors();
                }
                if selection_changed {
                    self.dirty = true;
                }
                return;
            }
        }
        match code {
            "110" => {
                self.default_fg = if self.reverse_video {
                    self.base_bg
                } else {
                    self.base_fg
                };
                self.touch_colors();
            }
            "111" => {
                self.default_bg = if self.reverse_video {
                    self.base_fg
                } else {
                    self.base_bg
                };
                self.touch_colors();
            }
            "112" => {
                self.cursor_color = self.base_cursor;
                self.touch_colors();
            }
            "117" => {
                self.selection_bg = None;
                self.touch_colors();
                self.dirty = true;
            }
            "119" => {
                self.selection_fg = None;
                self.touch_colors();
                self.dirty = true;
            }
            _ => {}
        }
    }

    fn dynamic_color(&self, index: usize) -> Option<Rgb> {
        match index {
            10 => Some(self.default_fg),
            11 => Some(self.default_bg),
            12 => Some(self.cursor_color),
            17 => Some(self.selection_bg.unwrap_or(self.base_bg)),
            19 => Some(self.selection_fg.unwrap_or(self.base_fg)),
            _ => None,
        }
    }

    pub(crate) fn handle_osc_palette(&mut self, rest: &str) {
        let mut out = String::new();
        let mut changed = false;
        let mut parts = rest.split(';');
        while let Some(idx_str) = parts.next() {
            let Ok(idx) = idx_str.parse::<usize>() else {
                continue;
            };
            let Some(spec) = parts.next() else {
                break;
            };
            if idx >= 256 {
                continue;
            }
            if spec == "?" {
                out.push_str(&format!(
                    "\x1b]4;{};{}\x1b\\",
                    idx,
                    format_rgb_osc(self.palette[idx])
                ));
            } else if let Some(rgb) = parse_osc_color(spec) {
                self.palette[idx] = rgb;
                changed = true;
            }
        }
        if changed {
            self.touch_colors();
        }
        if !out.is_empty() {
            self.push_response(out.as_bytes());
        }
    }
}

pub(crate) fn decode_hex(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let nibble = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    };
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        out.push(nibble(bytes[i])? << 4 | nibble(bytes[i + 1])?);
        i += 2;
    }
    Some(out)
}

pub(crate) fn encode_hex(bytes: &[u8]) -> Vec<u8> {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = Vec::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize]);
        out.push(DIGITS[(byte & 0x0f) as usize]);
    }
    out
}

pub(crate) fn sanitize_notification(input: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    for ch in input.chars() {
        if count >= max_chars {
            break;
        }
        if ch == '\n' || ch == '\t' || !ch.is_control() {
            out.push(ch);
            count += 1;
        }
    }
    out.trim().to_string()
}

pub(crate) fn append_capped(target: &mut String, text: &str, max_chars: usize) {
    let mut count = target.chars().count();
    for ch in text.chars() {
        if count >= max_chars {
            break;
        }
        target.push(ch);
        count += 1;
    }
}

fn sanitize_osc5522_mime(input: &str) -> String {
    let mime: String = input
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '+' | '-' | '.'))
        .take(64)
        .collect();
    if mime.is_empty() {
        "text/plain".to_string()
    } else {
        mime
    }
}

fn decode_osc5522_mime(raw: &str) -> String {
    use base64::Engine as _;
    if !raw.is_empty()
        && raw.len().is_multiple_of(4)
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
    {
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(raw) {
            if let Ok(text) = String::from_utf8(bytes) {
                let text = text.trim();
                if text.contains('/')
                    && text.bytes().all(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'/' | b'+' | b'-' | b'.')
                    })
                {
                    return sanitize_osc5522_mime(text);
                }
            }
        }
    }
    sanitize_osc5522_mime(raw)
}

pub(crate) fn parse_osc_color(spec: &str) -> Option<Rgb> {
    let spec = spec.trim();
    if let Some(hex) = spec.strip_prefix('#') {
        if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some([r, g, b]);
        }
        if spec == "#?" {
            return None;
        }
    }
    if let Some(rest) = spec.strip_prefix("rgb:") {
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() == 3 {
            let scale = |s: &str| -> Option<u8> {
                if s.is_empty() || s.len() > 4 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                let value = u32::from_str_radix(s, 16).ok()?;
                let max = (1u32 << (4 * s.len())) - 1;
                Some(((value * 255 + max / 2) / max) as u8)
            };
            return Some([scale(parts[0])?, scale(parts[1])?, scale(parts[2])?]);
        }
    }
    None
}

pub(crate) fn format_rgb_osc(rgb: Rgb) -> String {
    format!(
        "rgb:{:04x}/{:04x}/{:04x}",
        rgb[0] as u16 * 257,
        rgb[1] as u16 * 257,
        rgb[2] as u16 * 257
    )
}


/// Parse an OSC 7 working-directory URI. RFC 8089 style
/// `file://host/abs/path` is accepted, query/fragment components are dropped,
/// and only absolute, valid UTF-8 paths survive strict percent-decoding.
pub(crate) fn parse_osc7(rest: &str) -> Option<String> {
    let raw = rest
        .split(|ch| ch == '?' || ch == '#')
        .next()
        .unwrap_or("");
    if raw.len() < 7 || !raw.as_bytes()[..7].eq_ignore_ascii_case(b"file://") {
        return None;
    }
    let after_scheme = &raw[7..];
    let slash = after_scheme.find('/')?;
    let host = &after_scheme[..slash];
    if host
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace() || matches!(ch, '@' | '\\'))
    {
        return None;
    }
    let path = &after_scheme[slash..];
    if !path.starts_with('/') || path.is_empty() {
        return None;
    }
    let decoded = percent_decode(path)?;
    if decoded.is_empty()
        || !decoded.starts_with('/')
        || decoded.chars().any(|ch| ch.is_control() || ch == '\0')
    {
        return None;
    }
    Some(decoded)
}

/// Strict percent-decoding: malformed `%` escapes and decoded invalid UTF-8
/// are rejected instead of being silently preserved or replaced.
pub(crate) fn percent_decode(s: &str) -> Option<String> {
    fn hex(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let high = bytes.get(i + 1).copied().and_then(hex)?;
            let low = bytes.get(i + 2).copied().and_then(hex)?;
            out.push((high << 4) | low);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc7_parsing_is_strict_about_host_percent_and_utf8() {
        assert_eq!(
            parse_osc7("file://host/tmp/some%20dir"),
            Some("/tmp/some dir".to_string())
        );
        assert_eq!(
            parse_osc7("FILE:///tmp/%C3%A9?x=1#frag"),
            Some("/tmp/é".to_string())
        );
        assert_eq!(parse_osc7("file://host/"), Some("/".to_string()));
        assert_eq!(parse_osc7("file://host"), None);
        assert_eq!(parse_osc7("file://bad host/tmp"), None);
        assert_eq!(parse_osc7("file://user@host/tmp"), None);
        assert_eq!(parse_osc7("file://host\\tmp/a"), None);
        assert_eq!(parse_osc7("https://host/tmp"), None);
        assert_eq!(parse_osc7("file://host/tmp/%ZZ"), None);
        assert_eq!(parse_osc7("file://host/tmp/%aé"), None);
        assert_eq!(parse_osc7("file://host/tmp/%FF"), None);
        assert_eq!(parse_osc7("file://host/tmp/%0Aevil"), None);
        assert_eq!(percent_decode("a%2Fb"), Some("a/b".to_string()));
        assert_eq!(percent_decode("a%2"), None);
        assert_eq!(percent_decode("%FF"), None);
    }
}
