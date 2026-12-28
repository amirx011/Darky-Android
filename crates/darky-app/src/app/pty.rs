use crate::*;

impl App {
    pub(crate) fn send_active(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let table: Vec<(usize, usize, bool, bool)> = self
            .tabs
            .iter()
            .map(|tab| (tab.id, tab.group, tab.pty.is_some(), tab.read_only))
            .collect();
        let targets = broadcast_target_indices(&table, self.active, &self.broadcast);
        let active_read_only = self.tabs.get(self.active).is_some_and(|tab| tab.read_only);
        if data.contains(&0x13) || data.contains(&0x11) {
            let ixon = self
                .tabs
                .get(self.active)
                .and_then(|tab| tab.pty)
                .map(|id| self.pty.flow_control_enabled(id))
                .unwrap_or(false);
            if let Some(tab) = self.tabs.get_mut(self.active) {
                if !tab.read_only {
                    if let Some(paused) = flow_control_transition(data, ixon) {
                        tab.flow_paused = paused;
                        self.request_redraw();
                    }
                }
            }
        }
        let pty = Arc::clone(&self.pty);
        let mut ids: Vec<u32> = Vec::new();
        for index in targets {
            if let Some(id) = self.tabs.get(index).and_then(|tab| tab.pty) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        for id in ids {
            if let Err(err) = pty.write_bytes(id, data) {
                eprintln!("darky: write failed: {err}");
            }
        }
        if active_read_only {
            let msg = messages(self.lang);
            self.show_toast(msg.read_only_toast, true);
        }
    }

    pub(crate) fn process_tab_effects(&mut self, index: usize) {
        let mut cwd_changed = false;
        let (
            responses,
            clipboard_requests,
            mime_requests,
            notifications,
            window_ops,
            bell,
            profile_changes,
            tab_id,
            pty_id,
            finish_notice,
        ) = {
            let Some(tab) = self.tabs.get_mut(index) else {
                return;
            };
            let responses = tab.terminal.take_responses();
            let clipboard_requests = tab.terminal.take_clipboard_requests();
            let mime_requests = tab.terminal.take_mime_clipboard_requests();
            let notifications = tab.terminal.take_notification_events();
            let window_ops = tab.terminal.take_window_ops();
            let bell = tab.terminal.take_bell();
            let profile_changes = tab.terminal.take_profile_changes();
            let tab_id = tab.id;
            let pty_id = tab.pty;
            if !responses.is_empty() {
                if let Some(pid) = pty_id {
                    let _ = self.pty.write_bytes(pid, &responses);
                }
            }
            if let Some(cwd) = tab.terminal.cwd.take() {
                if !cwd.is_empty() && cwd != tab.cwd {
                    tab.cwd = cwd;
                    tab.title = directory_title(&tab.cwd);
                    cwd_changed = true;
                }
            }
            let marks_len = tab.terminal.shell_marks().len();
            let finish_notice = if tab.monitor_finish {
                new_finish_mark(tab.terminal.shell_marks(), tab.seen_shell_marks)
                    .map(|code| (tab_display_title(tab), code))
            } else {
                None
            };
            tab.seen_shell_marks = marks_len;
            (
                responses,
                clipboard_requests,
                mime_requests,
                notifications,
                window_ops,
                bell,
                profile_changes,
                tab_id,
                pty_id,
                finish_notice,
            )
        };
        let _ = responses;
        if cwd_changed {
            self.schedule_session_save();
            self.request_redraw();
        }
        self.handle_clipboard_requests(tab_id, pty_id, clipboard_requests);
        self.handle_mime_clipboard_requests(tab_id, pty_id, mime_requests);
        self.handle_notification_events(tab_id, notifications);
        for op in window_ops {
            self.apply_window_op(op);
        }
        for change in profile_changes {
            self.apply_profile_change(tab_id, &change);
        }
        if bell {
            self.on_tab_bell(index);
        }
        if let Some((title, code)) = finish_notice {
            let (title, body) = finish_notice_messages(self.lang, &title, code);
            self.show_toast(body.clone(), false);
            self.post_tab_alert(&title, &body);
            self.request_redraw();
        }
    }

    pub(crate) fn post_tab_alert(&self, title: &str, body: &str) {
        #[cfg(target_os = "android")]
        crate::android::post_notification(title, body);
        #[cfg(not(target_os = "android"))]
        {
            let _ = (title, body);
        }
    }

    pub(crate) fn on_tab_bell(&mut self, index: usize) {
        let (active, mode, title) = {
            let Some(tab) = self.tabs.get_mut(index) else {
                return;
            };
            let active = index == self.active;
            tab.has_bell_badge = bell_badge_state(active);
            (active, tab.bell_mode, tab_display_title(tab))
        };
        if matches!(mode, BellMode::Haptic | BellMode::Audible) {
            #[cfg(target_os = "android")]
            crate::android::trigger_bell(mode);
            #[cfg(not(target_os = "android"))]
            let _ = mode;
        }
        if bell_notifies(self.focused) {
            let (title, body) = bell_notification_messages(self.lang, &title);
            self.post_tab_alert(&title, &body);
        } else if active {
            self.request_redraw();
        }
    }

    pub(crate) fn handle_notification_events(
        &mut self,
        tab_id: usize,
        events: Vec<NotificationEvent>,
    ) {
        for event in events {
            if !notification_allowed(event.occasion, self.focused) {
                continue;
            }
            if let Some(id) = &event.id {
                if self.notification_tabs.len() >= 128 && !self.notification_tabs.contains_key(id) {
                    self.notification_tabs.pop_first();
                }
                let report = event.action == NotificationAction::Report;
                self.notification_tabs.insert(id.clone(), (tab_id, report));
            }
            #[cfg(target_os = "android")]
            {
                let title = if event.title.is_empty() {
                    "Darky"
                } else {
                    event.title.as_str()
                };
                crate::android::post_notification_rich(
                    title,
                    &event.body,
                    event.id.as_deref(),
                    event.urgency,
                );
            }
            #[cfg(not(target_os = "android"))]
            {
                let _ = (&event.title, &event.body, event.urgency);
            }
        }
    }

    /// Handle a clicked Android notification (also used by unit tests).
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn notification_clicked(&mut self, id: &str) {
        let Some((tab_id, report)) = self.notification_tabs.remove(id) else {
            return;
        };
        let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
            return;
        };
        self.select_tab(index);
        if report {
            let pty_id = self.tabs.get(index).and_then(|tab| tab.pty);
            if let Some(pid) = pty_id {
                let reply = format!("\x1b]99;i={id};\x1b\\");
                let _ = self.pty.write_bytes(pid, reply.as_bytes());
            }
        }
        self.request_redraw();
    }

