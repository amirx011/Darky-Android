mod editor;
mod store;

pub(crate) use editor::{HostEditor, HostsEntry};

use crate::{App, HostFormField, HostsTab};
use darky_core::snippets::{self, RdpHost, SshHost};

impl App {
    pub(crate) fn refresh_hosts(&mut self) {
        let query = self.hosts_query.trim().to_lowercase();
        let mut entries = Vec::new();
        let data = snippets::load_snippets();
        match self.ui.hosts_tab {
            HostsTab::Ssh => {
                let saved = &data.ssh_hosts;
                for (index, host) in saved.iter().enumerate() {
                    let entry = Self::ssh_entry(Some(index), None, host);
                    if entry.matches(&query) {
                        entries.push(entry);
                    }
                }
                let config = snippets::load_ssh_hosts();
                for (index, host) in config.iter().enumerate() {
                    if saved.iter().any(|saved| saved.name == host.name) {
                        continue;
                    }
                    let entry = Self::ssh_entry(None, Some(index), host);
                    if entry.matches(&query) {
                        entries.push(entry);
                    }
                }
            }
            HostsTab::Rdp => {
                for (index, host) in data.rdp_hosts.iter().enumerate() {
                    let entry = Self::rdp_entry(index, host);
                    if entry.matches(&query) {
                        entries.push(entry);
                    }
                }
            }
        }
        self.hosts_entries = entries;
        if let Some(confirm) = self.ui.hosts_delete_confirm {
            if confirm >= self.hosts_entries.len() {
                self.ui.hosts_delete_confirm = None;
            }
        }
        self.ui.hosts_scroll = self.ui.hosts_scroll.max(0.0);
        let row_h = crate::HOSTS_ROW_HEIGHT;
        let max =
            (self.hosts_entries.len().saturating_sub(self.ui.hosts_visible_rows.max(1))) as f32
                * row_h;
        self.ui.max_hosts_scroll = max.max(0.0);
        if self.ui.hosts_scroll > self.ui.max_hosts_scroll {
            self.ui.hosts_scroll = self.ui.max_hosts_scroll;
        }
    }

    fn ssh_entry(
        saved_index: Option<usize>,
        config_index: Option<usize>,
        host: &SshHost,
    ) -> HostsEntry {
        let hostname = host.hostname.as_deref().unwrap_or(&host.name);
        let target = match &host.user {
            Some(user) if !user.is_empty() => format!("{user}@{hostname}"),
            _ => hostname.to_string(),
        };
        let sub = match host.port {
            Some(port) => format!("{target}:{port}"),
            None => target,
        };
        let detail = host
            .remote_command
            .clone()
            .filter(|v| !v.is_empty())
            .or_else(|| host.identity_file.clone())
            .unwrap_or_default();
        HostsEntry {
            tab: HostsTab::Ssh,
            saved_index,
            config_index,
            name: host.name.clone(),
            sub,
            detail,
            sftp: host.sftp,
            use_mosh: host.use_mosh,
        }
    }

    fn rdp_entry(index: usize, host: &RdpHost) -> HostsEntry {
        let hostname = host.hostname.as_deref().unwrap_or(&host.name);
        let target = match &host.username {
            Some(user) if !user.is_empty() => format!("{user}@{hostname}"),
            _ => hostname.to_string(),
        };
        let sub = match host.port {
            Some(port) => format!("{target}:{port}"),
            None => target,
        };
        HostsEntry {
            tab: HostsTab::Rdp,
            saved_index: Some(index),
            config_index: None,
            name: host.name.clone(),
            sub,
            detail: host.domain.clone().unwrap_or_default(),
            sftp: false,
            use_mosh: false,
        }
    }

    pub(crate) fn open_hosts(&mut self, tab: HostsTab) {
        if self.storage_prompt_blocking() {
            return;
        }
        self.close_palette();
        if self.list_mode.is_some() {
            self.close_list();
        }
        self.hints_open = false;
        self.hint_matches.clear();
        self.ui.tab_list_open = false;
        if self.search_open {
            self.toggle_search();
        }
        self.ui.theme_menu_open = false;
        self.ui.starship_menu_open = false;
        if self.ui.settings_open {
            self.close_settings();
        }
        self.ui.hosts_open = true;
        self.ui.hosts_tab = tab;
        self.hosts_query.clear();
        self.hosts_editor = None;
        self.ui.hosts_scroll = 0.0;
        self.ui.hosts_editor_reveal = false;
        self.ui.hosts_editor_last_body = 0.0;
        self.ui.hosts_search_focus = false;
        self.ui.hosts_delete_confirm = None;
        self.ui.hosts_notice = None;
        self.ui.preedit.clear();
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(false);
        self.refresh_hosts();
        self.request_redraw();
    }

    pub(crate) fn close_hosts(&mut self) {
        if !self.ui.hosts_open && self.hosts_editor.is_none() {
            return;
        }
        self.ui.hosts_open = false;
        self.hosts_editor = None;
        self.hosts_query.clear();
        self.hosts_entries.clear();
        self.ui.hosts_scroll = 0.0;
        self.ui.hosts_editor_reveal = false;
        self.ui.hosts_editor_last_body = 0.0;
        self.ui.hosts_search_focus = false;
        self.ui.hosts_delete_confirm = None;
        self.ui.hosts_notice = None;
        self.ui.preedit.clear();
        #[cfg(target_os = "android")]
        self.set_soft_keyboard(false);
        self.request_redraw();
    }

