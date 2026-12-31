use super::*;

impl Terminal {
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
                    width = value.parse::<u8>().unwrap_or(0);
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
        let text: String = payload
            .chars()
            .filter(|c| *c == '\t' || !c.is_control())
            .collect();
        if text.is_empty() {
            return;
        }
        // Kitty's text sizing protocol is also used as an explicit grapheme
        // wrapper: terminals with Unicode core (mode 2027) may emit one
        // `w=1` sequence per grapheme. At normal scale that is exactly an
        // ordinary cell (or a wide cell for w=2); keeping it in scale_meta
        // would render every grapheme as an isolated run and break Arabic
        // joining and RTL shaping. Store it as a regular cell so BiDi layout
        // can group neighbouring cells into one shaped phrase.
        if scale == 1 && num == den && valign == 0 && halign == 0 {
            use unicode_segmentation::UnicodeSegmentation;
            use unicode_width::UnicodeWidthStr;

            let mut graphemes = text.graphemes(true);
            if let (Some(grapheme), None) = (graphemes.next(), graphemes.next()) {
                let grapheme_width = UnicodeWidthStr::width(grapheme);
                let plain_width = grapheme_width.min(2);
                if plain_width > 0 && (width == 0 || width as usize == plain_width) {
                    let cols = self.cols;
                    let (left_m, right_m) = self.horizontal_margins();
                    let mut width = if cols < 2 { 1 } else { plain_width };
                    let auto_wrap = self.auto_wrap;
                    let mut x = self.active_screen().cursor_x;
                    if x + width > right_m && auto_wrap {
                        self.do_wrap();
                        x = self.active_screen().cursor_x;
                    }
                    x = x.clamp(left_m, right_m.saturating_sub(1));
                    if width == 2 && x + 2 > right_m {
                        if !auto_wrap {
                            x = right_m.saturating_sub(2).max(left_m);
                            self.active_screen_mut().cursor_x = x;
                        } else {
                            width = 1;
                        }
                    }
                    let y = self.active_screen().cursor_y;
                    let pen = self.active_screen().pen;
                    let mut cell = Cell::from_pen(&pen);
                    let mut chars = grapheme.chars();
                    if let Some(base) = chars.next() {
                        cell.ch = base;
                        let extra: String = chars.collect();
                        if !extra.is_empty() {
                            cell.extra = Some(extra.into_boxed_str());
                        }
                    }
                    cell.width = width as u8;
                    {
                        let screen = self.active_screen_mut();
                        if let Some(line) = screen.lines.get_mut(y) {
                            if x < cols {
                                line.cells[x] = cell;
                            }
                            if width == 2 && x + 1 < cols {
                                let mut spacer = Cell::from_pen(&pen);
                                spacer.ch = ' ';
                                spacer.width = 0;
                                line.cells[x + 1] = spacer;
                            }
                            if x > 0 && line.cells[x - 1].width == 2 {
                                line.cells[x - 1] = Cell::blank(&pen);
                            }
                            if x + width < cols
                                && line
                                    .cells
                                    .get(x + width)
                                    .is_some_and(Cell::is_spacer)
                            {
                                line.cells[x + width] = Cell::blank(&pen);
                            }
                            line.wrapped = false;
                        }
                        let screen = self.active_screen_mut();
                        screen.cursor_x += width;
                        if screen.cursor_x >= right_m {
                            screen.cursor_x =
                                right_m.saturating_sub(1).min(cols.saturating_sub(1));
                            screen.wrap_next = auto_wrap;
                        }
                    }
                    self.mark_row(y);
                    self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
                    self.last_printed = grapheme.chars().last();
                    return;
                }
            }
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
        let x = self
            .active_screen()
            .cursor_x
            .clamp(left_m, right_m.saturating_sub(1));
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
                    let clean: String =
                        value.chars().filter(|c| !c.is_control()).take(64).collect();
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
                            "type" | "mime" | "m" | "id" | "len" | "size" | "f" | "final"
                            | "last" | "done" | "end" | "loc" | "pw" | "name" => {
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
                self.mime_write = Some((explicit_mime.unwrap_or_default(), bytes, total));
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
                    self.mime_write =
                        Some((incoming_mime.clone().unwrap_or_default(), Vec::new(), total));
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
                                .push(MimeClipboardRequest::Read {
                                    mime,
                                    id: id.clone(),
                                });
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
    let start = target.chars().count();
    for (count, ch) in (start..).zip(text.chars()) {
        if count >= max_chars {
            break;
        }
        target.push(ch);
    }
}

pub(super) fn sanitize_osc5522_mime(input: &str) -> String {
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

pub(super) fn decode_osc5522_mime(raw: &str) -> String {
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
