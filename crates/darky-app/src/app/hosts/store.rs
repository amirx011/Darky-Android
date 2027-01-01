use super::editor::HostEditor;
use crate::{messages, App, HostsTab};
use darky_core::snippets::{self, RdpHost, SshHost};

fn optional(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

fn parse_u16(value: &str) -> Result<Option<u16>, ()> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    match value.parse::<u16>() {
        Ok(n) if n >= 1 => Ok(Some(n)),
        _ => Err(()),
    }
}

enum HostsBuild {
    Ssh(SshHost),
    Rdp(RdpHost),
}

impl App {
    pub(crate) fn hosts_save_editor(&mut self) {
        let Some(editor) = self.hosts_editor.clone() else {
            return;
        };
        let msg = messages(self.lang);
        let mut data = snippets::load_snippets();
        let build = match editor.tab {
            HostsTab::Ssh => Self::build_ssh_host(&data, &editor, msg),
            HostsTab::Rdp => Self::build_rdp_host(&data, &editor, msg),
        };
        let build = match build {
            Ok(value) => value,
            Err(err) => {
                if let Some(editor) = self.hosts_editor.as_mut() {
                    editor.error = Some(err);
                }
                self.request_redraw();
                return;
            }
        };
        if let Some(editor) = self.hosts_editor.as_mut() {
            editor.error = None;
        }
        match build {
            HostsBuild::Ssh(host) => {
                if let Some(index) = editor.editing {
                    if let Some(slot) = data.ssh_hosts.get_mut(index) {
                        *slot = host;
                    } else {
                        data.ssh_hosts.push(host);
                    }
                } else {
                    data.ssh_hosts.push(host);
                }
            }
            HostsBuild::Rdp(host) => {
                if let Some(index) = editor.editing {
                    if let Some(slot) = data.rdp_hosts.get_mut(index) {
                        *slot = host;
                    } else {
                        data.rdp_hosts.push(host);
                    }
                } else {
                    data.rdp_hosts.push(host);
                }
            }
        }
        match snippets::save_snippets(&data) {
            Ok(()) => {
                self.hosts_editor = None;
                self.ui.hosts_scroll = 0.0;
                self.ui.preedit.clear();
                self.ui.hosts_notice = Some((msg.hosts_notice_saved.to_string(), false));
                #[cfg(target_os = "android")]
                self.set_soft_keyboard(false);
                self.refresh_hosts();
            }
            Err(err) => {
                self.ui.hosts_notice =
                    Some((format!("{}{err}", msg.hosts_notice_save_failed), true));
            }
        }
        self.request_redraw();
    }

    fn build_ssh_host(
        data: &snippets::SnippetsFile,
        editor: &HostEditor,
        msg: &crate::i18n::Msg,
    ) -> Result<HostsBuild, String> {
        let name = editor.name.trim();
        if name.is_empty() {
            return Err(msg.hosts_error_name_required.to_string());
        }
        let port = parse_u16(&editor.port).map_err(|_| msg.hosts_error_port.to_string())?;
        let mut host = editor
            .editing
            .and_then(|index| data.ssh_hosts.get(index).cloned())
            .unwrap_or_default();
        host.name = name.to_string();
        host.hostname = optional(&editor.hostname);
        host.user = optional(&editor.user);
        host.port = port;
        host.identity_file = optional(&editor.identity);
        host.remote_command = optional(&editor.remote_command);
        host.sftp = editor.sftp;
        host.use_mosh = editor.use_mosh;
        host.bookmark = true;
        host.validate()
            .map_err(|err| format!("{}{err}", msg.hosts_error_invalid))?;
        Ok(HostsBuild::Ssh(host))
    }

