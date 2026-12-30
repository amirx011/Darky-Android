use crate::*;

impl App {
    /// Strip late ZModem headers on `tab_id` for the short cancellation
    /// grace window so queued PTY chunks cannot immediately re-open the modal.
    pub(super) fn suppress_zmodem_headers(&mut self, tab_id: usize) {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == tab_id) {
            tab.zmodem_tail.clear();
            tab.zmodem_suppress_until = Some(Instant::now() + Duration::from_secs(2));
        }
    }

    /// Send the standard ZModem CAN sequence and suppress leftover headers.
    pub(super) fn cancel_zmodem_transfer(&mut self, tab_id: usize, pty_id: Option<u32>) {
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

    pub(super) fn zmodem_download_target() -> (std::path::PathBuf, Option<&'static str>) {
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
}
