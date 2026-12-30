    use super::*;
use super::keys::*;
    use darky_term::terminal::*;

    #[test]
    fn evdev_and_kitty_key_maps_cover_desktop_and_keybar_keys() {
        assert_eq!(evdev_keycode(KeyCode::Escape), Some(1));
        assert_eq!(evdev_keycode(KeyCode::KeyA), Some(30));
        assert_eq!(evdev_keycode(KeyCode::Digit1), Some(2));
        assert_eq!(evdev_keycode(KeyCode::Enter), Some(28));
        assert_eq!(evdev_keycode(KeyCode::ShiftLeft), Some(42));
        assert_eq!(evdev_keycode(KeyCode::ControlRight), Some(97));
        assert_eq!(evdev_keycode(KeyCode::MetaLeft), Some(125));
        assert_eq!(evdev_keycode(KeyCode::ArrowUp), Some(103));
        assert_eq!(evdev_keycode(KeyCode::Delete), Some(111));
        assert_eq!(evdev_keycode(KeyCode::F12), Some(88));
        assert_eq!(evdev_keycode(KeyCode::Unidentified), None);

        assert_eq!(kitty_evdev_key(KITTY_KEY_ESCAPE), Some(1));
        assert_eq!(kitty_evdev_key(KITTY_KEY_ENTER), Some(28));
        assert_eq!(kitty_evdev_key(KITTY_KEY_BACKSPACE), Some(14));
        assert_eq!(kitty_evdev_key(KITTY_KEY_LEFT), Some(105));
        assert_eq!(kitty_evdev_key(KITTY_KEY_RIGHT), Some(106));
        assert_eq!(kitty_evdev_key(KITTY_KEY_UP), Some(103));
        assert_eq!(kitty_evdev_key(KITTY_KEY_DOWN), Some(108));
        assert_eq!(kitty_evdev_key(KITTY_KEY_F1), Some(59));
        assert_eq!(kitty_evdev_key(57368), Some(63));
        assert_eq!(kitty_evdev_key(57375), Some(88));
        assert_eq!(kitty_evdev_key(KITTY_KEY_LEFT_CONTROL), Some(29));
        assert_eq!(kitty_evdev_key(KITTY_KEY_RIGHT_SUPER), Some(126));
        assert_eq!(kitty_evdev_key(0x110000), None);
    }

    #[test]
    fn display_tab_state_toggles_and_keybar_gating_are_scoped_to_display_tabs() {
        let mut app = App::new_for_test();
        let mut display = crate::test_tab(1, 1);
        display.kind = TabKind::LocalDisplay;
        app.tabs.push(display);
        app.tabs.push(crate::test_tab(2, 2));
        app.active = 0;
        app.last_panes.push((1, Rect::new(10.0, 20.0, 300.0, 200.0)));

        assert!(app.display_active());
        assert_eq!(
            app.display_active_pane_rect()
                .map(|r| (r.x, r.y, r.w, r.h)),
            Some((10.0, 20.0, 300.0, 200.0))
        );
        assert!(app.display_contains_point(50.0, 50.0));
        assert!(!app.display_contains_point(400.0, 50.0));

        app.toggle_display_bar();
        assert!(app.tabs[0].display.bar_collapsed);
        app.toggle_display_bar();
        assert!(!app.tabs[0].display.bar_collapsed);

        app.toggle_display_trackpad();
        assert!(app.tabs[0].display.trackpad);
        app.toggle_display_trackpad();
        assert!(!app.tabs[0].display.trackpad);

        app.tabs[0].display.viewport.set_zoom(2.0);
        app.tabs[0].display.viewport.center = [0.25, 0.75];
        app.reset_display_zoom();
        assert!(app.tabs[0].display.viewport.is_default());

        app.toggle_display_keybar();
        assert!(app.ui.keybar_hidden);
        assert_eq!(app.effective_keybar_rows(), 0);
        app.active = 1;
        assert!(!app.display_active());
        assert_eq!(app.effective_keybar_rows(), app.keybar.max_rows());
        app.active = 0;
        assert_eq!(app.effective_keybar_rows(), 0);

        app.toggle_display_keybar();
        assert!(!app.ui.keybar_hidden);
        assert_eq!(app.effective_keybar_rows(), app.keybar.max_rows());

        // Input paths no-op cleanly when the compositor was never started.
        assert!(!app.display_pointer_button(MouseButton::Left, true));
        assert!(!app.display_pointer_motion(50.0, 50.0));
        assert!(!app.display_pointer_motion_clamped(500.0, 500.0));
    }

    #[test]
    fn rdp_tab_pinch_zooms_viewport_and_reset_restores_defaults() {
        let mut app = App::new_for_test();
        let mut rdp = crate::test_tab(1, 1);
        rdp.kind = TabKind::RdpSession;
        rdp.rdp.host = Some(darky_core::snippets::RdpHost {
            name: "Lab".into(),
            hostname: Some("rdp.example.test".into()),
            ..darky_core::snippets::RdpHost::default()
        });
        let tab_id = rdp.id;
        app.tabs.push(rdp);
        app.active = 0;
        app.last_panes
            .push((tab_id, Rect::new(0.0, 0.0, 400.0, 300.0)));
        app.touches.push(TouchContact {
            finger: winit::event::FingerId::from_raw(1),
            pos: (150.0, 150.0),
            start: (150.0, 150.0),
        });
        app.touches.push(TouchContact {
            finger: winit::event::FingerId::from_raw(2),
            pos: (250.0, 150.0),
            start: (250.0, 150.0),
        });
        app.update_display_pinch();
        assert!(app.tabs[0].display.viewport.is_default());
        assert!(app.pinch.is_some());
        app.touches[0].pos = (100.0, 150.0);
        app.touches[1].pos = (300.0, 150.0);
        app.update_display_pinch();
        assert!(!app.tabs[0].display.viewport.is_default());
        assert!(app.tabs[0].display.viewport.zoom > 1.0);
        app.reset_display_zoom();
        assert!(app.tabs[0].display.viewport.is_default());
    }

    #[test]
    fn mobile_keybar_combos_send_alt_tab_and_ctrl_alt_del() {
        assert_eq!(
            mobile_combo_sequence(MobileKey::AltTab),
            Some(&[(56, true), (15, true), (15, false), (56, false)][..])
        );
        let cad = mobile_combo_sequence(MobileKey::CtrlAltDel).expect("CAD sequence");
        assert_eq!(
            cad,
            &[
                (29, true),
                (56, true),
                (111, true),
                (111, false),
                (56, false),
                (29, false),
            ]
        );
        assert!(mobile_combo_sequence(MobileKey::Tab).is_none());

        let mut app = App::new_for_test();
        let mut rdp = crate::test_tab(1, 1);
        rdp.kind = TabKind::RdpSession;
        app.tabs.push(rdp);
        app.active = 0;
        assert_eq!(app.effective_keybar_rows(), KeybarLayout::rdp_preset().max_rows());
        app.ui.keybar_hidden = true;
        assert_eq!(app.effective_keybar_rows(), 0);
    }

    #[test]
    fn rdp_trackpad_press_preserves_valid_pointer_and_does_not_teleport() {
        let mut app = App::new_for_test();
        let mut rdp = crate::test_tab(1, 1);
        rdp.kind = TabKind::RdpSession;
        rdp.rdp.host = Some(darky_core::snippets::RdpHost {
            name: "Lab".into(),
            hostname: Some("rdp.example.test".into()),
            ..darky_core::snippets::RdpHost::default()
        });
        rdp.display.trackpad = true;
        rdp.display.pointer = [12.0, 34.0];
        rdp.display.pointer_valid = true;
        app.tabs.push(rdp);
        app.active = 0;
        app.last_panes
            .push((1, Rect::new(0.0, 0.0, 400.0, 300.0)));

        let handled = app.display_input_touch_press(
            winit::event::FingerId::from_raw(1),
            0,
            50.0,
            60.0,
        );

        let _ = handled;
        assert!(
            app.tabs[0].display.trackpad_touch.is_some(),
            "touch press must reach the RDP trackpad path"
        );
        assert!(app.tabs[0].display.pointer_valid);
        assert_eq!(
            app.tabs[0].display.pointer,
            [12.0, 34.0],
            "RDP trackpad press must keep the existing pointer position"
        );
    }

    #[test]
    fn rdp_ime_commit_with_mobile_ctrl_builds_ctrl_key_sequence_and_clears_mods() {
        assert_eq!(ascii_evdev_key('c'), Some(46));
        assert_eq!(
            rdp_mobile_key_sequence(46, true, false, false, false, 0),
            vec![(29, true), (46, true), (46, false), (29, false)]
        );
        assert_eq!(
            rdp_mobile_key_sequence(15, false, false, false, false, KITTY_MOD_SHIFT),
            vec![(42, true), (15, true), (15, false), (42, false)]
        );
        assert_eq!(
            kitty_modifier_evdevs(KITTY_MOD_CTRL | KITTY_MOD_ALT),
            vec![29, 56]
        );

        let mut app = App::new_for_test();
        let mut rdp = crate::test_tab(1, 1);
        rdp.kind = TabKind::RdpSession;
        app.tabs.push(rdp);
        app.active = 0;
        app.ui.mobile_ctrl = true;
        app.ui.mobile_ctrl_sticky = false;
        app.handle_ime_commit("c");
        assert!(
            !app.ui.mobile_ctrl,
            "non-sticky Ctrl must be cleared after the IME commit"
        );
        assert_eq!(app.mobile_key_mods(), 0);
    }