    pub(crate) fn hosts_focus_search(&mut self) {
        self.ui.hosts_search_focus = true;
        self.ui.hosts_delete_confirm = None;
        #[cfg(target_os = "android")]
        if !self.ui.mobile_keyboard {
            self.set_soft_keyboard(true);
        }
        self.request_redraw();
    }

    pub(crate) fn hosts_blur_search(&mut self) {
        if self.ui.hosts_search_focus {
            self.ui.hosts_search_focus = false;
            #[cfg(target_os = "android")]
            self.set_soft_keyboard(false);
            self.request_redraw();
        }
    }

    pub(crate) fn hosts_set_tab(&mut self, tab: HostsTab) {
        if self.ui.hosts_tab != tab {
            self.ui.hosts_tab = tab;
            self.ui.hosts_scroll = 0.0;
            self.ui.hosts_delete_confirm = None;
            self.refresh_hosts();
        }
        self.request_redraw();
    }

    pub(crate) fn hosts_open_add(&mut self) {
        self.hosts_editor = Some(HostEditor::blank(self.ui.hosts_tab));
        self.ui.hosts_scroll = 0.0;
        self.ui.hosts_editor_reveal = true;
        self.ui.hosts_delete_confirm = None;
        self.ui.preedit.clear();
        #[cfg(target_os = "android")]
        if !self.ui.mobile_keyboard {
            self.set_soft_keyboard(true);
        }
        self.request_redraw();
    }

    pub(crate) fn hosts_open_edit(&mut self, index: usize) {
        let Some(entry) = self.hosts_entries.get(index).cloned() else {
            return;
        };
        if entry.config() {
            return;
        }
        let Some(saved_index) = entry.saved_index else {
            return;
        };
        let data = snippets::load_snippets();
        let editor = match entry.tab {
            HostsTab::Ssh => data
                .ssh_hosts
                .get(saved_index)
                .map(|host| HostEditor::from_ssh(saved_index, host)),
            HostsTab::Rdp => data
                .rdp_hosts
                .get(saved_index)
                .map(|host| HostEditor::from_rdp(saved_index, host)),
        };
        if let Some(editor) = editor {
            self.hosts_editor = Some(editor);
            self.ui.hosts_scroll = 0.0;
            self.ui.hosts_editor_reveal = true;
            self.ui.hosts_delete_confirm = None;
            self.ui.preedit.clear();
            #[cfg(target_os = "android")]
            if !self.ui.mobile_keyboard {
                self.set_soft_keyboard(true);
            }
            self.request_redraw();
        }
    }

    pub(crate) fn hosts_cancel_editor(&mut self) {
        if self.hosts_editor.take().is_some() {
            self.ui.hosts_scroll = 0.0;
            self.ui.hosts_editor_reveal = false;
            self.ui.preedit.clear();
            #[cfg(target_os = "android")]
            self.set_soft_keyboard(false);
            self.request_redraw();
        }
    }

    pub(crate) fn hosts_focus_field(&mut self, field: HostFormField) {
        if let Some(editor) = self.hosts_editor.as_mut() {
            if !field.is_toggle() {
                editor.focus = field;
            }
            self.ui.hosts_editor_reveal = true;
            #[cfg(target_os = "android")]
            if !self.ui.mobile_keyboard {
                self.set_soft_keyboard(true);
            }
            self.request_redraw();
        }
    }

    pub(crate) fn hosts_toggle_field(&mut self, field: HostFormField) {
        if let Some(editor) = self.hosts_editor.as_mut() {
            editor.toggle(field);
            self.ui.hosts_editor_reveal = true;
            self.request_redraw();
        }
    }

    pub(crate) fn hosts_cycle_focus(&mut self, forward: bool) {
        if let Some(editor) = self.hosts_editor.as_mut() {
            editor.cycle(forward);
            self.ui.hosts_editor_reveal = true;
            self.request_redraw();
        }
    }

    pub(crate) fn hosts_append_text(&mut self, text: &str) {
        if self.hosts_editor.is_some() {
            if let Some(editor) = self.hosts_editor.as_mut() {
                editor.append(text);
            }
            self.request_redraw();
            return;
        }
        if self.ui.hosts_search_focus {
            let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
            if !filtered.is_empty() {
                self.hosts_query.push_str(&filtered);
                self.ui.preedit.clear();
                self.refresh_hosts();
                self.request_redraw();
            }
        }
    }

    pub(crate) fn hosts_backspace(&mut self) {
        if self.hosts_editor.is_some() {
            if let Some(editor) = self.hosts_editor.as_mut() {
                editor.backspace();
            }
            self.request_redraw();
            return;
        }
        if self.ui.hosts_search_focus && self.hosts_query.pop().is_some() {
            self.ui.preedit.clear();
            self.refresh_hosts();
            self.request_redraw();
        }
    }

    pub(crate) fn hosts_clear_search(&mut self) {
        if !self.hosts_query.is_empty() {
            self.hosts_query.clear();
            self.refresh_hosts();
        }
        self.request_redraw();
    }

    pub(crate) fn hosts_escape(&mut self) {
        if self.hosts_editor.is_some() {
            self.hosts_cancel_editor();
        } else if self.ui.hosts_search_focus {
            self.hosts_blur_search();
        } else {
            self.close_hosts();
        }
    }
}
