use crate::*;

fn apply_set_color_pairs(
    config: &mut Config,
    presets: &PresetFile,
    pairs: &[(String, String)],
) -> Result<bool, String> {
    let mut changed = false;
    let mut explicit_mode: Option<String> = None;
    let mut implied_mode: Option<&'static str> = None;
    for (key, value) in pairs {
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match key.as_str() {
            "theme" | "color" => {
                let (base, mode) = resolve_profile_theme(value, presets)
                    .ok_or_else(|| format!("unknown theme: {value}"))?;
                config.theme = base;
                if let Some(mode) = mode {
                    implied_mode = Some(mode);
                }
                changed = true;
            }
            "mode" => {
                if !is_valid_mode(value) {
                    return Err(format!("unknown mode: {value}"));
                }
                explicit_mode = Some(value.to_string());
                changed = true;
            }
            _ => return Err(format!("unsupported color key: {key}")),
        }
    }
    if changed {
        if let Some(mode) = explicit_mode {
            config.mode = mode;
        } else if let Some(mode) = implied_mode {
            // A theme name implies dark/light for legacy configs, but it must
            // not pull an explicit "follow the system" mode back to a fixed one.
            if config.mode != "system" {
                config.mode = mode.to_string();
            }
        }
    }
    Ok(changed)
}

impl App {
    pub(crate) fn drain_rc_requests(&mut self) {
        // Cold-start RUN_COMMAND intents can arrive before the window/tab is
        // ready; leaving them queued avoids failing with "no active tab".
        if self.tabs.is_empty() {
            return;
        }
        for envelope in rc::take_requests() {
            let reply = self.handle_rc_command(envelope.cmd);
            let _ = envelope.reply_tx.send(reply);
        }
    }

    pub(crate) fn rc_tab_index(
        &self,
        tab_id: Option<usize>,
        match_spec: Option<&str>,
    ) -> Result<usize, String> {
        if let Some(id) = tab_id {
            return self
                .tabs
                .iter()
                .position(|tab| tab.id == id)
                .ok_or_else(|| format!("no tab with id {id}"));
        }
        if let Some(spec) = match_spec.map(str::trim).filter(|spec| !spec.is_empty()) {
            if spec.eq_ignore_ascii_case("active") {
                return self
                    .tabs
                    .get(self.active)
                    .map(|_| self.active)
                    .ok_or_else(|| "no active tab".to_string());
            }
            if let Some(raw) = spec.strip_prefix("id:") {
                let id: usize = raw
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid tab id in match: {spec}"))?;
                return self
                    .tabs
                    .iter()
                    .position(|tab| tab.id == id)
                    .ok_or_else(|| format!("no tab matching {spec}"));
            }
            let (field, needle) = if let Some(rest) = spec.strip_prefix("title:") {
                ("title", rest)
            } else if let Some(rest) = spec.strip_prefix("cwd:") {
                ("cwd", rest)
            } else {
                ("", spec)
            };
            let needle = needle.trim().to_lowercase();
            let index = self.tabs.iter().position(|tab| {
                if needle.is_empty() {
                    return false;
                }
                match field {
                    "title" => tab_display_title(tab).to_lowercase().contains(&needle),
                    "cwd" => tab.cwd.to_lowercase().contains(&needle),
                    _ => {
                        tab_display_title(tab).to_lowercase().contains(&needle)
                            || tab.cwd.to_lowercase().contains(&needle)
                    }
                }
            });
            return index.ok_or_else(|| format!("no tab matching {spec}"));
        }
        if self.tabs.get(self.active).is_some() {
            Ok(self.active)
        } else {
            Err("no active tab".to_string())
        }
    }

    pub(crate) fn rc_tab_text(&self, index: usize, extent: &str) -> Result<String, String> {
        let Some(tab) = self.tabs.get(index) else {
            return Err("no such tab".to_string());
        };
        let term = &tab.terminal;
        match extent {
            "screen" | "viewport" => Ok(lines_plain_text(term.lines().iter())),
            "all" | "scrollback" | "history" => {
                let lines = term.searchable_lines();
                Ok(lines_plain_text(lines.iter().map(|(_, line)| *line)))
            }
            "last_cmd_output" | "last-cmd-output" | "output" => {
                Ok(last_output_text(term).unwrap_or_default())
            }
            other => Err(format!("unsupported get-text extent: {other}")),
        }
    }

