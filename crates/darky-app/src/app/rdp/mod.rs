use crate::*;
use darky_core::snippets::RdpHost;
use darky_rdp::credentials::RdpCredentials;
use darky_rdp::session::{RdpEvent, RdpSession, RdpSessionConfig, TofuChallenge};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;

mod tunnel;
use tunnel::{
    rdp_field_next, rdp_field_prev, spawn_rdp_launch, wait_for_tofu_reply,
};
#[cfg(test)]
use tunnel::wait_for_tunnel_ready;
#[cfg(test)]
pub(crate) use tunnel::{allocate_ephemeral_local_port, plan_rdp_tunnel};
pub(crate) use tunnel::{
    close_rdp_tab_state, plan_rdp_connection, rdp_mouse_button, rdp_pixel_coord,
    RdpCredentialPrompt, RdpPassword, RdpTabState,
};

pub(crate) type RdpTofuRequest = (usize, TofuChallenge, Sender<bool>);
pub(crate) type RdpTofuQueue = Arc<Mutex<VecDeque<RdpTofuRequest>>>;

impl App {
    pub(crate) fn active_rdp_session(&self) -> Option<&RdpSession> {
        self.tabs.get(self.active)?.rdp.session.as_ref()
    }

    pub(crate) fn active_is_rdp(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|tab| tab.kind.is_rdp())
    }

    fn rdp_tofu_tab_index(&self) -> Option<usize> {
        if self
            .tabs
            .get(self.active)
            .is_some_and(|tab| tab.rdp.pending_tofu.is_some())
        {
            return Some(self.active);
        }
        self.tabs
            .iter()
            .position(|tab| tab.rdp.pending_tofu.is_some())
    }

    pub(crate) fn has_rdp_tofu(&self) -> bool {
        self.rdp_tofu_tab_index().is_some()
    }

    pub(crate) fn has_rdp_modal(&self) -> bool {
        self.has_rdp_tofu() || self.rdp_credential.is_some()
    }

    pub(crate) fn pending_rdp_tofu(&self) -> Option<&TofuChallenge> {
        let index = self.rdp_tofu_tab_index()?;
        self.tabs
            .get(index)?
            .rdp
            .pending_tofu
            .as_ref()
            .map(|(challenge, _)| challenge)
    }

    pub(crate) fn confirm_rdp_tofu(&mut self) {
        self.resolve_rdp_tofu(true);
    }

    pub(crate) fn reject_rdp_tofu(&mut self) {
        self.resolve_rdp_tofu(false);
    }

    fn resolve_rdp_tofu(&mut self, accept: bool) {
        let Some(index) = self.rdp_tofu_tab_index() else {
            return;
        };
        if let Some((_, reply)) = self.tabs[index].rdp.pending_tofu.take() {
            let _ = reply.send(accept);
            if !accept {
                self.tabs[index].rdp.status = "Rejected".to_string();
            }
        }
        self.ui.preedit.clear();
        self.request_redraw();
    }

    /// Validate an RDP bookmark and open its credential prompt (used by the
    /// hosts overlay and the CLI connect handoff).
    pub(crate) fn connect_rdp_host(&mut self, host: RdpHost) -> bool {
        if let Err(err) = host.validate() {
            self.show_toast(fmt_arg(messages(self.lang).rdp_connect_failed, &err), true);
            return false;
        }
        self.open_rdp_credential_modal(host);
        true
    }

    /// Open the credential prompt for a saved RDP bookmark (used by the
    /// `darky rdp connect NAME` CLI handoff).
    pub(crate) fn connect_rdp_bookmark(&mut self, name: &str) -> bool {
        let data = snippets::load_snippets();
        let Some(host) = data
            .rdp_hosts
            .into_iter()
            .find(|host| host.name == name)
        else {
            self.show_toast(
                fmt_arg(
                    messages(self.lang).rdp_connect_failed,
                    &format!("unknown RDP host: {name}"),
                ),
                true,
            );
            return false;
        };
        self.connect_rdp_host(host)
    }

    /// Open the compact credential prompt for `host`. The password buffer is
    /// never persisted and is zeroized when the modal closes.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn open_rdp_credential_modal(&mut self, host: RdpHost) {
        self.open_rdp_credential_modal_at(host, None);
    }

    pub(crate) fn open_rdp_credential_modal_at(
        &mut self,
        host: RdpHost,
        reconnect_tab_id: Option<usize>,
    ) {
        let username = host.effective_username().unwrap_or_default().to_string();
        let domain = host.effective_domain().unwrap_or_default().to_string();
        let focus = if username.is_empty() {
            RdpCredentialField::Username
        } else {
            RdpCredentialField::Password
        };
        self.rdp_credential = Some(RdpCredentialPrompt {
            host,
            username,
            domain,
            password: RdpPassword::default(),
            focus,
            reconnect_tab_id,
        });
        self.ui.preedit.clear();
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(true);
        self.request_redraw();
    }

    pub(crate) fn cancel_rdp_credential(&mut self) {
        if self.rdp_credential.take().is_some() {
            self.ui.preedit.clear();
            #[cfg(target_os = "android")]
            self.set_soft_keyboard(false);
            self.request_redraw();
        }
    }

    pub(crate) fn focus_rdp_credential_field(&mut self, field: RdpCredentialField) {
        if let Some(prompt) = self.rdp_credential.as_mut() {
            if prompt.focus != field {
                prompt.focus = field;
                self.ui.preedit.clear();
                self.request_redraw();
            }
        }
    }

    pub(crate) fn rdp_credential_append(&mut self, text: &str) {
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if filtered.is_empty() {
            return;
        }
        let Some(prompt) = self.rdp_credential.as_mut() else {
            return;
        };
        match prompt.focus {
            RdpCredentialField::Username => prompt.username.push_str(&filtered),
            RdpCredentialField::Domain => prompt.domain.push_str(&filtered),
            RdpCredentialField::Password => prompt.password.push_str(&filtered),
        }
        self.request_redraw();
    }

    pub(crate) fn rdp_credential_backspace(&mut self) {
        let Some(prompt) = self.rdp_credential.as_mut() else {
            return;
        };
        let changed = match prompt.focus {
            RdpCredentialField::Username => prompt.username.pop().is_some(),
            RdpCredentialField::Domain => prompt.domain.pop().is_some(),
            RdpCredentialField::Password => prompt.password.pop().is_some(),
        };
        if changed {
            self.request_redraw();
        }
    }

    /// Handle keyboard input while an RDP modal is open. Returns `true` when
    /// the modal consumed the event.
    pub(crate) fn handle_rdp_modal_key(&mut self, event: &KeyEvent) -> bool {
        if self.rdp_credential.is_some() {
            self.handle_rdp_credential_key(event);
            return true;
        }
        if self.has_rdp_tofu() {
            if event.state == ElementState::Pressed {
                match event.logical_key {
                    Key::Named(NamedKey::Enter) => self.confirm_rdp_tofu(),
                    Key::Named(NamedKey::Escape) | Key::Named(NamedKey::BrowserBack) => {
                        self.reject_rdp_tofu()
                    }
                    _ => {}
                }
            }
            return true;
        }
        false
    }

    fn handle_rdp_credential_key(&mut self, event: &KeyEvent) {
        if event.state != ElementState::Pressed {
            return;
        }
        let pk = match event.physical_key {
            PhysicalKey::Code(code) => Some(code),
            PhysicalKey::Unidentified(_) => None,
        };
        if self.modifiers.control_key() && pk == Some(KeyCode::KeyV) {
            if let Some(text) = self.clipboard_fetch() {
                self.rdp_credential_append(&text);
            }
            return;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) | Key::Named(NamedKey::BrowserBack) => {
                self.cancel_rdp_credential();
                return;
            }
            Key::Named(NamedKey::Enter) => {
                self.submit_rdp_credential();
                return;
            }
            Key::Named(NamedKey::Backspace) => {
                self.rdp_credential_backspace();
                return;
            }
            Key::Named(NamedKey::Tab) => {
                if let Some(prompt) = self.rdp_credential.as_mut() {
                    prompt.focus = if self.modifiers.shift_key() {
                        rdp_field_prev(prompt.focus)
                    } else {
                        rdp_field_next(prompt.focus)
                    };
                    self.ui.preedit.clear();
                    self.request_redraw();
                }
                return;
            }
            Key::Named(NamedKey::ArrowDown) => {
                if let Some(prompt) = self.rdp_credential.as_mut() {
                    prompt.focus = rdp_field_next(prompt.focus);
                    self.ui.preedit.clear();
                    self.request_redraw();
                }
                return;
            }
            Key::Named(NamedKey::ArrowUp) => {
                if let Some(prompt) = self.rdp_credential.as_mut() {
                    prompt.focus = rdp_field_prev(prompt.focus);
                    self.ui.preedit.clear();
                    self.request_redraw();
                }
                return;
            }
            _ => {}
        }
        if let Some(text) = &event.text {
            self.rdp_credential_append(text);
        }
    }

    pub(crate) fn submit_rdp_credential(&mut self) {
        let Some(prompt) = self.rdp_credential.as_ref() else {
            return;
        };
        let username = prompt.username.trim().to_string();
        if username.is_empty() {
            self.show_toast(messages(self.lang).rdp_username_required, true);
            return;
        }
        if let Err(err) = prompt.host.validate() {
            self.show_toast(fmt_arg(messages(self.lang).rdp_connect_failed, &err), true);
            return;
        }
        let Some(prompt) = self.rdp_credential.take() else {
            return;
        };
        let domain = {
            let trimmed = prompt.domain.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        };
        let host = prompt.host;
        let reconnect_tab_id = prompt.reconnect_tab_id;
        let credentials = prompt.password.into_credentials(&username, domain.as_deref());
        self.ui.preedit.clear();
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(false);
        self.start_rdp_session(host, credentials, reconnect_tab_id);
    }

    /// Plan an RDP host's optional SSH tunnel without mutating the stored
    /// bookmark (ephemeral loopback ports stay session-local).
    fn plan_rdp_session_tunnel(
        &self,
        host: &RdpHost,
    ) -> Result<Option<(u16, Vec<String>)>, String> {
        if host.ssh_host.is_none() {
            return Ok(None);
        }
        let data = snippets::load_snippets();
        let mut ssh_hosts = data.ssh_hosts;
        for candidate in snippets::load_ssh_hosts() {
            if !ssh_hosts
                .iter()
                .any(|existing| existing.name == candidate.name)
            {
                ssh_hosts.push(candidate);
            }
        }
        plan_rdp_connection(host, &ssh_hosts)
    }

    /// Create or reconnect an RDP tab and start its background session.
    /// Password buffers are zeroized on validation failure or when the
    /// session config drops.
    pub(crate) fn start_rdp_session(
        &mut self,
        host: RdpHost,
        mut credentials: RdpCredentials,
        reconnect_tab_id: Option<usize>,
    ) -> Option<usize> {
        if let Err(err) = host.validate() {
            credentials.zeroize_password();
            self.show_toast(fmt_arg(messages(self.lang).rdp_connect_failed, &err), true);
            return None;
        }
        let tunnel_plan = match self.plan_rdp_session_tunnel(&host) {
            Ok(plan) => plan,
            Err(err) => {
                credentials.zeroize_password();
                self.show_toast(fmt_arg(messages(self.lang).rdp_connect_failed, &err), true);
                return None;
            }
        };
        let reused = reconnect_tab_id.and_then(|id| {
            self.tabs
                .iter()
                .position(|tab| tab.id == id && tab.kind.is_rdp())
        });
        let index = if let Some(index) = reused {
            close_rdp_tab_state(&mut self.tabs[index].rdp);
            self.tabs[index].rdp = RdpTabState::default();
            let tab_id = self.tabs[index].id;
            let group = self.tabs[index].group;
            self.active = index;
            self.group_focus.insert(group, tab_id);
            index
        } else {
            let (cols, rows) = new_tab_size(
                self.tabs
                    .get(self.active)
                    .map(|tab| (tab.terminal.cols, tab.terminal.rows)),
                self.last_cols,
                self.last_rows,
            );
            let group = self.next_group_id;
            self.next_group_id += 1;
            self.add_tab_at_kind(
                None,
                cols,
                rows,
                group,
                true,
                None,
                TabKind::RdpSession,
            )?
        };
        let tab_id = self.tabs[index].id;
        let title = if host.name.trim().is_empty() {
            host.effective_hostname().to_string()
        } else {
            host.name.clone()
        };
        let close_flag = std::sync::Arc::new(AtomicBool::new(false));
        self.tabs[index].title = title;
        self.tabs[index].rdp.host = Some(host.clone());
        self.tabs[index].rdp.close_flag = Some(close_flag.clone());

        let mut config = RdpSessionConfig::new(
            host.effective_hostname(),
            host.effective_port(),
            credentials,
        );
        let (connect_host, mut connect_port) = host.connect_endpoint();
        if let Some((port, _)) = &tunnel_plan {
            connect_port = *port;
        }
        config.connect_host = connect_host;
        config.connect_port = connect_port;
        let (width, height) = host.desktop_size();
        config.desktop_width = width;
        config.desktop_height = height;
        config.dynamic_resize = host.dynamic_resize;
        config.clipboard_policy = self.rdp_clipboard_policy(&host);
        config.clipboard_foreground = false;

        let queue = std::sync::Arc::clone(&self.rdp_tofu_requests);
        let proxy = self.proxy.clone();
        config.tofu_prompt = Some(std::sync::Arc::new(move |challenge| {
            let (reply, wait) = std::sync::mpsc::channel();
            let pushed = queue
                .lock()
                .map(|mut queue| {
                    queue.push_back((tab_id, challenge.clone(), reply));
                })
                .is_ok();
            if !pushed {
                return false;
            }
            proxy.wake_up();
            wait_for_tofu_reply(&wait, &close_flag)
        }));
        let wake_proxy = self.proxy.clone();
        config.wake = Some(std::sync::Arc::new(move || wake_proxy.wake_up()));

        let started = if let Some((_, argv)) = tunnel_plan {
            let launch_proxy = self.proxy.clone();
            spawn_rdp_launch(
                config,
                argv,
                std::sync::Arc::new(move || launch_proxy.wake_up()),
            )
            .map(|receiver| {
                self.tabs[index].rdp.launch = Some(receiver);
                self.tabs[index].rdp.status = "Connecting".to_string();
                self.tabs[index].rdp.error.clear();
            })
        } else {
            RdpSession::spawn(config).map(|session| {
                self.tabs[index].rdp.session = Some(session);
                self.tabs[index].rdp.status = "Connecting".to_string();
                self.tabs[index].rdp.error.clear();
            })
        };
        if let Err(err) = started {
            self.tabs[index].rdp.status = "Failed".to_string();
            self.tabs[index].rdp.error = err.clone();
            self.show_toast(
                fmt_arg(messages(self.lang).rdp_connect_failed, &err),
                true,
            );
        }
        self.reset_ime_state();
        self.save_session();
        self.sync_display_output_size();
        self.sync_display_foreground();
        self.request_redraw();
        Some(index)
    }

    /// Drain queued lifecycle events from every RDP tab and update UI state.
    /// Returns `true` when any pane state changed and needs a redraw.
    pub(crate) fn drain_rdp_events(&mut self) -> bool {
        let mut redraw = false;
        let requests: Vec<_> = {
            let mut queue = self
                .rdp_tofu_requests
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            queue.drain(..).collect()
        };
        for (tab_id, challenge, reply) in requests {
            if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == tab_id) {
                if let Some((_, old)) = tab.rdp.pending_tofu.replace((challenge, reply)) {
                    let _ = old.send(false);
                }
                redraw = true;
            } else {
                let _ = reply.send(false);
            }
        }
        let mut launch_error: Option<String> = None;
        for tab in &mut self.tabs {
            let result = match tab.rdp.launch.as_ref() {
                Some(receiver) => match receiver.try_recv() {
                    Ok(result) => Some(result),
                    Err(std::sync::mpsc::TryRecvError::Empty) => None,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(
                        "RDP launcher stopped before reporting a result".to_string(),
                    )),
                },
                None => None,
            };
            let Some(result) = result else {
                continue;
            };
            tab.rdp.launch.take();
            match result {
                Ok(launch) => {
                    tab.rdp.session = Some(launch.session);
                    tab.rdp.tunnel = launch.tunnel;
                    tab.rdp.connected = false;
                    tab.rdp.status = "Connecting".to_string();
                    tab.rdp.error.clear();
                }
                Err(err) => {
                    launch_error = Some(err.clone());
                    close_rdp_tab_state(&mut tab.rdp);
                    tab.rdp.connected = false;
                    tab.rdp.status = "Failed".to_string();
                    tab.rdp.error = err;
                }
            }
            redraw = true;
        }
        if let Some(err) = launch_error {
            self.show_toast(fmt_arg(messages(self.lang).rdp_connect_failed, &err), true);
        }

        let clipboard_enabled = self.config.rdp_clipboard_enabled;
        let focused = self.focused;
        let active = self.active;
        let mut remote_clipboard: Option<String> = None;
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let events = tab
                .rdp
                .session
                .as_ref()
                .map(|session| session.drain_events())
                .unwrap_or_default();
            if events.is_empty() {
                continue;
            }
            redraw = true;
            for event in events {
                match event {
                    RdpEvent::Connected { width, height } => {
                        tab.rdp.connected = true;
                        tab.rdp.error.clear();
                        tab.rdp.status = format!("Connected {width}x{height}");
                    }
                    RdpEvent::Resized { width, height } => {
                        tab.rdp.status = format!("Connected {width}x{height}");
                    }
                    RdpEvent::ClipboardText(text) => {
                        let host_allows = tab
                            .rdp
                            .host
                            .as_ref()
                            .is_some_and(|host| host.clipboard.enabled());
                        if clipboard_enabled
                            && focused
                            && index == active
                            && tab.kind.is_rdp()
                            && host_allows
                        {
                            remote_clipboard = Some(text);
                        }
                    }
                    RdpEvent::Closed { reason } => {
                        close_rdp_tab_state(&mut tab.rdp);
                        tab.rdp.connected = false;
                        tab.rdp.status = "Closed".to_string();
                        tab.rdp.error = reason;
                    }
                    RdpEvent::Failed { message } => {
                        close_rdp_tab_state(&mut tab.rdp);
                        tab.rdp.connected = false;
                        tab.rdp.status = "Failed".to_string();
                        tab.rdp.error = message;
                    }
                }
            }
        }
        if let Some(text) = remote_clipboard {
            redraw |= self.clipboard_store_local(text);
        }
        redraw
    }

    /// Effective clipboard policy for a new RDP session. Both the app-wide
    /// opt-in and the host bookmark policy must allow text clipboard sync.
    pub(crate) fn rdp_clipboard_policy(
        &self,
        host: &RdpHost,
    ) -> darky_core::snippets::RdpClipboardPolicy {
        if self.config.rdp_clipboard_enabled && host.clipboard.enabled() {
            darky_core::snippets::RdpClipboardPolicy::Enabled
        } else {
            darky_core::snippets::RdpClipboardPolicy::Disabled
        }
    }

    /// Propagate Darky's foreground state and the RDP clipboard opt-in to every
    /// RDP session. Only the focused, active RDP pane with host clipboard
    /// enabled may synchronize clipboard content.
    pub(crate) fn sync_rdp_clipboard_foreground(&mut self) {
        let clipboard_enabled = self.config.rdp_clipboard_enabled;
        let focused = self.focused;
        let active = self.active;
        let local_text = if clipboard_enabled
            && focused
            && self
                .tabs
                .get(active)
                .is_some_and(|tab| tab.kind.is_rdp())
        {
            self.clipboard_fetch()
        } else {
            None
        };
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let Some(session) = tab.rdp.session.as_ref() else {
                continue;
            };
            let host_allows = tab
                .rdp
                .host
                .as_ref()
                .is_some_and(|host| host.clipboard.enabled());
            let foreground =
                clipboard_enabled && focused && host_allows && index == active && tab.kind.is_rdp();
            let was_foreground = session.clipboard().allowed();
            session.clipboard().set_foreground(foreground);
            if foreground && !was_foreground {
                if let Some(text) = &local_text {
                    session.clipboard().set_local_text(text.clone());
                    session.clipboard_changed();
                }
            }
        }
    }

    /// Mirror a local clipboard update into the focused RDP session when sync
    /// is enabled and Darky is in the foreground.
    pub(crate) fn sync_rdp_clipboard_local(&mut self, text: &str) {
        if !self.focused || !self.config.rdp_clipboard_enabled {
            return;
        }
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        if !tab.kind.is_rdp()
            || !tab
                .rdp
                .host
                .as_ref()
                .is_some_and(|host| host.clipboard.enabled())
        {
            return;
        }
        let Some(session) = tab.rdp.session.as_ref() else {
            return;
        };
        session.clipboard().set_local_text(text.to_string());
        session.clipboard_changed();
    }
}


#[cfg(test)]
mod tests;
