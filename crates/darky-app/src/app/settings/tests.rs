    use super::*;

    #[test]
    fn flow_resume_writes_xon_to_inactive_split_pane_only() {
        let mut focused = crate::test_tab(1, 1);
        focused.pty = Some(10);
        focused.flow_paused = true;
        let mut inactive = crate::test_tab(2, 1);
        inactive.pty = Some(20);
        inactive.flow_paused = true;
        let mut tabs = vec![focused, inactive];

        let inactive_pane_id = tabs[1].id;
        let action = HitAction::FlowResume(inactive_pane_id);
        let tab_id = match action {
            HitAction::FlowResume(tab_id) => tab_id,
            other => panic!("unexpected action: {other:?}"),
        };
        let mut writes = Vec::new();
        resume_flow_on_pane(&mut tabs, tab_id, |pty_id, bytes| {
            writes.push((pty_id, bytes.to_vec()));
        });

        assert_eq!(writes, vec![(20, vec![0x11])]);
        assert!(tabs[0].flow_paused, "focused pane must remain paused");
        assert!(!tabs[1].flow_paused, "inactive pane must resume");
    }

    #[test]
    fn settings_section_toggle_flips_only_the_selected_section() {
        let mut app = App::new_for_test();
        app.ui.settings_sections_open = SettingsSection::DEFAULT_OPEN;
        let mut expected = SettingsSection::DEFAULT_OPEN;
        app.toggle_settings_section(SettingsSection::TerminalBehavior);
        expected[SettingsSection::TerminalBehavior.index()] =
            !expected[SettingsSection::TerminalBehavior.index()];
        assert_eq!(app.ui.settings_sections_open, expected);

        app.toggle_settings_section(SettingsSection::Typography);
        expected[SettingsSection::Typography.index()] =
            !expected[SettingsSection::Typography.index()];
        assert_eq!(app.ui.settings_sections_open, expected);
    }

    #[test]
    fn reset_restores_defaults_and_collapsed_sections() {
        let mut app = App::new_for_test();
        app.config.font_size = 22.0;
        app.ui.settings_sections_open = [true; SettingsSection::COUNT];
        app.ui.settings_scroll = 140.0;
        app.ui.dropdown_scroll = 7;
        app.ui.android_reset_confirm = true;
        app.ui.android_restore_confirm = true;
        app.ui.drag_slider = Some(SliderKind::FontSize);
        app.ui.settings_notice = Some(("notice".to_string(), true));

        app.reset_configuration_defaults();

        let defaults = Config::defaults(&app.presets);
        assert_eq!(app.config.font_size, defaults.font_size);
        assert_eq!(app.ui.settings_sections_open, SettingsSection::DEFAULT_OPEN);
        assert_eq!(app.ui.settings_scroll, 0.0);
        assert_eq!(app.ui.dropdown_scroll, 0);
        assert!(!app.ui.android_reset_confirm);
        assert!(!app.ui.android_restore_confirm);
        assert!(app.ui.drag_slider.is_none());
        assert!(app.ui.settings_notice.is_none());
        assert!(app.save_dirty);
    }
