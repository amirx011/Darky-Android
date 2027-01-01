use crate::{HostFormField, HostsTab};
use darky_core::snippets::{RdpHost, SshHost};

#[derive(Clone, Debug)]
pub(crate) struct HostsEntry {
    pub(crate) tab: HostsTab,
    pub(crate) saved_index: Option<usize>,
    pub(crate) config_index: Option<usize>,
    pub(crate) name: String,
    pub(crate) sub: String,
    pub(crate) detail: String,
    pub(crate) sftp: bool,
    pub(crate) use_mosh: bool,
}

impl HostsEntry {
    pub(crate) fn config(&self) -> bool {
        self.saved_index.is_none()
    }

    pub(crate) fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self.name.to_lowercase().contains(query)
            || self.sub.to_lowercase().contains(query)
            || self.detail.to_lowercase().contains(query)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct HostEditor {
    pub(crate) tab: HostsTab,
    pub(crate) editing: Option<usize>,
    pub(crate) name: String,
    pub(crate) hostname: String,
    pub(crate) user: String,
    pub(crate) port: String,
    pub(crate) identity: String,
    pub(crate) remote_command: String,
    pub(crate) domain: String,
    pub(crate) width: String,
    pub(crate) height: String,
    pub(crate) ssh_host: String,
    pub(crate) ssh_local_port: String,
    pub(crate) ssh_remote_host: String,
    pub(crate) sftp: bool,
    pub(crate) use_mosh: bool,
    pub(crate) clipboard: bool,
    pub(crate) dynamic_resize: bool,
    pub(crate) focus: HostFormField,
    pub(crate) error: Option<String>,
}

impl HostEditor {
    pub(crate) fn blank(tab: HostsTab) -> Self {
        Self {
            tab,
            editing: None,
            name: String::new(),
            hostname: String::new(),
            user: String::new(),
            port: String::new(),
            identity: String::new(),
            remote_command: String::new(),
            domain: String::new(),
            width: String::new(),
            height: String::new(),
            ssh_host: String::new(),
            ssh_local_port: String::new(),
            ssh_remote_host: String::new(),
            sftp: false,
            use_mosh: false,
            clipboard: false,
            dynamic_resize: true,
            focus: HostFormField::Name,
            error: None,
        }
    }

    pub(crate) fn from_ssh(index: usize, host: &SshHost) -> Self {
        let mut e = Self::blank(HostsTab::Ssh);
        e.editing = Some(index);
        e.name = host.name.clone();
        e.hostname = host.hostname.clone().unwrap_or_default();
        e.user = host.user.clone().unwrap_or_default();
        e.port = host.port.map(|p| p.to_string()).unwrap_or_default();
        e.identity = host.identity_file.clone().unwrap_or_default();
        e.remote_command = host.remote_command.clone().unwrap_or_default();
        e.sftp = host.sftp;
        e.use_mosh = host.use_mosh;
        e
    }

    pub(crate) fn from_rdp(index: usize, host: &RdpHost) -> Self {
        let mut e = Self::blank(HostsTab::Rdp);
        e.editing = Some(index);
        e.name = host.name.clone();
        e.hostname = host.hostname.clone().unwrap_or_default();
        e.user = host.username.clone().unwrap_or_default();
        e.port = host.port.map(|p| p.to_string()).unwrap_or_default();
        e.domain = host.domain.clone().unwrap_or_default();
        e.width = host.width.map(|v| v.to_string()).unwrap_or_default();
        e.height = host.height.map(|v| v.to_string()).unwrap_or_default();
        e.ssh_host = host.ssh_host.clone().unwrap_or_default();
        e.ssh_local_port = host
            .ssh_local_port
            .map(|v| v.to_string())
            .unwrap_or_default();
        e.ssh_remote_host = host.ssh_remote_host.clone().unwrap_or_default();
        e.clipboard = host.clipboard.enabled();
        e.dynamic_resize = host.dynamic_resize;
        e
    }

