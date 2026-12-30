use crate::*;

impl App {
    pub(crate) fn schedule_session_save(&mut self) {
        self.session_dirty = true;
        self.session_save_deadline = Some(Instant::now() + Duration::from_millis(250));
    }

    pub(crate) fn flush_session_save(&mut self) {
        if !self.session_dirty {
            return;
        }
        self.session_dirty = false;
        self.session_save_deadline = None;
        self.save_session();
    }

    /// True while the restored session is waiting for Android rootfs setup.
    pub(crate) fn initial_tab_deferred(&self) -> bool {
        #[cfg(target_os = "android")]
        {
            self.tabs.is_empty()
                && (!crate::android::guest_setup_view().ready || self.ui.android_storage_prompt)
        }
        #[cfg(not(target_os = "android"))]
        {
            false
        }
    }

    /// Create the initial tab once the window and Android guest rootfs are
    /// ready, restoring the saved session when available.
    pub(crate) fn ensure_initial_tab(&mut self) {
        if !self.tabs.is_empty() || self.window.is_none() {
            return;
        }
        #[cfg(target_os = "android")]
        if !crate::android::guest_setup_view().ready || self.ui.android_storage_prompt {
            return;
        }
        if self.config.local_display_auto_start {
            self.ensure_display_started();
        }
        if !self.restore_session() {
            self.add_tab();
        }
        self.sync_display_foreground();
    }

