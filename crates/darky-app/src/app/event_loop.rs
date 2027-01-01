use crate::*;

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &dyn ActiveEventLoop) {
        #[cfg(target_os = "android")]
        {
            self.suspended_background = false;
            if crate::android::take_exit_requested() {
                self.flush_save();
                self.save_session();
                crate::display::stop();
                for tab in &mut self.tabs {
                    crate::app::rdp::close_rdp_tab_state(&mut tab.rdp);
                }
                self.pty.close_all();
                crate::android::stop_session_service();
                event_loop.exit();
                return;
            }
            crate::android::start_session_service();
            self.ensure_initial_tab();
        }
        #[cfg(not(target_os = "android"))]
        let _ = event_loop;
    }

    fn suspended(&mut self, _event_loop: &dyn ActiveEventLoop) {
        #[cfg(target_os = "android")]
        {
            self.suspended_background = true;
            self.focused = false;
            self.sync_rdp_clipboard_foreground();
            self.cancel_touch_gesture();
            self.ui.preedit.clear();
            self.ui.mobile_keyboard = false;
            crate::android::hide_soft_keyboard();
            if let Some(window) = &self.window {
                let _ = window.request_ime_update(winit::window::ImeRequest::Disable);
            }
            self.flush_save();
            self.save_session();
        }
    }

    fn destroy_surfaces(&mut self, _event_loop: &dyn ActiveEventLoop) {
        #[cfg(target_os = "android")]
        {
            self.teardown_surfaces();
            self.flush_save();
            self.save_session();
        }
    }

    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        let mut attributes = WindowAttributes::default()
            .with_title("Darky")
            .with_surface_size(LogicalSize::new(980.0, 620.0))
            .with_min_surface_size(LogicalSize::new(640.0, 400.0))
            .with_decorations(false)
            .with_resizable(true)
            .with_transparent(!cfg!(target_os = "android"));
        if cfg!(not(target_os = "android")) {
            if let Some(icon) = window_icon() {
                attributes = attributes.with_window_icon(Some(icon));
            }
        }
        let window = match event_loop.create_window(attributes) {
            Ok(window) => window,
            Err(err) => {
                eprintln!("darky: could not create window: {err}");
                return;
            }
        };
        let window: Arc<dyn Window> = Arc::from(window);
        let window_id = window.id();
        let font_wake_proxy = self.proxy.clone();
        let create_gpu = |backends: Option<wgpu::Backends>| -> Result<(Gpu, Renderer), String> {
            let display_handle = event_loop.owned_display_handle();
            let mut instance_descriptor =
                wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display_handle));
            if let Some(backends) = backends {
                instance_descriptor.backends = backends;
            }
            let instance = wgpu::Instance::new(instance_descriptor);
            let surface = instance
                .create_surface(Arc::clone(&window))
                .map_err(|err| format!("could not create surface: {err}"))?;
            let adapter =
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: Some(&surface),
                    force_fallback_adapter: false,
                    apply_limit_buckets: false,
                }))
                .map_err(|err| format!("no compatible GPU adapter: {err}"))?;
            // Android phones and GLES drivers commonly expose an adapter whose
            // compute/storage limits are below wgpu's full desktop defaults; the
            // renderer only needs uniform buffers and 2D textures.
            #[cfg(target_os = "android")]
            let required_limits = wgpu::Limits::downlevel_webgl2_defaults()
                .using_resolution(adapter.limits())
                .using_alignment(adapter.limits())
                .or_worse_values_from(&adapter.limits());
            #[cfg(not(target_os = "android"))]
            let required_limits = wgpu::Limits::default();
            let (device, queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                    label: Some("darky device"),
                    required_features: wgpu::Features::empty(),
                    required_limits,
                    ..Default::default()
                }))
                .map_err(|err| format!("could not create GPU device: {err}"))?;
            let size = window.surface_size();
            let (config, transparent) = configure_surface(
                &surface,
                &adapter,
                &device,
                size.width.max(1),
                size.height.max(1),
            );
            let wake_proxy = font_wake_proxy.clone();
            let renderer = Renderer::new_with_font_wake(
                &device,
                &queue,
                config.format,
                Some(Box::new(move || wake_proxy.wake_up())),
            );
            Ok((
                Gpu {
                    _instance: instance,
                    surface,
                    adapter,
                    device,
                    queue,
                    config,
                    transparent,
                },
                renderer,
            ))
        };
        // Prefer Vulkan on Android (lower-overhead presentation) and rebuild the
        // whole instance/surface/device chain with GLES if Vulkan is absent or
        // fails. Each failed attempt drops its Vulkan surface before EGL touches
        // the native window, avoiding the "already connected" conflict.
        #[cfg(target_os = "android")]
        let attempts: Vec<Option<wgpu::Backends>> =
            vec![Some(wgpu::Backends::VULKAN), Some(wgpu::Backends::GL)];
        #[cfg(not(target_os = "android"))]
        let attempts: Vec<Option<wgpu::Backends>> = vec![None];
        let mut created: Option<(Gpu, Renderer)> = None;
        for backends in attempts {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| create_gpu(backends))) {
                Ok(Ok(pair)) => {
                    #[cfg(target_os = "android")]
                    log::info!("GPU backend initialized (requested={backends:?})");
                    created = Some(pair);
                    break;
                }
                Ok(Err(err)) => {
                    #[cfg(target_os = "android")]
                    log::warn!("GPU init failed (backends={backends:?}): {err}");
                    #[cfg(not(target_os = "android"))]
                    eprintln!("darky: GPU init failed (backends={backends:?}): {err}");
                }
                Err(_) => {
                    #[cfg(target_os = "android")]
                    log::warn!("GPU init panicked (backends={backends:?})");
                    #[cfg(not(target_os = "android"))]
                    eprintln!("darky: GPU init panicked (backends={backends:?})");
                }
            }
        }
        let Some((gpu, mut renderer)) = created else {
            eprintln!("darky: no usable GPU backend");
            return;
        };
        renderer.mono_family = effective_mono(&self.config);

        self.window_id = Some(window_id);
        self.window = Some(window);
        self.renderer = Some(renderer);
        // The fresh renderer has no GPU textures yet; reload the configured
        // background into it on the apply_config below.
        self.background = None;
        self.background_path.clear();
        self.gpu = Some(gpu);

        // Ask the platform IME to deliver composed text (Persian, CJK, dead keys).
        // Android starts with the soft keyboard hidden and shows it on tap.
        #[cfg(not(target_os = "android"))]
        {
            #[allow(deprecated)]
            if let Some(window) = &self.window {
                window.set_ime_allowed(true);
            }
        }

        self.apply_config();
        #[cfg(target_os = "android")]
        {
            crate::android::ensure_storage_access();
            self.sync_android_storage_startup();
        }
        // Size the first terminal to the real surface before spawning a shell
        // so the child never sees a startup SIGWINCH/clear-prompt race.
        if let Some(window) = self.window.as_ref() {
            let size = window.surface_size();
            if size.width > 0 && size.height > 0 {
                let scale = window.scale_factor() as f32;
                let rtl = i18n::is_rtl(self.lang);
                let insets = self.surface_insets(size.width, size.height);
                let keybar_rows = self.effective_keybar_rows();
                let layout = {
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
                let cell_w = layout.cell_w.max(1.0);
                let cell_h = layout.cell_h.max(1.0);
                let pad = layout.pad;
                let term = layout.term;
                self.last_cols = (((term.w - 2.0 * pad).max(cell_w)) / cell_w)
                    .floor()
                    .max(1.0) as usize;
                self.last_rows = (((term.h - 2.0 * pad).max(cell_h)) / cell_h)
                    .floor()
                    .max(1.0) as usize;
                self.last_cell_px = (
                    layout.cell_w.round().max(1.0) as u32,
                    layout.cell_h.round().max(1.0) as u32,
                );
                self.last_pad = layout.pad;
                self.last_cell_w = cell_w;
                self.last_cell_h = cell_h;
            }
        }
        self.ensure_initial_tab();
        #[cfg(not(target_os = "android"))]
        {
            self.next_cwd_poll = Instant::now() + Duration::from_millis(450);
        }
        self.request_redraw();
    }

    fn proxy_wake_up(&mut self, event_loop: &dyn ActiveEventLoop) {
        #[cfg(target_os = "android")]
        {
            if crate::android::take_exit_requested() {
                self.flush_save();
                self.save_session();
                crate::display::stop();
                for tab in &mut self.tabs {
                    crate::app::rdp::close_rdp_tab_state(&mut tab.rdp);
                }
                self.pty.close_all();
                crate::android::stop_session_service();
                event_loop.exit();
                return;
            }
            if crate::android::take_storage_state_changed() {
                self.handle_android_storage_state_changed();
            }
            if !self.background_suspended() {
                self.ensure_initial_tab();
            }
            for event in crate::android::take_ime_events() {
                match event {
                    crate::android::ImeEvent::Commit(text) => {
                        self.ui.preedit.clear();
                        self.handle_ime_commit(&text);
                        if !self.background_suspended() {
                            self.request_redraw();
                        }
                    }
                    crate::android::ImeEvent::Preedit(text) => {
                        self.handle_ime_preedit(&text);
                    }
                    crate::android::ImeEvent::Delete { before, after } => {
                        self.handle_ime_delete(before, after);
                    }
                    crate::android::ImeEvent::Key {
                        key_code,
                        meta_state,
                    } => {
                        self.handle_ime_key(key_code, meta_state);
                    }
                    crate::android::ImeEvent::Action(action_id) => {
                        self.handle_ime_action(action_id);
                    }
                }
            }
            crate::android::handle_network_change();
            self.refresh_lang_from_system();
            if crate::android::take_settings_reload() {
                log::info!("processing settings reload from helper");
                let msg = messages(self.lang);
                if self.reload_config_from_disk() {
                    log::info!("settings reload applied");
                    self.show_toast(msg.settings_reloaded, false);
                } else {
                    log::warn!("settings reload failed: config not found");
                    self.show_toast(msg.settings_not_found, true);
                }
            }
        }
        self.drain_rc_requests(event_loop);
        if self.drain_rdp_events() {
            self.request_redraw();
        }
        self.poll_zmodem_pick();
        self.drain_pty_events();
        #[cfg(target_os = "android")]
        for id in crate::android::take_notification_clicks() {
            self.notification_clicked(&id);
        }
        self.poll_starship_install();
        self.poll_shell_install();
        #[cfg(target_os = "android")]
        {
            self.poll_android_shared_files();
            self.poll_android_rootfs_task();
            if self
                .renderer
                .as_mut()
                .is_some_and(|renderer| renderer.poll_system_fonts())
            {
                self.measure = MeasureCache::default();
                if !self.background_suspended() {
                    self.request_redraw();
                }
            }
        }
        if !self.background_suspended() {
            self.request_redraw();
        }
        if self.window.is_some()
            && self.config.close_on_exit
            && self.tabs.is_empty()
            && !self.initial_tab_deferred()
        {
            self.exit_after_last_tab(event_loop);
        }
    }

    fn window_event(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if self.window_id != Some(window_id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                self.flush_save();
                self.save_session();
                #[cfg(target_os = "android")]
                crate::android::move_task_to_back();
                #[cfg(not(target_os = "android"))]
                event_loop.exit();
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::SurfaceResized(_) => {
                #[cfg(target_os = "android")]
                self.refresh_system_light_from_system();
                self.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                #[cfg(target_os = "android")]
                self.refresh_system_light_from_system();
                self.request_redraw();
            }
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                self.sync_display_foreground();
                if focused {
                    #[cfg(target_os = "android")]
                    self.refresh_system_light_from_system();
                    if self.poll_cwds() {
                        self.request_redraw();
                    }
                    let report = self
                        .tabs
                        .get(self.active)
                        .is_some_and(|tab| tab.terminal.focus_reporting);
                    if report {
                        self.send_active(b"\x1b[I");
                    }
                } else if self
                    .tabs
                    .get(self.active)
                    .is_some_and(|tab| tab.terminal.focus_reporting)
                {
                    self.send_active(b"\x1b[O");
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                self.sync_display_modifiers();
                if let Some((x, y)) = self.ui.hover {
                    self.handle_pointer_moved(x, y);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => self.handle_key(event, event_loop),
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.ui.preedit.clear();
                self.handle_ime_commit(&text);
                self.request_redraw();
            }
            WindowEvent::Ime(Ime::Preedit(text, _)) => {
                if self.ui.preedit != text {
                    self.ui.preedit = text;
                    self.request_redraw();
                }
            }
            WindowEvent::Ime(Ime::Disabled) => {
                if self.ui.mobile_keyboard {
                    self.ui.mobile_keyboard = false;
                    self.request_redraw();
                }
            }
            WindowEvent::Ime(_) => {}
            WindowEvent::PointerMoved {
                position, source, ..
            } => match source {
                PointerSource::Touch { finger_id, .. } => {
                    if self.touch.is_some() {
                        self.handle_touch_moved(finger_id, position.x as f32, position.y as f32);
                    } else {
                        self.handle_pointer_moved_with_hover(
                            position.x as f32,
                            position.y as f32,
                            false,
                        );
                    }
                }
                #[cfg(target_os = "android")]
                PointerSource::Unknown => {
                    if self.touch.is_some() {
                        self.handle_touch_moved(
                            FingerId::from_raw(0),
                            position.x as f32,
                            position.y as f32,
                        );
                    } else {
                        self.handle_pointer_moved_with_hover(
                            position.x as f32,
                            position.y as f32,
                            false,
                        );
                    }
                }
                _ => self.handle_pointer_moved(position.x as f32, position.y as f32),
            },
            WindowEvent::PointerEntered { position, kind, .. } => {
                let touch = matches!(kind, winit::event::PointerKind::Touch(_))
                    || (cfg!(target_os = "android")
                        && matches!(kind, winit::event::PointerKind::Unknown));
                if !touch {
                    self.handle_pointer_moved(position.x as f32, position.y as f32);
                }
            }
            WindowEvent::PointerLeft { kind, .. } => {
                let is_touch = matches!(kind, winit::event::PointerKind::Touch(_))
                    || (cfg!(target_os = "android")
                        && matches!(kind, winit::event::PointerKind::Unknown));
                if is_touch {
                    if let Some(touch) = self.touch.take() {
                        if touch.mouse_sent {
                            if let Some((col, row)) =
                                self.mouse_report_point(touch.last.0, touch.last.1, true)
                            {
                                self.send_mouse_report(0, MouseReport::Release, col, row);
                            }
                            self.mouse_button_down = None;
                        }
                    }
                    self.touches.clear();
                    self.pinch = None;
                    self.keybar_repeat = None;
                }
                self.display_buttons_down = 0;
                if self.ui.hover.take().is_some() {
                    self.request_redraw();
                }
                self.selection_drag = false;
                self.selection_drag_keep = false;
                self.selection_handle_drag = None;
                if self.ui.drag_slider.take().is_some() {
                    self.request_redraw();
                }
            }
            WindowEvent::PointerButton {
                state,
                position,
                button,
                ..
            } => self.handle_pointer_button(state, position, button, event_loop),
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = self.ui.hover.unwrap_or((0.0, 0.0));
                self.handle_wheel(delta, x, y);
            }
            WindowEvent::DragEntered { id, .. } => {
                self.drop_state.enter();
                let Ok(transfer) = event_loop.data_transfer(id) else {
                    return;
                };
                let wanted = if transfer.has_type(&TypeHint::UriList) {
                    Some(TypeHint::UriList)
                } else if transfer.has_type(&TypeHint::Plaintext) {
                    Some(TypeHint::Plaintext)
                } else {
                    None
                };
                if let Some(type_) = wanted {
                    let _ = event_loop.set_valid_dnd_actions(id, &[DndAction::Copy]);
                    self.dnd_fetch = event_loop.fetch_data_transfer(id, &type_).ok();
                } else {
                    let _ = event_loop.set_valid_dnd_actions(id, &[]);
                    self.dnd_fetch = None;
                }
            }
            WindowEvent::DragDropped { .. } => {
                if let Some(paths) = self.drop_state.drop_pending() {
                    self.drop_paths(paths);
                }
            }
            WindowEvent::DragLeft { .. } => {
                self.dnd_fetch = None;
                self.drop_state.leave();
            }
            WindowEvent::DataTransferReceived { serial, value, .. } => {
                if self.dnd_fetch != Some(serial) {
                    return;
                }
                self.dnd_fetch = None;
                let paths = match value.type_().hint() {
                    Some(TypeHint::UriList) => match value.try_as_uris() {
                        Ok(uris) => uris
                            .iter()
                            .filter_map(|uri| file_uri_to_path(uri))
                            .collect(),
                        Err(_) => Vec::new(),
                    },
                    Some(TypeHint::Plaintext) => match value.try_as_string() {
                        Ok(text) => text
                            .lines()
                            .map(str::trim)
                            .filter(|line| looks_like_drop_path(line))
                            .map(str::to_string)
                            .collect(),
                        Err(_) => Vec::new(),
                    },
                    _ => Vec::new(),
                };
                if let Some(paths) = self.drop_state.data(paths) {
                    self.drop_paths(paths);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &dyn ActiveEventLoop) {
        #[cfg(target_os = "android")]
        if self.suspended_background {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        self.drain_rc_requests(event_loop);
        if self.drain_rdp_events() {
            self.request_redraw();
        }
        self.poll_zmodem_pick();
        self.finish_zmodem_if_done();
        self.poll_starship_install();
        self.poll_shell_install();
        #[cfg(target_os = "android")]
        {
            self.poll_android_shared_files();
            self.poll_android_rootfs_task();
        }
        if let Some(system_light) = self.appearance.poll() {
            self.update_system_light(system_light);
        }
        let now = Instant::now();
        self.flush_pending_resizes(now);
        self.flush_pending_display_output(now);
        let mut wake = now + Duration::from_secs(2);
        if let Some((deadline, ..)) = self.pending_display_output {
            wake = wake.min(deadline);
        }
        let mut animation_changed = false;
        for tab in &mut self.tabs {
            if let Some((deadline, ..)) = tab.pending_resize {
                wake = wake.min(deadline);
            }
            if tab.terminal.graphics.advance_animations(now) {
                animation_changed = true;
            }
            if let Some(deadline) = tab.terminal.graphics.next_animation_deadline() {
                wake = wake.min(deadline);
            }
        }
        let mut silent: Vec<(usize, String, u64)> = Vec::new();
        for (index, tab) in self.tabs.iter().enumerate() {
            if let Some(secs) = tab.monitor_silence_secs {
                if silence_due(tab.last_output_at, secs, tab.silence_notified, now) {
                    silent.push((index, tab_display_title(tab), secs));
                } else if !tab.silence_notified {
                    let deadline = tab.last_output_at + Duration::from_secs(secs);
                    if deadline > now {
                        wake = wake.min(deadline);
                    }
                }
            }
        }
        for (index, title, secs) in silent {
            if let Some(tab) = self.tabs.get_mut(index) {
                tab.silence_notified = true;
            }
            let (alert_title, body) = silence_notification_messages(self.lang, &title, secs);
            self.show_toast(alert_title.clone(), false);
            self.post_tab_alert(&alert_title, &body);
            self.request_redraw();
        }
        if animation_changed {
            self.request_redraw();
        }

        if let Some(touch) = &self.touch {
            if !touch.panel && !touch.moved && !touch.long_press {
                let deadline = touch.started + TOUCH_LONG_PRESS;
                if now >= deadline {
                    self.trigger_touch_long_press();
                } else {
                    wake = wake.min(deadline);
                }
            }
        }

        if let Some((key, next)) = self.keybar_repeat {
            if self.touch.as_ref().is_some_and(|touch| touch.keybar) {
                if now >= next {
                    self.repeat_mobile_key(key);
                    self.keybar_repeat = Some((key, now + KEYBAR_REPEAT_INTERVAL));
                    wake = wake.min(now + KEYBAR_REPEAT_INTERVAL);
                } else {
                    wake = wake.min(next);
                }
            } else {
                self.keybar_repeat = None;
            }
        }

        if let Some(pending) = &self.ui.pending_commit {
            if now >= pending.expires {
                self.ui.pending_commit = None;
                self.request_redraw();
            } else {
                wake = wake.min(pending.expires);
            }
        }

        if let Some(until) = self.toast_until {
            if now >= until {
                self.toast_until = None;
                self.ui.toast = None;
                self.request_redraw();
            } else {
                wake = wake.min(until);
            }
        }

        #[cfg(not(target_os = "android"))]
        {
            if !self.tabs.is_empty() && now >= self.next_cwd_poll {
                if self.poll_cwds() {
                    self.request_redraw();
                }
                self.next_cwd_poll = now + Duration::from_millis(450);
            }
            if !self.tabs.is_empty() {
                wake = wake.min(self.next_cwd_poll);
            }
        }
        #[cfg(target_os = "android")]
        {
            // OSC 7 updates are drained with PTY output in drain_pty_events;
            // Android never needs a periodic /proc cwd timer.
            if self.poll_cwds() {
                self.request_redraw();
            }
        }

        if let Some(deadline) = self.save_deadline {
            if now >= deadline {
                self.flush_save();
            } else {
                wake = wake.min(deadline);
            }
        }
        if let Some(deadline) = self.session_save_deadline {
            if now >= deadline {
                self.flush_session_save();
            } else {
                wake = wake.min(deadline);
            }
        }

        #[cfg(not(target_os = "android"))]
        {
            if self.save_deadline.is_none() && now >= self.next_config_poll && self.poll_config(now)
            {
                self.request_redraw();
            }
            wake = wake.min(self.next_config_poll);
        }

        if let Some(started) = self.sync_started {
            let deadline = started + SYNC_OUTPUT_TIMEOUT;
            if now >= deadline {
                self.sync_started = None;
                self.request_redraw();
            } else {
                wake = wake.min(deadline);
            }
        }

        if self.config.cursor_blink && !self.tabs.is_empty() {
            let phase = self.blink_on(now);
            if phase != self.last_drawn_blink_phase {
                self.request_redraw();
            }
            let term_blink = self
                .tabs
                .get(self.active)
                .map(|tab| tab.terminal.cursor_blink)
                .unwrap_or(true);
            if term_blink {
                let elapsed = now.saturating_duration_since(self.last_input).as_millis() as u64;
                let next_ms = (elapsed / 530 + 1) * 530;
                wake = wake.min(self.last_input + Duration::from_millis(next_ms));
            }
        }

        event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
        if self.window.is_some()
            && self.config.close_on_exit
            && self.tabs.is_empty()
            && !self.initial_tab_deferred()
        {
            self.exit_after_last_tab(event_loop);
        }
    }
}