    pub(crate) fn handle_clipboard_requests(
        &mut self,
        tab_id: usize,
        pty_id: Option<u32>,
        requests: Vec<ClipboardRequest>,
    ) {
        for request in requests {
            match request {
                ClipboardRequest::Write { targets, data } => {
                    if self.config.allow_osc52 {
                        self.apply_clipboard_write(&targets, &data);
                    }
                }
                ClipboardRequest::Read { targets } => {
                    match self.config.osc52_read_policy.as_str() {
                        "on" => {
                            let text = self.read_clipboard_target(&targets);
                            self.send_osc52_read_reply(pty_id, &targets, &text);
                        }
                        "ask" if self.pending_clipboard_read.is_none() => {
                            self.pending_clipboard_read = Some(PendingClipboardRead {
                                tab_id,
                                kind: ClipboardReadKind::Osc52 { targets },
                            });
                            self.set_soft_keyboard(false);
                            self.request_redraw();
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    pub(crate) fn apply_clipboard_write(&mut self, targets: &str, data: &[u8]) {
        let Ok(text) = String::from_utf8(data.to_vec()) else {
            return;
        };
        let (system, primary, cuts) = clipboard_write_destinations(targets);
        if system {
            let _ = self.clipboard_store(text.clone());
        }
        if primary {
            self.virtual_primary = text.clone();
        }
        for index in cuts {
            self.cut_buffers[index] = text.clone();
        }
    }

    pub(crate) fn read_clipboard_target(&mut self, targets: &str) -> String {
        match clipboard_read_source(targets) {
            ClipboardReadSource::System => self.clipboard_fetch().unwrap_or_default(),
            ClipboardReadSource::Primary => self.virtual_primary.clone(),
            ClipboardReadSource::Cut(index) => self.cut_buffers[index].clone(),
        }
    }

    pub(crate) fn send_osc52_read_reply(&mut self, pty_id: Option<u32>, targets: &str, text: &str) {
        if let Some(pid) = pty_id {
            let reply = encode_osc52_reply(targets, text);
            let _ = self.pty.write_bytes(pid, &reply);
        }
    }

    pub(crate) fn handle_mime_clipboard_requests(
        &mut self,
        tab_id: usize,
        pty_id: Option<u32>,
        requests: Vec<MimeClipboardRequest>,
    ) {
        for request in requests {
            match request {
                MimeClipboardRequest::Write { mime, data } => {
                    if self.config.allow_osc52 {
                        self.apply_mime_clipboard_write(&mime, &data);
                    }
                }
                MimeClipboardRequest::Read { mime, id } => {
                    match self.config.osc52_read_policy.as_str() {
                        "on" => self.send_mime_read_reply(pty_id, &mime, id.as_deref()),
                        "ask" if self.pending_clipboard_read.is_none() => {
                            self.pending_clipboard_read = Some(PendingClipboardRead {
                                tab_id,
                                kind: ClipboardReadKind::Mime { mime, id },
                            });
                            self.set_soft_keyboard(false);
                            self.request_redraw();
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    pub(crate) fn apply_mime_clipboard_write(&mut self, mime: &str, data: &[u8]) {
        self.mime_clipboard.insert(mime.to_string(), data.to_vec());
        if mime == "text/plain" || mime.starts_with("text/") {
            if let Ok(text) = String::from_utf8(data.to_vec()) {
                let _ = self.clipboard_store(text);
            }
        } else if mime == "image/png" {
            #[cfg(target_os = "android")]
            {
                let _ = crate::android::clipboard_store_image(data);
            }
        }
    }

    pub(crate) fn mime_clipboard_bytes(&mut self, mime: &str) -> Vec<u8> {
        if mime == "text/plain" || mime.starts_with("text/") {
            if let Some(text) = self.clipboard_fetch() {
                return text.into_bytes();
            }
        }
        self.mime_clipboard.get(mime).cloned().unwrap_or_default()
    }

    pub(crate) fn send_mime_read_reply(
        &mut self,
        pty_id: Option<u32>,
        mime: &str,
        id: Option<&str>,
    ) {
        let data = self.mime_clipboard_bytes(mime);
        if let Some(pid) = pty_id {
            let reply = encode_mime_rdata_reply(mime, id, &data);
            let _ = self.pty.write_bytes(pid, &reply);
        }
    }

    pub(crate) fn confirm_clipboard_read(&mut self) {
        let Some(pending) = self.pending_clipboard_read.take() else {
            return;
        };
        let pty_id = self
            .tabs
            .iter()
            .find(|tab| tab.id == pending.tab_id)
            .and_then(|tab| tab.pty);
        match pending.kind {
            ClipboardReadKind::Osc52 { targets } => {
                let text = self.read_clipboard_target(&targets);
                self.send_osc52_read_reply(pty_id, &targets, &text);
            }
            ClipboardReadKind::Mime { mime, id } => {
                self.send_mime_read_reply(pty_id, &mime, id.as_deref());
            }
        }
        self.request_redraw();
    }

    pub(crate) fn cancel_clipboard_read(&mut self) {
        self.pending_clipboard_read = None;
        self.request_redraw();
    }

    pub(crate) fn apply_window_op(&mut self, op: WindowOp) {
        #[cfg(target_os = "android")]
        {
            let next = match op {
                WindowOp::Fullscreen(state) => state,
                WindowOp::Toggle => !self.immersive,
            };
            self.immersive = next;
            crate::android::set_immersive(next);
        }
        #[cfg(not(target_os = "android"))]
        {
            use winit::monitor::Fullscreen;
            let Some(window) = self.window.as_ref() else {
                return;
            };
            let want = match op {
                WindowOp::Fullscreen(state) => state,
                WindowOp::Toggle => window.fullscreen().is_none(),
            };
            if want {
                window.set_fullscreen(Some(Fullscreen::Borderless(None)));
            } else {
                window.set_fullscreen(None);
            }
        }
    }

    /// Strip late ZModem headers on `tab_id` for the short cancellation
    /// grace window so queued PTY chunks cannot immediately re-open the modal.
    fn suppress_zmodem_headers(&mut self, tab_id: usize) {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == tab_id) {
            tab.zmodem_tail.clear();
            tab.zmodem_suppress_until = Some(Instant::now() + Duration::from_secs(2));
        }
    }

    /// Send the standard ZModem CAN sequence and suppress leftover headers.
    fn cancel_zmodem_transfer(&mut self, tab_id: usize, pty_id: Option<u32>) {
        self.suppress_zmodem_headers(tab_id);
        if let Some(pty_id) = pty_id {
            let _ = self.pty.write_bytes(pty_id, zmodem::CANCEL_SEQUENCE);
        }
    }

    pub(crate) fn finish_zmodem_bridge(&mut self) {
        if let Some(bridge) = self.zmodem.take() {
            let tab_id = bridge.tab_id;
            let pty_id = bridge.pty_id;
            let detail = bridge.detail.clone();
            let kind = bridge.kind;
            let status = bridge.finish();
            let msg = messages(self.lang);
            let label = match kind {
                zmodem::ZmodemKind::Download => msg.zmodem_download,
                zmodem::ZmodemKind::Upload => msg.zmodem_upload,
            };
            match status {
                Some(status) if status.success() => {
                    self.show_toast(fmt_args(msg.zmodem_finished, &[label, &detail]), false);
                }
                Some(status) => {
                    // A non-zero bridge exit leaves the remote side retrying;
                    // cancel it and ignore any headers already in flight.
                    self.cancel_zmodem_transfer(tab_id, Some(pty_id));
                    let reason = match status.code() {
                        Some(code) => {
                            fmt_arg(msg.zmodem_exit_code, &fmt_num(self.lang, &code.to_string()))
                        }
                        None => msg.zmodem_terminated.to_string(),
                    };
                    self.show_toast(
                        fmt_args(msg.zmodem_failed, &[label, &reason, &detail]),
                        true,
                    );
                }
                None => {
                    self.cancel_zmodem_transfer(tab_id, Some(pty_id));
                    self.show_toast(
                        fmt_args(msg.zmodem_failed, &[label, msg.zmodem_terminated, &detail]),
                        true,
                    );
                }
            }
        }
    }

    pub(crate) fn finish_zmodem_if_done(&mut self) {
        if self.zmodem.as_ref().is_some_and(|bridge| bridge.is_done()) {
            self.finish_zmodem_bridge();
        }
    }

    pub(crate) fn poll_zmodem_pick(&mut self) {
        enum PickPoll {
            Empty,
            Result(Option<String>),
            Disconnected,
        }
        let poll = match self.zmodem_pick.as_ref() {
            None => return,
            Some(pending) => match pending.rx.try_recv() {
                Ok(result) => PickPoll::Result(result),
                Err(std::sync::mpsc::TryRecvError::Empty) => PickPoll::Empty,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => PickPoll::Disconnected,
            },
        };
        match poll {
            PickPoll::Empty => {}
            PickPoll::Disconnected => {
                if let Some(pending) = self.zmodem_pick.take() {
                    self.cancel_zmodem_transfer(pending.tab_id, Some(pending.pty_id));
                }
                self.show_toast(messages(self.lang).zmodem_picker_failed, true);
            }
            PickPoll::Result(result) => {
                let Some(pending) = self.zmodem_pick.take() else {
                    return;
                };
                if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == pending.tab_id) {
                    tab.zmodem_tail.clear();
                }
                let Some(guest_path) = result else {
                    self.cancel_zmodem_transfer(pending.tab_id, Some(pending.pty_id));
                    self.show_toast(messages(self.lang).zmodem_no_file, true);
                    return;
                };
                let host_path = darky_core::pty::guest_to_host(&guest_path);
                let pty = Arc::clone(&self.pty);
                match zmodem::ZmodemBridge::spawn_upload(
                    pending.tab_id,
                    pending.pty_id,
                    pty,
                    &host_path,
                    Some(&guest_path),
                ) {
                    Ok(mut bridge) => {
                        if bridge.send(&pending.protocol) {
                            self.zmodem = Some(bridge);
                            self.show_toast(messages(self.lang).zmodem_upload_started, false);
                        } else {
                            let _ = bridge.finish();
                            self.cancel_zmodem_transfer(pending.tab_id, Some(pending.pty_id));
                            self.show_toast(messages(self.lang).zmodem_upload_start_failed, true);
                        }
                    }
                    Err(err) => {
                        self.cancel_zmodem_transfer(pending.tab_id, Some(pending.pty_id));
                        self.show_toast(
                            fmt_arg(messages(self.lang).zmodem_error, &err.to_string()),
                            true,
                        );
                    }
                }
            }
        }
    }

    fn zmodem_download_target() -> (std::path::PathBuf, Option<&'static str>) {
        if cfg!(target_os = "android") && darky_core::pty::android_guest_active() {
            let guest_dir = if darky_core::pty::android_storage_access() {
                "/sdcard/Download"
            } else {
                "/root/Downloads"
            };
            let host = darky_core::pty::guest_to_host(guest_dir);
            (host, Some(guest_dir))
        } else {
            let dir = std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|home| home.join("Downloads"))
                .filter(|path| path.is_dir())
                .unwrap_or_else(std::env::temp_dir);
            (dir, None)
        }
    }

    pub(crate) fn confirm_zmodem(&mut self) {
        let Some(pending) = self.pending_zmodem.take() else {
            return;
        };
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == pending.tab_id) {
            tab.zmodem_tail.clear();
        }
        self.request_redraw();
        match pending.kind {
            zmodem::ZmodemKind::Download => {
                let Some(host_dir) = pending.host_dir else {
                    return;
                };
                let _ = std::fs::create_dir_all(&host_dir);
                let pty = Arc::clone(&self.pty);
                match zmodem::ZmodemBridge::spawn_download(
                    pending.tab_id,
                    pending.pty_id,
                    pty,
                    &host_dir,
                    pending.guest_cwd.as_deref(),
                ) {
                    Ok(mut bridge) => {
                        if bridge.send(&pending.protocol) {
                            let detail = bridge.detail.clone();
                            self.zmodem = Some(bridge);
                            let msg = messages(self.lang);
                            self.show_toast(fmt_arg(msg.zmodem_download_started, &detail), false);
                        } else {
                            let _ = bridge.finish();
                            self.cancel_zmodem_transfer(pending.tab_id, Some(pending.pty_id));
                            let msg = messages(self.lang);
                            self.show_toast(msg.zmodem_download_start_failed, true);
                        }
                    }
                    Err(err) => {
                        self.cancel_zmodem_transfer(pending.tab_id, Some(pending.pty_id));
                        let msg = messages(self.lang);
                        self.show_toast(fmt_arg(msg.zmodem_error, &err.to_string()), true);
                    }
                }
            }
            zmodem::ZmodemKind::Upload => {
                #[cfg(target_os = "android")]
                if darky_core::pty::android_guest_active() {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let proxy = self.proxy.clone();
                    let spawned = std::thread::Builder::new()
                        .name("darky-zmodem-pick".into())
                        .spawn(move || {
                            let picked = crate::android::pick_file();
                            let _ = tx.send(picked);
                            proxy.wake_up();
                        });
                    if spawned.is_ok() {
                        self.zmodem_pick = Some(ZmodemPick {
                            tab_id: pending.tab_id,
                            pty_id: pending.pty_id,
                            protocol: pending.protocol,
                            rx,
                        });
                        let msg = messages(self.lang);
                        self.show_toast(msg.zmodem_choose_file, false);
                        return;
                    }
                    self.cancel_zmodem_transfer(pending.tab_id, Some(pending.pty_id));
                    let msg = messages(self.lang);
                    self.show_toast(msg.zmodem_picker_open_failed, true);
                    return;
                }
                self.cancel_zmodem_transfer(pending.tab_id, Some(pending.pty_id));
                let msg = messages(self.lang);
                self.show_toast(msg.zmodem_upload_needs_file, true);
            }
        }
    }

    pub(crate) fn cancel_zmodem(&mut self) {
        let Some(pending) = self.pending_zmodem.take() else {
            return;
        };
        self.cancel_zmodem_transfer(pending.tab_id, Some(pending.pty_id));
        self.request_redraw();
    }

    pub(crate) fn filter_zmodem_data(&mut self, index: usize, data: Vec<u8>) -> Vec<u8> {
        let Some(tab) = self.tabs.get(index) else {
            return data;
        };
        let tab_id = tab.id;
        if self
            .zmodem
            .as_ref()
            .is_some_and(|bridge| bridge.tab_id == tab_id)
        {
            if self.zmodem.as_ref().is_some_and(|bridge| bridge.is_done()) {
                self.finish_zmodem_bridge();
            } else {
                let sent = self
                    .zmodem
                    .as_mut()
                    .is_some_and(|bridge| bridge.send(&data));
                if sent {
                    return Vec::new();
                }
                // Bridge exited mid-chunk; clean up and let trailing shell output pass.
                self.finish_zmodem_bridge();
            }
        }
        let suppress = self
            .tabs
            .get(index)
            .and_then(|tab| tab.zmodem_suppress_until)
            .is_some_and(|until| Instant::now() < until);
        if suppress {
            let tail = &mut self.tabs[index].zmodem_tail;
            return zmodem::strip_any_pending_headers(tail, &data);
        }
        let pending_kind = self
            .pending_zmodem
            .as_ref()
            .filter(|pending| pending.tab_id == tab_id)
            .map(|pending| pending.kind);
        let upload_pick = self
            .zmodem_pick
            .as_ref()
            .is_some_and(|pending| pending.tab_id == tab_id);
        // Guest `rz`/`sz` repeats initiation headers while the confirmation
        // modal or file picker is open. Strip them so they never leak.
        let strip = pending_kind.or_else(|| upload_pick.then_some(zmodem::ZmodemKind::Upload));
        let blocked =
            self.zmodem.is_some() || self.pending_zmodem.is_some() || self.zmodem_pick.is_some();
        let action = {
            let tail = &mut self.tabs[index].zmodem_tail;
            zmodem::scan_chunk(tail, &data, strip, blocked)
        };
        match action {
            zmodem::ChunkAction::Pass(bytes) => bytes,
            zmodem::ChunkAction::Pending {
                kind,
                prefix,
                protocol,
            } => {
                let pty_id = self.tabs[index].pty;
                if let Some(pty_id) = pty_id {
                    match kind {
                        zmodem::ZmodemKind::Download => {
                            let (host_dir, guest_cwd) = Self::zmodem_download_target();
                            let destination = guest_cwd
                                .map(str::to_string)
                                .unwrap_or_else(|| host_dir.display().to_string());
                            self.pending_zmodem = Some(PendingZmodem {
                                tab_id,
                                pty_id,
                                kind,
                                protocol,
                                destination,
                                host_dir: Some(host_dir),
                                guest_cwd: guest_cwd.map(str::to_string),
                            });
                            self.set_soft_keyboard(false);
                            self.request_redraw();
                            return prefix;
                        }
                        zmodem::ZmodemKind::Upload => {
                            let destination = self
                                .tabs
                                .get(index)
                                .map(|tab| tab.cwd.clone())
                                .filter(|cwd| !cwd.is_empty())
                                .unwrap_or_else(|| "/".to_string());
                            self.pending_zmodem = Some(PendingZmodem {
                                tab_id,
                                pty_id,
                                kind,
                                protocol,
                                destination,
                                host_dir: None,
                                guest_cwd: None,
                            });
                            self.set_soft_keyboard(false);
                            self.request_redraw();
                            return prefix;
                        }
                    }
                }
                let mut out = prefix;
                out.extend_from_slice(&protocol);
                out
            }
        }
    }

    pub(crate) fn drain_pty_events(&mut self) {
        let mut events: Vec<(usize, PtyEvent)> = Vec::new();
        let mut finished = Vec::new();
        for (tab_id, queue) in &self.pty_queues {
            if let Ok(mut pending) = queue.events.lock() {
                events.extend(pending.drain(..).map(|event| (*tab_id, event)));
            }
            if queue.closed.load(std::sync::atomic::Ordering::SeqCst) {
                finished.push(*tab_id);
            }
        }
        for tab_id in finished {
            self.pty_queues.remove(&tab_id);
        }
        if events.is_empty() {
            return;
        }
        let now = Instant::now();
        let lang = self.lang;
        for (tab_id, event) in events {
            let Some(index) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
                continue;
            };
            match event {
                PtyEvent::Data { data } => {
                    let data = self.filter_zmodem_data(index, data);
                    let tab = &mut self.tabs[index];
                    tab.last_output_at = now;
                    tab.silence_notified = false;
                    let term = &mut tab.terminal;
                    let (offset_before, pushed_before) = (term.scroll_offset, term.scrolled_lines);
                    let scrolled_before = term.scrolled_lines;
                    term.feed(&data);
                    restore_scroll_after_feed(term, offset_before, pushed_before);
                    let scrolled_after = term.scrolled_lines;
                    if scrolled_after < scrolled_before {
                        tab.selection = rebase_selection_after_scrolled_reset(
                            tab.selection,
                            scrolled_before,
                            scrolled_after,
                        );
                    }
                    self.process_tab_effects(index);
                    let activity = {
                        let tab = &mut self.tabs[index];
                        if activity_alert_due(
                            index,
                            self.active,
                            tab.monitor_activity,
                            tab.has_unread_activity,
                        ) {
                            tab.has_unread_activity = true;
                            Some(tab_display_title(tab))
                        } else {
                            None
                        }
                    };
                    if let Some(title) = activity {
                        let (title, body) = activity_notification_messages(self.lang, &title);
                        self.post_tab_alert(&title, &body);
                    }
                }
                PtyEvent::Exit { code } => {
                    let code =
                        code.or_else(|| self.tabs[index].pty.and_then(|id| self.pty.exit_code(id)));
                    let suffix = match code {
                        Some(code) => format!(" ({})", fmt_num(lang, &code.to_string())),
                        None => String::new(),
                    };
                    let message = format!(
                        "\r\n\x1b[2m[{}{}]\x1b[0m\r\n",
                        messages(lang).process_exited,
                        suffix
                    );
                    let pty_id = {
                        let tab = &mut self.tabs[index];
                        tab.exited = true;
                        tab.terminal.feed(message.as_bytes());
                        tab.pty.take()
                    };
                    if let Some(id) = pty_id {
                        let _ = self.pty.close(id);
                    }
                    self.process_tab_effects(index);
                }
                PtyEvent::Error { message } => {
                    let text = format!("\r\n\x1b[31m{}\x1b[0m\r\n", message);
                    self.tabs[index].terminal.feed(text.as_bytes());
                    self.process_tab_effects(index);
                }
            }
        }
        if self.config.close_on_exit {
            let mut closed = false;
            for index in (0..self.tabs.len()).rev() {
                if self.tabs[index].exited {
                    self.close_tab(index);
                    closed = true;
                }
            }
            if closed && !self.background_suspended() {
                self.request_redraw();
            }
        }
        self.last_input = now;
        let holding = self
            .tabs
            .get(self.active)
            .is_some_and(|t| t.terminal.synchronized_output);
        if holding {
            let started = *self.sync_started.get_or_insert(now);
            if now.saturating_duration_since(started) > SYNC_OUTPUT_TIMEOUT
                && !self.background_suspended()
            {
                self.request_redraw();
            }
        } else {
            self.sync_started = None;
            if !self.background_suspended() {
                self.request_redraw();
            }
        }
        if self.poll_cwds() && !self.background_suspended() {
            self.request_redraw();
        }
    }

    pub(crate) fn poll_cwds(&mut self) -> bool {
        let mut changed = false;
        // proot virtualizes guest `cd` without updating the traced shell's
        // kernel cwd, so /proc polling is useless under the Android guest.
        // The injected shell integration reports OSC 7 instead.
        let use_proc_cwd = !darky_core::pty::android_guest_active();
        for tab in &mut self.tabs {
            if use_proc_cwd {
                if let Some(pty_id) = tab.pty {
                    if let Ok(cwd) = self.pty.cwd(pty_id) {
                        if !cwd.is_empty() && cwd != tab.cwd {
                            tab.cwd = cwd;
                            tab.title = directory_title(&tab.cwd);
                            changed = true;
                        }
                    }
                }
            }
            if let Some(cwd) = tab.terminal.cwd.take() {
                if !cwd.is_empty() && cwd != tab.cwd {
                    tab.cwd = cwd;
                    tab.title = directory_title(&tab.cwd);
                    changed = true;
                }
            }
        }
        if changed {
            self.schedule_session_save();
        }
        changed
    }
}
