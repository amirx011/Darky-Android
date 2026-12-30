use crate::*;

impl App {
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