    pub(crate) fn fields(&self) -> &'static [HostFormField] {
        match self.tab {
            HostsTab::Ssh => &[
                HostFormField::Name,
                HostFormField::Hostname,
                HostFormField::User,
                HostFormField::Port,
                HostFormField::Identity,
                HostFormField::RemoteCommand,
            ],
            HostsTab::Rdp => &[
                HostFormField::Name,
                HostFormField::Hostname,
                HostFormField::Port,
                HostFormField::User,
                HostFormField::Domain,
                HostFormField::Width,
                HostFormField::Height,
                HostFormField::SshHost,
                HostFormField::SshLocalPort,
                HostFormField::SshRemoteHost,
            ],
        }
    }

    pub(crate) fn toggles(&self) -> &'static [HostFormField] {
        match self.tab {
            HostsTab::Ssh => &[HostFormField::Sftp, HostFormField::Mosh],
            HostsTab::Rdp => &[HostFormField::Clipboard, HostFormField::DynamicResize],
        }
    }

    pub(crate) fn value(&self, field: HostFormField) -> &str {
        match field {
            HostFormField::Name => &self.name,
            HostFormField::Hostname => &self.hostname,
            HostFormField::User => &self.user,
            HostFormField::Port => &self.port,
            HostFormField::Identity => &self.identity,
            HostFormField::RemoteCommand => &self.remote_command,
            HostFormField::Domain => &self.domain,
            HostFormField::Width => &self.width,
            HostFormField::Height => &self.height,
            HostFormField::SshHost => &self.ssh_host,
            HostFormField::SshLocalPort => &self.ssh_local_port,
            HostFormField::SshRemoteHost => &self.ssh_remote_host,
            _ => "",
        }
    }

    pub(crate) fn field_mut(&mut self, field: HostFormField) -> Option<&mut String> {
        Some(match field {
            HostFormField::Name => &mut self.name,
            HostFormField::Hostname => &mut self.hostname,
            HostFormField::User => &mut self.user,
            HostFormField::Port => &mut self.port,
            HostFormField::Identity => &mut self.identity,
            HostFormField::RemoteCommand => &mut self.remote_command,
            HostFormField::Domain => &mut self.domain,
            HostFormField::Width => &mut self.width,
            HostFormField::Height => &mut self.height,
            HostFormField::SshHost => &mut self.ssh_host,
            HostFormField::SshLocalPort => &mut self.ssh_local_port,
            HostFormField::SshRemoteHost => &mut self.ssh_remote_host,
            HostFormField::Sftp
            | HostFormField::Mosh
            | HostFormField::Clipboard
            | HostFormField::DynamicResize => return None,
        })
    }

    pub(crate) fn toggle_value(&self, field: HostFormField) -> bool {
        match field {
            HostFormField::Sftp => self.sftp,
            HostFormField::Mosh => self.use_mosh,
            HostFormField::Clipboard => self.clipboard,
            HostFormField::DynamicResize => self.dynamic_resize,
            _ => false,
        }
    }

    pub(crate) fn toggle(&mut self, field: HostFormField) {
        match field {
            HostFormField::Sftp => self.sftp = !self.sftp,
            HostFormField::Mosh => self.use_mosh = !self.use_mosh,
            HostFormField::Clipboard => self.clipboard = !self.clipboard,
            HostFormField::DynamicResize => self.dynamic_resize = !self.dynamic_resize,
            _ => {}
        }
    }

    pub(crate) fn cycle(&mut self, forward: bool) {
        let mut order: Vec<HostFormField> = self.fields().to_vec();
        order.extend_from_slice(self.toggles());
        let pos = order.iter().position(|f| *f == self.focus).unwrap_or(0);
        let len = order.len();
        let next = if forward {
            (pos + 1) % len
        } else {
            (pos + len - 1) % len
        };
        self.focus = order[next];
    }

    pub(crate) fn append(&mut self, text: &str) {
        if self.focus.is_toggle() {
            return;
        }
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if let Some(value) = self.field_mut(self.focus) {
            value.push_str(&filtered);
            self.error = None;
        }
    }

    pub(crate) fn backspace(&mut self) {
        if let Some(value) = self.field_mut(self.focus) {
            value.pop();
            self.error = None;
        }
    }

    pub(crate) fn clear_focus(&mut self) {
        if let Some(value) = self.field_mut(self.focus) {
            value.clear();
            self.error = None;
        }
    }
}