    pub(crate) fn save_session(&self) {
        if !self.config.restore_session || self.tabs.is_empty() {
            // Do not wipe the saved session while Android is still extracting
            // the rootfs; tab restoration is deferred until setup is ready.
            if self.config.restore_session && self.initial_tab_deferred() {
                return;
            }
            if let Err(err) = app_config::remove_session() {
                eprintln!("darky: could not clear session: {err}");
            }
            return;
        }
        let groups = self.group_ids();
        let active_group = self
            .active_group()
            .and_then(|g| groups.iter().position(|x| *x == g))
            .unwrap_or(0);
        let mut out_groups = Vec::new();
        for &group in &groups {
            let pane_indices: Vec<usize> = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, tab)| tab.group == group)
                .map(|(index, _)| index)
                .collect();
            if pane_indices.is_empty() {
                continue;
            }
            let tab_ids: Vec<usize> = pane_indices.iter().map(|&i| self.tabs[i].id).collect();
            let panes: Vec<serde_json::Value> = pane_indices
                .iter()
                .map(|&i| {
                    let kind = self.tabs[i].kind;
                    if kind.is_rdp() {
                        // RDP tabs are restored credential-free; only the
                        // pane kind is persisted.
                        serde_json::json!({ "kind": kind })
                    } else {
                        serde_json::json!({
                            "cwd": self.tabs[i].cwd,
                            "title": self.tabs[i].title,
                            "customTitle": self.tabs[i].custom_title,
                            "kind": kind,
                        })
                    }
                })
                .collect();
            let active_id = self.group_focus.get(&group).copied().unwrap_or(tab_ids[0]);
            let active_pane = tab_ids.iter().position(|id| *id == active_id).unwrap_or(0);
            let split = self
                .split_trees
                .get(&group)
                .map(|tree| tree.to_json(&tab_ids));
            out_groups.push(serde_json::json!({
                "active": active_pane,
                "panes": panes,
                "split": split,
            }));
        }
        let data = serde_json::json!({
            "version": 2,
            "activeGroup": active_group,
            "groups": out_groups,
        });
        if let Err(err) = app_config::save_session(&data.to_string()) {
            eprintln!("darky: could not save session: {err}");
        }
    }

    /// Restore saved tab groups and their split panes before the first tab
    /// is created.
    pub(crate) fn restore_session(&mut self) -> bool {
        if !self.config.restore_session {
            return false;
        }
        let Some(raw) = app_config::load_session() else {
            return false;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return false;
        };
        let Some(saved_groups) = value.get("groups").and_then(|v| v.as_array()) else {
            return false;
        };
        // Validate everything up front so a corrupt snapshot never leaves a
        // half-restored session behind.
        let mut specs: Vec<PendingGroup<'_>> = Vec::new();
        let mut total_panes = 0usize;
        for saved in saved_groups {
            let Some(panes) = saved.get("panes").and_then(|v| v.as_array()) else {
                continue;
            };
            if panes.is_empty() {
                continue;
            }
            let cwds: Vec<Option<String>> = panes
                .iter()
                .map(|pane| {
                    pane.get("cwd")
                        .and_then(|v| v.as_str())
                        .filter(|p| darky_core::pty::cwd_exists(p))
                        .map(str::to_string)
                })
                .collect();
            let custom_titles: Vec<Option<String>> = panes
                .iter()
                .map(|pane| {
                    pane.get("customTitle")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                })
                .collect();
            let kinds: Vec<TabKind> = panes
                .iter()
                .map(|pane| {
                    pane.get("kind")
                        .cloned()
                        .and_then(|value| serde_json::from_value::<TabKind>(value).ok())
                        .unwrap_or(TabKind::Terminal)
                })
                .collect();
            total_panes += cwds.len();
            if total_panes > 32 {
                return false;
            }
            let active = saved.get("active").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let split = saved.get("split").filter(|v| !v.is_null());
            specs.push(PendingGroup {
                cwds,
                custom_titles,
                kinds,
                active,
                split,
            });
        }
        if total_panes == 0 {
            return false;
        }
        let wanted_active_group = value
            .get("activeGroup")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let mut selected: Option<usize> = None;
        for (group_pos, group_spec) in specs.into_iter().enumerate() {
            let PendingGroup {
                cwds,
                custom_titles,
                kinds,
                active: saved_active,
                split,
            } = group_spec;
            let group = self.next_group_id;
            self.next_group_id += 1;
            let mut tab_ids = Vec::new();
            for ((cwd, custom_title), kind) in
                cwds.iter().zip(custom_titles).zip(kinds)
            {
                self.add_tab_at_kind(
                    cwd.as_deref(),
                    self.last_cols.max(2),
                    self.last_rows.max(2),
                    group,
                    false,
                    None,
                    kind,
                );
                if let Some(tab) = self.tabs.last_mut() {
                    if custom_title.is_some() {
                        tab.custom_title = custom_title;
                    }
                    tab_ids.push(tab.id);
                }
            }
            if tab_ids.is_empty() {
                continue;
            }
            if tab_ids.len() > 1 {
                let parsed = split
                    .and_then(|value| SplitNode::from_json(value, &tab_ids))
                    .filter(|tree| {
                        let mut leaves = Vec::new();
                        tree.leaf_tabs(&mut leaves);
                        leaves.sort_unstable();
                        let mut expected = tab_ids.clone();
                        expected.sort_unstable();
                        leaves == expected && matches!(tree, SplitNode::Split { .. })
                    });
                let tree = parsed.unwrap_or_else(|| {
                    let mut tree = SplitNode::Leaf { tab: tab_ids[0] };
                    for &id in &tab_ids[1..] {
                        tree = SplitNode::Split {
                            axis: SplitAxis::Columns,
                            ratio: 0.5,
                            first: Box::new(tree),
                            second: Box::new(SplitNode::Leaf { tab: id }),
                        };
                    }
                    tree
                });
                self.split_trees.insert(group, tree);
            }
            let local_active = saved_active.min(tab_ids.len() - 1);
            self.group_focus.insert(group, tab_ids[local_active]);
            if group_pos == wanted_active_group {
                if let Some(index) = self
                    .tabs
                    .iter()
                    .position(|tab| tab.id == tab_ids[local_active])
                {
                    selected = Some(index);
                }
            }
        }
        if self.tabs.is_empty() {
            return false;
        }
        self.active = selected.unwrap_or(0).min(self.tabs.len().saturating_sub(1));
        if let Some(tab) = self.tabs.get(self.active) {
            self.group_focus.insert(tab.group, tab.id);
        }
        true
    }
}