    pub(crate) fn rc_launch_tab(
        &mut self,
        kind: &str,
        cwd: Option<String>,
        title: Option<String>,
        profile: Option<String>,
        argv: Vec<String>,
    ) -> Result<serde_json::Value, String> {
        let kind = kind.trim();
        if !matches!(kind, "tab" | "split-right" | "split-down") {
            return Err(format!("unsupported launch type: {kind}"));
        }
        if argv.iter().any(|arg| arg.contains('\0')) {
            return Err("launch argv contains a NUL byte".to_string());
        }
        let mut selected: Option<Profile> = None;
        if let Some(name) = profile
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            self.reload_profiles();
            let found = self
                .profiles
                .iter()
                .find(|candidate| candidate.name.eq_ignore_ascii_case(name))
                .cloned()
                .ok_or_else(|| format!("unknown profile: {name}"))?;
            selected = Some(found);
        }
        if !argv.is_empty() {
            let profile = selected.get_or_insert_with(|| {
                let mut profile = Profile::new(title.clone().unwrap_or_else(|| "rc".to_string()));
                profile.name.clear();
                profile
            });
            profile.command = Some(argv);
        }
        if let Some(profile) = &selected {
            self.apply_profile_config(profile);
        }
        let target_cwd = cwd.or_else(|| {
            selected
                .as_ref()
                .and_then(|profile| profile.initial_cwd.clone())
        });
        let index = if kind == "tab" {
            let (cols, rows) = new_tab_size(
                self.tabs
                    .get(self.active)
                    .map(|tab| (tab.terminal.cols, tab.terminal.rows)),
                self.last_cols,
                self.last_rows,
            );
            let group = self.next_group_id;
            self.next_group_id += 1;
            self.add_tab_at_profile(
                target_cwd.as_deref(),
                cols,
                rows,
                group,
                true,
                selected.as_ref(),
            )
            .ok_or_else(|| "could not create tab".to_string())?
        } else {
            let Some(active_tab) = self.tabs.get(self.active) else {
                return Err("no active pane".to_string());
            };
            let active_id = active_tab.id;
            let group = active_tab.group;
            let axis = if kind == "split-right" {
                SplitAxis::Columns
            } else {
                SplitAxis::Rows
            };
            let (cols, rows) =
                split_pane_size(active_tab.terminal.cols, active_tab.terminal.rows, axis);
            let split_cwd = target_cwd.or_else(|| {
                let cwd = active_tab.cwd.clone();
                darky_core::pty::cwd_exists(&cwd).then_some(cwd)
            });
            let index = self
                .add_tab_at_profile(
                    split_cwd.as_deref(),
                    cols.max(2),
                    rows.max(2),
                    group,
                    false,
                    selected.as_ref(),
                )
                .ok_or_else(|| "could not create split".to_string())?;
            let new_id = self.tabs[index].id;
            let replacement = SplitNode::Split {
                axis,
                ratio: 0.5,
                first: Box::new(SplitNode::Leaf { tab: active_id }),
                second: Box::new(SplitNode::Leaf { tab: new_id }),
            };
            match self.split_trees.get_mut(&group) {
                Some(tree) if tree.contains(active_id) => {
                    tree.replace_leaf(active_id, replacement);
                }
                _ => {
                    self.split_trees.insert(group, replacement);
                }
            }
            self.active = index;
            self.group_focus.insert(group, new_id);
            index
        };
        if let Some(title) = title.filter(|title| !title.trim().is_empty()) {
            if let Some(tab) = self.tabs.get_mut(index) {
                tab.custom_title = Some(title);
            }
        }
        let tab_id = self.tabs[index].id;
        let tab_cwd = self.tabs[index].cwd.clone();
        self.save_session();
        self.request_redraw();
        Ok(serde_json::json!({
            "id": tab_id,
            "kind": kind,
            "cwd": tab_cwd,
        }))
    }

    pub(crate) fn handle_rc_command(&mut self, cmd: rc::RcCommand) -> rc::RcReply {
        match self.execute_rc_command(cmd) {
            Ok(data) => rc::RcReply::ok(data),
            Err(err) => rc::RcReply::error(err),
        }
    }

    pub(crate) fn execute_rc_command(
        &mut self,
        cmd: rc::RcCommand,
    ) -> Result<serde_json::Value, String> {
        use crate::rc::RcCommand;
        match cmd {
            RcCommand::Ls => {
                let tabs: Vec<serde_json::Value> = self
                    .tabs
                    .iter()
                    .enumerate()
                    .map(|(index, tab)| {
                        serde_json::json!({
                            "id": tab.id,
                            "title": tab_display_title(tab),
                            "cwd": tab.cwd,
                            "active": index == self.active,
                            "group": tab.group,
                            "profile": tab.profile_name,
                            "columns": tab.terminal.cols,
                            "rows": tab.terminal.rows,
                        })
                    })
                    .collect();
                Ok(serde_json::json!({"tabs": tabs}))
            }
            RcCommand::Launch {
                kind,
                cwd,
                title,
                profile,
                argv,
            } => self.rc_launch_tab(&kind, cwd, title, profile, argv),
            RcCommand::SendText {
                tab_id,
                match_spec,
                text,
            } => {
                let index = self.rc_tab_index(tab_id, match_spec.as_deref())?;
                let (id, pty_id, read_only) = {
                    let tab = &self.tabs[index];
                    (tab.id, tab.pty, tab.read_only)
                };
                if read_only {
                    return Err("tab is read-only".to_string());
                }
                let pty_id = pty_id.ok_or_else(|| "tab has no running shell".to_string())?;
                let bytes = text.replace("\r\n", "\r").replace('\n', "\r").into_bytes();
                self.pty.write_bytes(pty_id, &bytes)?;
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.selection = None;
                }
                self.last_input = Instant::now();
                self.request_redraw();
                Ok(serde_json::json!({"tab": id, "bytes": bytes.len()}))
            }
            RcCommand::GetText {
                tab_id,
                match_spec,
                extent,
            } => {
                let index = self.rc_tab_index(tab_id, match_spec.as_deref())?;
                let id = self.tabs[index].id;
                let text = self.rc_tab_text(index, &extent)?;
                Ok(serde_json::json!({
                    "tab": id,
                    "extent": extent,
                    "text": text,
                }))
            }
            RcCommand::FocusWindow {
                tab_id,
                match_spec,
            } => {
                let index = self.rc_tab_index(tab_id, match_spec.as_deref())?;
                self.select_tab(index);
                if let Some(window) = &self.window {
                    window.focus_window();
                }
                Ok(serde_json::json!({"tab": self.tabs[index].id}))
            }
            RcCommand::CloseWindow {
                tab_id,
                match_spec,
            } => {
                let index = self.rc_tab_index(tab_id, match_spec.as_deref())?;
                let id = self.tabs[index].id;
                self.close_tab(index);
                #[cfg(target_os = "android")]
                if self.tabs.is_empty() {
                    self.add_tab();
                    self.save_session();
                    self.request_redraw();
                }
                Ok(serde_json::json!({"closed": id}))
            }
            RcCommand::SetTabTitle {
                tab_id,
                match_spec,
                title,
            } => {
                let index = self.rc_tab_index(tab_id, match_spec.as_deref())?;
                let id = self.tabs[index].id;
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.custom_title = if title.trim().is_empty() {
                        None
                    } else {
                        Some(title.clone())
                    };
                }
                self.save_session();
                self.request_redraw();
                Ok(serde_json::json!({"tab": id, "title": title}))
            }
            RcCommand::SetFontSize { size, relative } => {
                let next = match relative {
                    Some(delta) => self.config.font_size + delta,
                    None => size,
                };
                if !next.is_finite() {
                    return Err("invalid font size".to_string());
                }
                self.set_font_size(next);
                Ok(serde_json::json!({"font_size": self.config.font_size}))
            }
            RcCommand::SetColors { pairs } => {
                let changed = apply_set_color_pairs(&mut self.config, &self.presets, &pairs)?;
                if changed {
                    self.apply_config();
                    self.schedule_save();
                }
                Ok(serde_json::json!({"changed": changed}))
            }
            RcCommand::Notify {
                title,
                body,
                urgency,
            } => {
                let title = title.unwrap_or_else(|| "Darky".to_string());
                let body = body.unwrap_or_default();
                #[cfg(target_os = "android")]
                crate::android::post_notification_rich(&title, &body, None, urgency.unwrap_or(1));
                #[cfg(not(target_os = "android"))]
                {
                    let _ = urgency;
                    self.show_toast(
                        if body.is_empty() {
                            title
                        } else {
                            format!("{title}: {body}")
                        },
                        false,
                    );
                }
                Ok(serde_json::json!({"notified": true}))
            }
            RcCommand::Toast { message } => {
                self.show_toast(message, false);
                Ok(serde_json::json!({"toast": true}))
            }
            RcCommand::Vibrate { ms } => {
                let ms = ms.unwrap_or(25).clamp(1, 5000);
                #[cfg(target_os = "android")]
                crate::android::vibrate(ms);
                Ok(serde_json::json!({"vibrated": ms}))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect()
    }

    #[test]
    fn set_colors_preserves_system_mode_unless_mode_given_explicitly() {
        let presets = crate::presets();
        let mut config = Config::defaults(&presets);
        assert_eq!(config.mode, "system");

        assert!(apply_set_color_pairs(
            &mut config,
            &presets,
            &pairs(&[("theme", "blue")])
        )
        .unwrap());
        assert_eq!(config.theme, "blue");
        assert_eq!(config.mode, "system");

        assert!(apply_set_color_pairs(
            &mut config,
            &presets,
            &pairs(&[("theme", "purple-light")])
        )
        .unwrap());
        assert_eq!(config.theme, "purple");
        assert_eq!(config.mode, "system");

        assert!(apply_set_color_pairs(
            &mut config,
            &presets,
            &pairs(&[("mode", "dark"), ("theme", "blue")])
        )
        .unwrap());
        assert_eq!(config.mode, "dark");

        assert!(apply_set_color_pairs(
            &mut config,
            &presets,
            &pairs(&[("theme", "blue"), ("mode", "light")])
        )
        .unwrap());
        assert_eq!(config.mode, "light");

        assert!(apply_set_color_pairs(
            &mut config,
            &presets,
            &pairs(&[("theme", "nonsense")])
        )
        .is_err());
    }
}