    fn build_rdp_host(
        data: &snippets::SnippetsFile,
        editor: &HostEditor,
        msg: &crate::i18n::Msg,
    ) -> Result<HostsBuild, String> {
        let name = editor.name.trim();
        if name.is_empty() {
            return Err(msg.hosts_error_name_required.to_string());
        }
        let port = parse_u16(&editor.port).map_err(|_| msg.hosts_error_port.to_string())?;
        let width = parse_u16(&editor.width).map_err(|_| msg.hosts_error_size.to_string())?;
        let height = parse_u16(&editor.height).map_err(|_| msg.hosts_error_size.to_string())?;
        let local_port =
            parse_u16(&editor.ssh_local_port).map_err(|_| msg.hosts_error_port.to_string())?;
        let mut host = editor
            .editing
            .and_then(|index| data.rdp_hosts.get(index).cloned())
            .unwrap_or_default();
        host.name = name.to_string();
        host.hostname = optional(&editor.hostname);
        host.port = port;
        host.username = optional(&editor.user);
        host.domain = optional(&editor.domain);
        host.width = width;
        host.height = height;
        host.dynamic_resize = editor.dynamic_resize;
        host.clipboard = if editor.clipboard {
            snippets::RdpClipboardPolicy::Enabled
        } else {
            snippets::RdpClipboardPolicy::Disabled
        };
        host.ssh_host = optional(&editor.ssh_host);
        host.ssh_local_port = local_port;
        host.ssh_remote_host = optional(&editor.ssh_remote_host);
        host.validate()
            .map_err(|err| format!("{}{err}", msg.hosts_error_invalid))?;
        Ok(HostsBuild::Rdp(host))
    }

    pub(crate) fn hosts_delete(&mut self, index: usize) {
        let Some(entry) = self.hosts_entries.get(index).cloned() else {
            return;
        };
        if entry.config() {
            return;
        }
        let Some(saved_index) = entry.saved_index else {
            return;
        };
        if self.ui.hosts_delete_confirm != Some(index) {
            self.ui.hosts_delete_confirm = Some(index);
            self.request_redraw();
            return;
        }
        self.ui.hosts_delete_confirm = None;
        let msg = messages(self.lang);
        let mut data = snippets::load_snippets();
        match entry.tab {
            HostsTab::Ssh => {
                if saved_index < data.ssh_hosts.len() {
                    data.ssh_hosts.remove(saved_index);
                }
            }
            HostsTab::Rdp => {
                if saved_index < data.rdp_hosts.len() {
                    data.rdp_hosts.remove(saved_index);
                }
            }
        }
        match snippets::save_snippets(&data) {
            Ok(()) => {
                self.ui.hosts_notice = Some((msg.hosts_notice_removed.to_string(), false));
                if self.hosts_editor.is_some() {
                    self.hosts_editor = None;
                }
                self.refresh_hosts();
            }
            Err(err) => {
                self.ui.hosts_notice =
                    Some((format!("{}{err}", msg.hosts_notice_save_failed), true));
            }
        }
        self.request_redraw();
    }

    pub(crate) fn hosts_editor_delete(&mut self) {
        let Some(index) = self.hosts_editor.as_ref().and_then(|e| e.editing) else {
            return;
        };
        let tab = self.ui.hosts_tab;
        self.hosts_cancel_editor();
        let data = snippets::load_snippets();
        let name = match tab {
            HostsTab::Ssh => data.ssh_hosts.get(index).map(|h| h.name.clone()),
            HostsTab::Rdp => data.rdp_hosts.get(index).map(|h| h.name.clone()),
        };
        let Some(name) = name else {
            return;
        };
        let target = self.hosts_entries.iter().position(|entry| {
            entry.tab == tab && entry.saved_index == Some(index) && entry.name == name
        });
        if let Some(target) = target {
            self.hosts_delete(target);
            self.hosts_delete(target);
        }
    }

    pub(crate) fn hosts_connect(&mut self, index: usize) {
        let Some(entry) = self.hosts_entries.get(index).cloned() else {
            return;
        };
        let msg = messages(self.lang);
        match entry.tab {
            HostsTab::Ssh => {
                let host = if let Some(saved_index) = entry.saved_index {
                    snippets::load_snippets()
                        .ssh_hosts
                        .get(saved_index)
                        .cloned()
                } else if let Some(config_index) = entry.config_index {
                    snippets::load_ssh_hosts()
                        .get(config_index)
                        .cloned()
                } else {
                    None
                };
                let Some(host) = host else {
                    return;
                };
                self.close_hosts();
                self.open_ssh_host(&host.name, host.argv_for(host.sftp));
            }
            HostsTab::Rdp => {
                let Some(saved_index) = entry.saved_index else {
                    return;
                };
                let Some(host) = snippets::load_snippets()
                    .rdp_hosts
                    .get(saved_index)
                    .cloned()
                else {
                    return;
                };
                if let Err(err) = host.validate() {
                    self.ui.hosts_notice =
                        Some((format!("{}{err}", msg.hosts_error_invalid), true));
                    self.request_redraw();
                    return;
                }
                self.close_hosts();
                if !self.connect_rdp_host(host) {
                    self.show_toast(msg.hosts_error_invalid, true);
                }
            }
        }
    }
}
