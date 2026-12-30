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
}

mod events;
mod zmodem;
