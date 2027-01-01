use crate::ui::DisplayPaneView;
use crate::*;

impl App {
    /// Drop all window/GPU resources before Android destroys the native
    /// surface. The event loop and PTY sessions stay alive and the surfaces
    /// are recreated from `can_create_surfaces` when the Activity returns.
    #[cfg(target_os = "android")]
    pub(crate) fn teardown_surfaces(&mut self) {
        if let Some(window) = &self.window {
            let _ = window.request_ime_update(winit::window::ImeRequest::Disable);
        }
        self.cancel_touch_gesture();
        self.gpu = None;
        self.renderer = None;
        self.window = None;
        self.window_id = None;
        self.background = None;
        self.background_path.clear();
        self.measure = MeasureCache::default();
        self.ui.hover = None;
        self.mouse_button_down = None;
        self.display_buttons_down = 0;
        self.selection_drag = false;
        self.selection_drag_keep = false;
        self.selection_handle_drag = None;
        self.last_mouse_cell = None;
    }

    pub(crate) fn ui_scale(&self) -> f32 {
        self.window
            .as_ref()
            .map(|window| window.scale_factor() as f32)
            .unwrap_or(1.0)
    }

    /// Reconcile the mobile keyboard flag with the IME state so that system
    /// Back (which hides the keyboard without notifying the app) keeps taps
    /// and the Kbd button in sync.
    /// Reconcile the requested keyboard flag with a reported IME visibility.
    /// A recent explicit request gets a short grace window because the OS
    /// reports the old state asynchronously while the IME animates.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn apply_reported_keyboard_visibility(
        &mut self,
        visible: bool,
        now: std::time::Instant,
    ) {
        if visible == self.ui.mobile_keyboard {
            self.ui.ime_request_grace_until = None;
        } else if self
            .ui
            .ime_request_grace_until
            .is_none_or(|until| now >= until)
        {
            self.ui.mobile_keyboard = visible;
            self.ui.ime_request_grace_until = None;
            self.request_redraw();
        }
    }

    #[cfg(target_os = "android")]
    pub(crate) fn sync_keyboard_state(&mut self, bottom: f32) {
        let Some(base) = self.ime_base_bottom else {
            self.ime_base_bottom = Some(bottom);
            return;
        };
        let reported = crate::android::ime_visible_reported();
        let visible = reported.unwrap_or(bottom > base + 64.0 * self.ui_scale());
        if let Some(visible) = reported {
            self.apply_reported_keyboard_visibility(visible, std::time::Instant::now());
        } else if self.ui.mobile_keyboard != visible {
            self.ui.mobile_keyboard = visible;
            self.request_redraw();
        }
        if !visible && (bottom - base).abs() > 1.0 {
            // Navigation-bar inset changed while the keyboard was hidden.
            self.ime_base_bottom = Some(bottom);
        }
    }

    pub(crate) fn surface_insets(&self, width: u32, height: u32) -> Insets {
        #[cfg(target_os = "android")]
        {
            if let Some((left, top, right, bottom)) = crate::android::content_insets(width, height)
            {
                return Insets {
                    left,
                    top,
                    right,
                    bottom,
                };
            }
        }
        let _ = (width, height);
        Insets::default()
    }

    pub(crate) fn draw(&mut self) {
        #[cfg(target_os = "android")]
        if let Some(renderer) = self.renderer.as_mut() {
            if renderer.poll_system_fonts() {
                // UI text measurements taken before the Android system fonts
                // arrived used fallback metrics; drop them so layout reflows
                // with the final font database.
                self.measure = MeasureCache::default();
            }
        }
        let Some(window) = self.window.clone() else {
            return;
        };
        // Synchronized output holds presentation until the application ends
        // the frame, so intermediate PTY chunks never reach the screen.
        if let Some(tab) = self.tabs.get(self.active) {
            if tab.terminal.synchronized_output
                && self
                    .sync_started
                    .is_some_and(|started| started.elapsed() < SYNC_OUTPUT_TIMEOUT)
            {
                return;
            }
        }
        let size = window.surface_size();
        if size.width == 0 || size.height == 0 || self.gpu.is_none() || self.renderer.is_none() {
            return;
        }
        {
            let gpu = self.gpu.as_mut().unwrap();
            if gpu.config.width != size.width || gpu.config.height != size.height {
                let (cfg, transparent) = configure_surface(
                    &gpu.surface,
                    &gpu.adapter,
                    &gpu.device,
                    size.width,
                    size.height,
                );
                gpu.config = cfg;
                gpu.transparent = transparent;
            }
        }
        let scale = window.scale_factor() as f32;
        let now = Instant::now();
        self.refresh_selection_extras();
        let rtl = i18n::is_rtl(self.lang);
        let insets = self.surface_insets(size.width, size.height);
        #[cfg(target_os = "android")]
        self.sync_keyboard_state(insets.bottom);
        let keybar_rows = self.effective_keybar_rows();
        let mut layout = {
            let renderer = self.renderer.as_mut().unwrap();
            compute_layout(
                renderer,
                size.width as f32,
                size.height as f32,
                scale,
                &self.config,
                self.ui.settings_open || self.ui.hosts_open,
                rtl,
                insets,
                keybar_rows,
                self.ui.mobile_keyboard,
            )
        };
        if layout.mobile
            && !(self.ui.settings_open || self.ui.hosts_open)
            && self.display_active()
        {
            layout.term = Rect::new(
                layout.term.x,
                layout.insets.top,
                layout.term.w,
                layout.term.h + layout.topbar_h,
            );
        }
        layout.corner_radius = if cfg!(target_os = "android") || window.is_maximized() {
            0.0
        } else {
            12.0 * scale
        };
        let has_background = self.background.is_some();
        layout.bg_alpha = if self.gpu.as_ref().is_some_and(|g| g.transparent) {
            self.config.opacity.clamp(0.6, 1.0)
        } else if has_background {
            // Opaque surfaces cannot composite the desktop, but they can still
            // let the in-app background image show through translucent quads.
            self.config.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let term_area = layout.term;
        let pane_rects = self.compute_pane_rects(term_area, scale);
        self.last_panes = pane_rects.clone();
        self.last_term_area = term_area;
        self.last_pad = layout.pad;
        self.last_cell_w = layout.cell_w.max(1.0);
        self.last_cell_h = layout.cell_h.max(1.0);
        self.sync_display_output_size();
        let active_geom = self.resize_panes(&pane_rects, &layout);
        if let Some((rect, cols, rows)) = active_geom {
            self.last_cols = cols;
            self.last_rows = rows;
            if let Some(tab) = self.tabs.get(self.active) {
                let (cx, cy) = tab.terminal.cursor_position();
                let cursor_visual = self
                    .ui
                    .row_maps
                    .get(cy)
                    .map(|map| map.logical_to_visual(cx))
                    .unwrap_or(cx);
                let pad = layout.pad;
                let x = rect.x + pad + cursor_visual as f32 * layout.cell_w;
                let y = rect.y + pad + cy as f32 * layout.cell_h;
                #[allow(deprecated)]
                window.set_ime_cursor_area(
                    Position::Physical(PhysicalPosition::new(x.round() as i32, y.round() as i32)),
                    Size::Physical(PhysicalSize::new(
                        layout.cell_w.round().max(1.0) as u32,
                        layout.cell_h.round().max(1.0) as u32,
                    )),
                );
            }
        }
        let corner_radius = layout.corner_radius;
        let new_cell_px = (
            layout.cell_w.round().max(1.0) as u32,
            layout.cell_h.round().max(1.0) as u32,
        );
        self.last_cell_px = new_cell_px;

        let blink_on = self.blink_on(now);
        self.last_drawn_blink_phase = blink_on;

        self.scene.clear();
        let groups = self.group_ids();
        let rep_indices: Vec<usize> = (0..groups.len())
            .filter_map(|group_pos| self.group_rep_index(&groups, group_pos))
            .collect();
        let active_entry = self
            .active_group()
            .and_then(|group| groups.iter().position(|g| *g == group))
            .unwrap_or(0);
        self.ui.maximized = self
            .window
            .as_ref()
            .is_some_and(|window| window.is_maximized());
        let rep_titles: Vec<String> = rep_indices
            .iter()
            .filter_map(|&index| self.tabs.get(index).map(tab_display_title))
            .collect();
        let tabs_info: Vec<TabInfo> = rep_indices
            .iter()
            .zip(rep_titles.iter())
            .filter_map(|(&index, title)| {
                let tab = self.tabs.get(index)?;
                Some(build_tab_info(title.as_str(), tab, &self.tabs))
            })
            .collect();
        let theme_ref = resolve_theme(
            &self.presets,
            &self.config.theme,
            &self.config.mode,
            self.system_light,
        );
        let Some(theme_ref) = theme_ref else {
            return;
        };
        let search_overlay = if self.search_open {
            Some(SearchOverlay {
                query: self.search_query.clone(),
                case_sensitive: self.search_case,
                regex: self.search_regex,
                whole_word: self.search_whole_word,
                count: self.search_matches.len(),
                current: self.search_current,
            })
        } else {
            None
        };
        let palette_overlay = if self.palette_open {
            Some(PaletteOverlay {
                query: self.palette_query.clone(),
                items: self
                    .palette_filtered
                    .iter()
                    .map(|cmd| PaletteOverlayItem {
                        label: cmd.label.to_string(),
                        group_label: if self.palette_rename {
                            String::new()
                        } else {
                            i18n::palette_group_label(self.lang, cmd.group)
                                .unwrap_or(cmd.group)
                                .to_string()
                        },
                    })
                    .collect(),
                selected: self.palette_selected,
                rename: self.palette_rename,
            })
        } else {
            None
        };
        let active_selection = self.tabs.get(self.active).and_then(|tab| {
            let selection = tab.selection?;
            let visible = view_selection(&tab.terminal, Some(selection))?;
            let (start_visible, end_visible) =
                selection_handle_visibility(&tab.terminal, selection);
            Some(SelectionOverlay {
                selection: visible,
                start_visible,
                end_visible,
            })
        });
        let broadcast_ids: HashSet<usize> = if matches!(self.broadcast, BroadcastMode::Off) {
            HashSet::new()
        } else {
            let table: Vec<(usize, usize, bool, bool)> = self
                .tabs
                .iter()
                .map(|tab| (tab.id, tab.group, tab.pty.is_some(), tab.read_only))
                .collect();
            broadcast_target_indices(&table, self.active, &self.broadcast)
                .into_iter()
                .filter_map(|index| self.tabs.get(index).map(|tab| tab.id))
                .collect()
        };
        let zoomed = self
            .active_group()
            .is_some_and(|group| self.zoomed_groups.contains(&group));
        let hints_overlay = if self.hints_open {
            Some(HintsOverlay {
                badges: self
                    .hint_matches
                    .iter()
                    .map(|hint| HintBadge {
                        label: hint.label.clone(),
                        row: hint.start_row,
                        col: hint.start_col,
                    })
                    .collect(),
                filter: self.hint_filter.clone(),
                picked: self.hint_picked,
            })
        } else {
            None
        };
        let list_overlay = self.list_mode.map(|mode| {
            let msg = messages(self.lang);
            let (title, placeholder) = match mode {
                ListMode::Snippets => (msg.list_snippets_title, msg.list_snippets_placeholder),
                ListMode::Unicode => (msg.list_unicode_title, msg.list_unicode_placeholder),
            };
            ListOverlay {
                title: title.to_string(),
                query: self.list_query.clone(),
                placeholder: placeholder.to_string(),
                items: self
                    .list_entries
                    .iter()
                    .map(|entry| ListOverlayItem {
                        label: entry.label.clone(),
                        sub: entry.sub.clone(),
                    })
                    .collect(),
                selected: self.list_selected,
            }
        });
        let hosts_overlay = if self.ui.hosts_open {
            let msg = messages(self.lang);
            let rows = self
                .hosts_entries
                .iter()
                .enumerate()
                .map(|(index, entry)| {
                    let mut badges = Vec::new();
                    if entry.config() {
                        badges.push(msg.hosts_badge_config.to_string());
                    } else if entry.tab == HostsTab::Rdp {
                        badges.push(msg.hosts_badge_rdp.to_string());
                    } else {
                        if entry.sftp {
                            badges.push(msg.hosts_badge_sftp.to_string());
                        }
                        if entry.use_mosh {
                            badges.push(msg.hosts_badge_mosh.to_string());
                        }
                    }
                    HostRowView {
                        name: entry.name.clone(),
                        sub: entry.sub.clone(),
                        detail: entry.detail.clone(),
                        badges,
                        config: entry.config(),
                        confirm_delete: self.ui.hosts_delete_confirm == Some(index),
                    }
                })
                .collect();
            let editor = self.hosts_editor.as_ref().map(|ed| {
                let field_label = |field| match field {
                    HostFormField::Name => msg.hosts_form_name,
                    HostFormField::Hostname => msg.hosts_form_hostname,
                    HostFormField::User => msg.hosts_form_user,
                    HostFormField::Port => msg.hosts_form_port,
                    HostFormField::Identity => msg.hosts_form_identity,
                    HostFormField::RemoteCommand => msg.hosts_form_remote_command,
                    HostFormField::Domain => msg.hosts_form_domain,
                    HostFormField::Width => msg.hosts_form_width,
                    HostFormField::Height => msg.hosts_form_height,
                    HostFormField::SshHost => msg.hosts_form_ssh_host,
                    HostFormField::SshLocalPort => msg.hosts_form_ssh_local_port,
                    HostFormField::SshRemoteHost => msg.hosts_form_ssh_remote_host,
                    HostFormField::Sftp => msg.hosts_form_sftp,
                    HostFormField::Mosh => msg.hosts_form_mosh,
                    HostFormField::Clipboard => msg.hosts_form_clipboard,
                    HostFormField::DynamicResize => msg.hosts_form_dynamic_resize,
                };
                let placeholder = |field| match field {
                    HostFormField::Name => "my-server",
                    HostFormField::Hostname => "example.com",
                    HostFormField::User => "root",
                    HostFormField::Port if ed.tab == HostsTab::Rdp => "3389",
                    HostFormField::Port => "22",
                    HostFormField::Identity => "~/.ssh/id_ed25519",
                    HostFormField::RemoteCommand => "tmux attach",
                    HostFormField::Domain => "EXAMPLE",
                    HostFormField::Width => "1280",
                    HostFormField::Height => "800",
                    HostFormField::SshHost => "user@jump.example",
                    HostFormField::SshLocalPort => "3389",
                    HostFormField::SshRemoteHost => "127.0.0.1",
                    _ => "",
                };
                HostEditorOverlay {
                    title: if ed.tab == HostsTab::Ssh {
                        msg.hosts_form_ssh_title.to_string()
                    } else {
                        msg.hosts_form_rdp_title.to_string()
                    },
                    fields: ed
                        .fields()
                        .iter()
                        .copied()
                        .map(|field| HostFieldView {
                            field,
                            label: field_label(field).to_string(),
                            value: ed.value(field).to_string(),
                            placeholder: placeholder(field).to_string(),
                        })
                        .collect(),
                    toggles: ed
                        .toggles()
                        .iter()
                        .copied()
                        .map(|field| HostToggleView {
                            field,
                            label: field_label(field).to_string(),
                            checked: ed.toggle_value(field),
                        })
                        .collect(),
                    focus: ed.focus,
                    error: ed.error.clone(),
                    editing: ed.editing.is_some(),
                    note: msg.hosts_form_required_note.to_string(),
                }
            });
            Some(HostsOverlay {
                tab: self.ui.hosts_tab,
                query: self.hosts_query.clone(),
                search_focus: self.ui.hosts_search_focus,
                rows,
                notice: self.ui.hosts_notice.clone(),
                editor,
            })
        } else {
            None
        };
        let selection_extras = &self.selection_extras;
        let zmodem_confirm = self
            .pending_zmodem
            .as_ref()
            .map(|pending| ZmodemConfirmOverlay {
                kind: pending.kind,
                destination: pending.destination.as_str(),
            });
        let rdp_tofu = self.pending_rdp_tofu().map(|challenge| {
            let expected = match &challenge.decision {
                darky_rdp::tofu::TofuDecision::Mismatch { expected, .. } => {
                    Some(expected.as_str().to_string())
                }
                _ => None,
            };
            TofuConfirmOverlay {
                host: challenge.host.clone(),
                port: challenge.port,
                expected,
                fingerprint: challenge.fingerprint.as_str().to_string(),
            }
        });
        let rdp_credential = self.rdp_credential.as_ref().map(|prompt| CredentialOverlay {
            host: prompt.host.effective_hostname().to_string(),
            port: prompt.host.effective_port(),
            username: prompt.username.clone(),
            domain: prompt.domain.clone(),
            password_len: prompt.password.len(),
            focus: prompt.focus,
        });
        let dock_active = if self.ui.settings_open {
            DockDestination::Settings
        } else if self.ui.hosts_open {
            DockDestination::Hosts
        } else if self.display_active() {
            DockDestination::Display
        } else {
            DockDestination::Terminal
        };
        let overlays = FrameOverlays {
            search: search_overlay,
            palette: palette_overlay,
            paste_confirm: self.pending_paste.is_some(),
            clipboard_read_confirm: self.pending_clipboard_read.is_some(),
            zmodem_confirm,
            rdp_tofu,
            rdp_credential,
            search_matches: &self.search_matches,
            search_current: if self.search_matches.is_empty() {
                None
            } else {
                Some(self.search_current)
            },
            split_handles: &self.last_handles,
            selection: active_selection,
            selection_extras,
            hints: hints_overlay,
            list: list_overlay,
            hosts: hosts_overlay,
            broadcast: !matches!(self.broadcast, BroadcastMode::Off),
            zoomed,
            dock_active,
        };
        let active_display_source_id = self.tabs.get(self.active).and_then(|tab| match tab.kind {
            TabKind::LocalDisplay => Some(0),
            TabKind::RdpSession if tab.rdp.connected && tab.rdp.session.is_some() => {
                Some(tab.id as u64)
            }
            _ => None,
        });
        let display_frame = self
            .active_display_frame()
            .filter(|_| active_display_source_id.is_some());
        let panes: Vec<PaneView> = self
            .last_panes
            .iter()
            .filter_map(|&(tab_id, rect)| {
                let index = self.tabs.iter().position(|tab| tab.id == tab_id)?;
                let tab = &self.tabs[index];
                Some(PaneView {
                    tab_id,
                    term: &tab.terminal,
                    rect,
                    selection: view_selection(&tab.terminal, tab.selection),
                    focused: index == self.active,
                    broadcast: broadcast_ids.contains(&tab_id),
                    flow_paused: tab.flow_paused,
                    kind: tab.kind,
                    display: if tab.kind.is_display() {
                        let active_frame = (index == self.active)
                            .then_some(display_frame.as_deref())
                            .flatten();
                        let running = if tab.kind.is_rdp() {
                            tab.rdp.connected && active_frame.is_some()
                        } else {
                            active_frame.is_some()
                        };
                        Some(DisplayPaneView {
                            viewport: tab.display.viewport,
                            trackpad: tab.display.trackpad,
                            bar_collapsed: tab.display.bar_collapsed,
                            running,
                            frame_width: active_frame.map(|f| f.width).unwrap_or(0),
                            frame_height: active_frame.map(|f| f.height).unwrap_or(0),
                            rdp: tab.kind.is_rdp(),
                            rdp_status: tab.rdp.status.as_str(),
                            rdp_error: tab.rdp.error.as_str(),
                        })
                    } else {
                        None
                    },
                })
            })
            .collect();
        {
            let builder = FrameBuilder::new(
                self.renderer.as_mut().unwrap(),
                &mut self.scene,
                &mut self.measure,
                layout,
                self.lang,
                &self.config,
                &self.presets,
                theme_ref,
                &mut self.ui,
                &self.keybar,
                &tabs_info,
                active_entry,
                &panes,
                blink_on,
                overlays,
            );
            builder.build();
        }

        let drew_display = self
            .scene
            .images
            .iter()
            .any(|img| img.image_id == DISPLAY_IMAGE_ID);
        let mut images: Vec<(u64, &Image)> =
            self.logos.iter().map(|img| (img.id as u64, img)).collect();
        for &(tab_id, _) in &self.last_panes {
            if let Some(tab) = self.tabs.iter().find(|tab| tab.id == tab_id) {
                for (id, img) in &tab.terminal.graphics.images {
                    let key = ((tab_id as u64) << 32) | (*id as u64);
                    images.push((key, img));
                }
            }
        }
        let bg = theme_rgb(&theme_ref.background);
        let background = [
            bg[0] as f32 / 255.0,
            bg[1] as f32 / 255.0,
            bg[2] as f32 / 255.0,
        ];
        let opacity = self.config.opacity;
        self.ui.transparent = self.gpu.as_ref().is_some_and(|g| g.transparent);

        let gpu = self.gpu.as_mut().unwrap();
        let renderer = self.renderer.as_mut().unwrap();
        if let Some(bg) = self.background.as_mut() {
            if renderer.background_generation() != Some(bg.generation) {
                if let Some(pixels) = bg.pixels.take() {
                    let uploaded = renderer.upload_background(
                        &gpu.device,
                        &gpu.queue,
                        bg.generation,
                        bg.width,
                        bg.height,
                        &pixels,
                    );
                    if !uploaded {
                        eprintln!(
                            "darky: background image: texture upload failed ({}x{})",
                            bg.width, bg.height
                        );
                        renderer.clear_background();
                        self.background = None;
                    }
                }
            }
        } else if renderer.background_generation().is_some() {
            renderer.clear_background();
        }
        if let (Some(frame), Some(source_id)) =
            (display_frame.as_deref(), active_display_source_id)
        {
            renderer.update_display_surface(&gpu.device, &gpu.queue, source_id, frame);
        } else if renderer.has_display_surface() {
            renderer.clear_display_surface();
        }
        let frame = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                let (cfg, transparent) = configure_surface(
                    &gpu.surface,
                    &gpu.adapter,
                    &gpu.device,
                    gpu.config.width.max(1),
                    gpu.config.height.max(1),
                );
                gpu.config = cfg;
                gpu.transparent = transparent;
                window.request_redraw();
                return;
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return,
            wgpu::CurrentSurfaceTexture::Validation => {
                eprintln!("darky: surface texture validation error");
                return;
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        window.pre_present_notify();
        renderer.draw(
            &gpu.device,
            &gpu.queue,
            &view,
            gpu.config.width,
            gpu.config.height,
            &self.scene,
            &images,
            background,
            opacity,
            corner_radius,
            gpu.transparent,
            self.config.background_blur,
        );
        gpu.queue.present(frame);
        if drew_display {
            self.mark_active_display_presented();
        }
    }
}

/// Build the tab-strip view model for a representative pane, aggregating
/// alert badges across every split pane in the same tab group.
pub(crate) fn build_tab_info<'a>(title: &'a str, tab: &'a Tab, tabs: &[Tab]) -> TabInfo<'a> {
    let group_panes = tabs.iter().filter(|other| other.group == tab.group);
    let mut has_bell_badge = false;
    let mut has_unread_activity = false;
    let mut silence_alert = false;
    for other in group_panes {
        has_bell_badge |= other.has_bell_badge;
        has_unread_activity |= other.has_unread_activity;
        silence_alert |= other.monitor_silence_secs.is_some() && other.silence_notified;
    }
    TabInfo {
        title,
        cwd: tab.cwd.as_str(),
        tab_color: tab.tab_color,
        read_only: tab.read_only,
        has_bell_badge,
        has_unread_activity,
        silence_alert,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_pane_bell_badge_aggregates_to_representative_tab() {
        let representative = crate::test_tab(1, 7);
        let mut other_pane = crate::test_tab(2, 7);
        other_pane.has_bell_badge = true;
        other_pane.has_unread_activity = true;
        other_pane.monitor_silence_secs = Some(60);
        other_pane.silence_notified = true;
        let tabs = vec![representative, other_pane];

        let info = build_tab_info("tab", &tabs[0], &tabs);
        assert!(info.has_bell_badge);
        assert!(info.has_unread_activity);
        assert!(info.silence_alert);
    }
}
