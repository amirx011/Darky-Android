    use super::*;

    fn keybar_touch(finger: FingerId) -> TouchGesture {
        TouchGesture {
            finger,
            start: (80.0, 700.0),
            last: (80.0, 700.0),
            started: Instant::now(),
            moved: false,
            long_press: false,
            mode: TouchMode::Tap,
            cell: None,
            anchor: None,
            initial_selection: None,
            mouse_passthrough: false,
            mouse_sent: false,
            panel: false,
            dropdown: false,
            keybar: true,
            keybar_swiped: false,
            scroll_accum: 0.0,
        }
    }

    #[test]
    fn keybar_multi_touch_pinch_is_ignored_and_font_size_stays() {
        let mut app = App::new_for_test();
        let initial_font = app.config.font_size;
        let primary = FingerId::from_raw(1);
        let second = FingerId::from_raw(2);

        app.touch = Some(keybar_touch(primary));
        app.touch_contact_press(primary, 80.0, 700.0);
        // Second finger touchdown while the primary gesture is on the keybar.
        app.touch_contact_press(second, 220.0, 560.0);

        assert!(
            !app.touch_allows_pinch(app.touch.as_ref().expect("primary touch")),
            "keybar gestures must not start pinch zoom"
        );
        app.update_pinch();
        assert!(app.pinch.is_none());
        assert_eq!(app.config.font_size, initial_font);

        // Even moving both fingers apart must not change the font size.
        app.handle_touch_moved(second, 380.0, 420.0);
        assert!(app.pinch.is_none());
        assert_eq!(app.config.font_size, initial_font);
    }

    #[test]
    fn ime_grace_window_ignores_stale_not_visible_report() {
        let mut app = App::new_for_test();
        app.set_soft_keyboard(true);
        assert!(app.ui.mobile_keyboard);
        let deadline = app
            .ui
            .ime_request_grace_until
            .expect("set_soft_keyboard must arm grace window");

        app.apply_reported_keyboard_visibility(
            false,
            deadline
                .checked_sub(Duration::from_millis(100))
                .expect("grace deadline is in the future"),
        );
        assert!(
            app.ui.mobile_keyboard,
            "stale IME hidden report inside grace window must be ignored"
        );

        app.apply_reported_keyboard_visibility(false, deadline + Duration::from_millis(1));
        assert!(
            !app.ui.mobile_keyboard,
            "IME hidden report after grace window must update state"
        );
    }

    #[test]
    fn overlay_ctrl_v_clears_modifier_and_does_not_insert_v() {
        let mut app = App::new_for_test();
        app.ui.mobile_ctrl = true;
        app.search_open = true;
        app.search_query.clear();
        assert_eq!(app.mobile_key_mods() & KITTY_MOD_CTRL, KITTY_MOD_CTRL);

        app.handle_ime_commit("v");

        assert!(
            !app.ui.mobile_ctrl,
            "Ctrl must be consumed by the paste shortcut"
        );
        assert_eq!(app.mobile_key_mods(), 0);
        assert!(
            app.search_query.is_empty(),
            "Ctrl+V must not append a literal 'v' to the search query"
        );
    }

    struct CapturePty {
        dir: std::path::PathBuf,
        file: std::path::PathBuf,
        _rx: std::sync::mpsc::Receiver<PtyEvent>,
    }

    fn spawn_capture_pty(app: &mut App, tag: &str, count: usize) -> (u32, CapturePty) {
        let dir = std::env::temp_dir().join(format!(
            "darky-ime-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("capture.bin");
        let script = format!(
            "stty raw -echo && printf 'DARKY_PTY_READY\\n' && dd bs=1 count={} of={} 2>/dev/null",
            count,
            file.display()
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let pty_id = app
            .pty
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                Some(vec!["/bin/sh".to_string(), "-c".to_string(), script]),
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn capture shell");
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut ready = false;
        while Instant::now() < deadline && !ready {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(PtyEvent::Data { data }) => {
                    ready = String::from_utf8_lossy(&data).contains("DARKY_PTY_READY");
                }
                Ok(_) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        assert!(ready, "capture shell did not become ready");
        (
            pty_id,
            CapturePty {
                dir,
                file,
                _rx: rx,
            },
        )
    }

    fn wait_for_capture(capture: &CapturePty, expected: &[u8]) {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut captured = Vec::new();
        while Instant::now() < deadline {
            captured = std::fs::read(&capture.file).unwrap_or_default();
            if captured.len() >= expected.len() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(captured, expected);
    }

    fn attach_test_tab(app: &mut App, pty_id: u32) {
        let mut tab = crate::test_tab(1, 1);
        tab.pty = Some(pty_id);
        app.tabs.push(tab);
        app.active = 0;
    }

    #[test]
    fn flush_and_reset_ime_state_commits_preedit_before_clearing() {
        let mut app = App::new_for_test();
        let (pty_id, capture) = spawn_capture_pty(&mut app, "flush", 4);
        attach_test_tab(&mut app, pty_id);
        app.ui.preedit = "docu".to_string();
        app.ui.pending_commit = Some(crate::ui::PendingCommit {
            text: "old".to_string(),
            row: 0,
            col: 0,
            line_generation: 0,
            expires: Instant::now() + Duration::from_secs(10),
        });

        app.flush_and_reset_ime_state();

        assert!(app.ui.preedit.is_empty());
        assert!(app.ui.pending_commit.is_none());
        wait_for_capture(&capture, b"docu");
        let _ = app.pty.close(pty_id);
        let _ = std::fs::remove_dir_all(&capture.dir);
    }

    #[test]
    fn reset_ime_state_drops_preedit_without_committing() {
        let mut app = App::new_for_test();
        let (pty_id, capture) = spawn_capture_pty(&mut app, "reset", 3);
        attach_test_tab(&mut app, pty_id);
        app.ui.preedit = "abc".to_string();

        app.reset_ime_state();

        assert!(app.ui.preedit.is_empty());
        assert!(app.ui.pending_commit.is_none());
        std::thread::sleep(Duration::from_millis(250));
        let captured = std::fs::read(&capture.file).unwrap_or_default();
        assert!(
            captured.is_empty(),
            "reset_ime_state must not commit preedit, got {captured:?}"
        );
        let _ = app.pty.close(pty_id);
        let _ = std::fs::remove_dir_all(&capture.dir);
    }

    #[test]
    fn activating_ctrl_or_alt_flushes_preedit() {
        for (key, tag) in [(MobileKey::Ctrl, "ctrl"), (MobileKey::Alt, "alt")] {
            let mut app = App::new_for_test();
            let (pty_id, capture) = spawn_capture_pty(&mut app, tag, 3);
            attach_test_tab(&mut app, pty_id);
            app.ui.preedit = "abc".to_string();

            app.handle_mobile_key_action(key);

            assert!(app.ui.preedit.is_empty(), "{key:?} must clear preedit");
            if key == MobileKey::Ctrl {
                assert!(app.ui.mobile_ctrl, "Ctrl must remain armed");
            } else {
                assert!(app.ui.mobile_alt, "Alt must remain armed");
            }
            wait_for_capture(&capture, b"abc");
            let _ = app.pty.close(pty_id);
            let _ = std::fs::remove_dir_all(&capture.dir);
        }
    }

    #[test]
    fn keybar_tab_flushes_preedit_before_tab_key() {
        let mut app = App::new_for_test();
        let (pty_id, capture) = spawn_capture_pty(&mut app, "tab", 5);
        attach_test_tab(&mut app, pty_id);
        app.ui.preedit = "Docu".to_string();

        app.handle_mobile_key_action(MobileKey::Tab);

        assert!(app.ui.preedit.is_empty());
        wait_for_capture(&capture, b"Docu\t");
        let _ = app.pty.close(pty_id);
        let _ = std::fs::remove_dir_all(&capture.dir);
    }

    #[test]
    fn browser_back_dismisses_keyboard_before_selection() {
        let mut app = App::new_for_test();
        let mut tab = crate::test_tab(1, 1);
        tab.selection = Some(Selection {
            anchor: (0, 0),
            head: (0, 2),
            mode: SelectionMode::Linear,
        });
        app.tabs.push(tab);
        app.active = 0;
        app.ui.mobile_keyboard = true;

        app.browser_back_final_step();
        assert!(!app.ui.mobile_keyboard, "first Back closes the keyboard");
        assert!(
            app.tabs[0].selection.is_some(),
            "first Back must keep the active selection"
        );

        app.browser_back_final_step();
        assert!(
            app.tabs[0].selection.is_none(),
            "second Back clears the active selection"
        );
    }

    #[test]
    fn flush_preedit_routes_to_rdp_credential_without_pty_leak() {
        let mut app = App::new_for_test();
        let (pty_id, capture) = spawn_capture_pty(&mut app, "credential", 6);
        attach_test_tab(&mut app, pty_id);
        app.open_rdp_credential_modal(darky_core::snippets::RdpHost {
            name: "Lab".into(),
            hostname: Some("rdp.example.test".into()),
            username: Some("alice".into()),
            ..darky_core::snippets::RdpHost::default()
        });
        app.focus_rdp_credential_field(RdpCredentialField::Password);
        app.ui.preedit = "secret".to_string();

        app.flush_and_reset_ime_state();

        assert!(app.ui.preedit.is_empty());
        assert_eq!(
            app.rdp_credential
                .as_ref()
                .map(|prompt| prompt.password.len()),
            Some(6)
        );
        std::thread::sleep(Duration::from_millis(250));
        let captured = std::fs::read(&capture.file).unwrap_or_default();
        assert!(
            captured.is_empty(),
            "preedit flushed into credential modal must not reach PTY, got {captured:?}"
        );
        let _ = app.pty.close(pty_id);
        let _ = std::fs::remove_dir_all(&capture.dir);
    }

    #[derive(Debug)]
    struct TestEventLoop;

    struct StubDisplayHandle;

    impl winit::raw_window_handle::HasDisplayHandle for StubDisplayHandle {
        fn display_handle(
            &self,
        ) -> Result<
            winit::raw_window_handle::DisplayHandle<'_>,
            winit::raw_window_handle::HandleError,
        > {
            Err(winit::raw_window_handle::HandleError::NotSupported)
        }
    }

    static STUB_DISPLAY_HANDLE: StubDisplayHandle = StubDisplayHandle;

    impl winit::event_loop::ActiveEventLoop for TestEventLoop {
        fn create_proxy(&self) -> EventLoopProxy {
            crate::test_event_proxy()
        }

        fn create_window(
            &self,
            _window_attributes: winit::window::WindowAttributes,
        ) -> Result<Box<dyn winit::window::Window>, winit::error::CreateWindowError> {
            unimplemented!("test event loop does not create windows")
        }

        fn create_custom_cursor(
            &self,
            _custom_cursor: winit::cursor::CustomCursorSource,
        ) -> Result<winit::cursor::CustomCursor, winit::error::CustomCursorError> {
            unimplemented!("test event loop does not create cursors")
        }

        fn available_monitors(&self) -> Box<dyn Iterator<Item = winit::monitor::MonitorHandle>> {
            Box::new(std::iter::empty())
        }

        fn primary_monitor(&self) -> Option<winit::monitor::MonitorHandle> {
            None
        }

        fn listen_device_events(&self, _allowed: winit::event_loop::DeviceEvents) {}

        fn system_theme(&self) -> Option<winit::window::Theme> {
            None
        }

        fn set_control_flow(&self, _control_flow: winit::event_loop::ControlFlow) {}

        fn control_flow(&self) -> winit::event_loop::ControlFlow {
            winit::event_loop::ControlFlow::Wait
        }

        fn exit(&self) {}

        fn exiting(&self) -> bool {
            false
        }

        fn owned_display_handle(&self) -> winit::event_loop::OwnedDisplayHandle {
            unimplemented!("test event loop has no display handle")
        }

        fn rwh_06_handle(&self) -> &dyn winit::raw_window_handle::HasDisplayHandle {
            &STUB_DISPLAY_HANDLE
        }
    }

    #[test]
    fn tapping_display_pane_raises_soft_keyboard() {
        let mut app = App::new_for_test();
        let mut tab = crate::test_tab(1, 1);
        tab.kind = TabKind::LocalDisplay;
        let tab_id = tab.id;
        app.tabs.push(tab);
        app.active = 0;
        app.last_panes
            .push((tab_id, Rect::new(0.0, 0.0, 400.0, 400.0)));
        app.ui.mobile_keyboard = false;
        let event_loop = TestEventLoop;
        let finger = FingerId::from_raw(1);

        assert!(app.handle_touch_button(
            ElementState::Pressed,
            finger,
            100.0,
            100.0,
            &event_loop
        ));
        assert!(app.handle_touch_button(
            ElementState::Released,
            finger,
            100.0,
            100.0,
            &event_loop
        ));
        assert!(
            app.ui.mobile_keyboard,
            "tapping a display pane must raise the soft keyboard"
        );
    }

    #[test]
    fn tapping_terminal_mouse_passthrough_raises_soft_keyboard() {
        let mut app = App::new_for_test();
        let mut tab = crate::test_tab(1, 1);
        tab.terminal.mouse_mode = MouseMode::Click;
        app.tabs.push(tab);
        app.active = 0;
        app.ui.term_rect = Some(Rect::new(0.0, 0.0, 400.0, 400.0));
        app.ui.grid = Some(GridGeom {
            origin_x: 0.0,
            origin_y: 0.0,
            cell_w: 10.0,
            cell_h: 20.0,
            cols: 40,
            rows: 20,
            clip: Rect::new(0.0, 0.0, 400.0, 400.0),
        });
        app.ui.mobile_keyboard = false;
        let event_loop = TestEventLoop;
        let finger = FingerId::from_raw(1);

        assert!(app.handle_touch_button(
            ElementState::Pressed,
            finger,
            25.0,
            25.0,
            &event_loop
        ));
        assert!(app.handle_touch_button(
            ElementState::Released,
            finger,
            25.0,
            25.0,
            &event_loop
        ));
        assert!(
            app.ui.mobile_keyboard,
            "tapping a mouse-mode terminal must still raise the soft keyboard"
        );
    }

    #[test]
    fn display_multi_button_tracking_keeps_other_buttons_down() {
        let mut app = App::new_for_test();
        let mut tab = crate::test_tab(1, 1);
        tab.kind = TabKind::LocalDisplay;
        app.tabs.push(tab);
        app.active = 0;
        assert!(app.track_display_button(MouseButton::Left, true));
        assert!(app.track_display_button(MouseButton::Right, true));
        assert_eq!(app.display_buttons_down, (1 << 0) | (1 << 1));
        assert!(app.track_display_button(MouseButton::Left, false));
        assert_eq!(
            app.display_buttons_down,
            1 << 1,
            "releasing Left must keep Right tracked"
        );
        assert!(!app.track_display_button(MouseButton::Left, false));
        assert!(app.track_display_button(MouseButton::Right, false));
        assert_eq!(app.display_buttons_down, 0);
    }
