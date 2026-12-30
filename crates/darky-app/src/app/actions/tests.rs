    use super::*;

    #[test]
    fn resizing_refreshes_open_hints_and_clears_stale_pick() {
        let mut app = App::new_for_test();
        let mut tab = crate::test_tab(1, 1);
        tab.terminal = Terminal::new(20, 10, 100);
        let urls: String = (1..=12)
            .map(|i| format!("https://e.co/{i}"))
            .collect::<Vec<_>>()
            .join("\r\n");
        tab.terminal.feed(urls.as_bytes());
        app.tabs.push(tab);
        app.active = 0;
        app.open_hints();
        assert!(app.hints_open);
        assert_eq!(app.hint_matches.len(), 10);
        app.hint_filter = "a".to_string();
        app.hint_picked = Some(0);

        let layout = crate::Layout {
            scale: 1.0,
            width: 160.0,
            height: 320.0,
            insets: Insets::default(),
            topbar_h: 40.0,
            titlebar_h: 20.0,
            toolbar_h: 20.0,
            settings_overlay: false,
            panel: None,
            term: Rect::new(0.0, 40.0, 160.0, 280.0),
            font_px: 14.0,
            pad: 0.0,
            cell_w: 8.0,
            cell_h: 8.0,
            rtl: false,
            corner_radius: 0.0,
            bg_alpha: 1.0,
            mobile: false,
            keybar: Rect::new(0.0, 320.0, 160.0, 0.0),
        };
        app.resize_panes(
            &[(app.tabs[0].id, Rect::new(0.0, 0.0, 160.0, 280.0))],
            &layout,
        );
        assert_eq!(app.tabs[0].terminal.rows, 35);
        assert_eq!(app.hint_filter, "a");
        assert!(app.hint_picked.is_none());
        assert_eq!(app.hint_matches.len(), 12);
    }

    #[test]
    fn pager_profile_uses_unique_file_and_fallback_shell() {
        let first = pager_output_guest_path();
        let second = pager_output_guest_path();
        assert_ne!(first, second);
        assert!(first.starts_with("/tmp/darky-output-"));
        assert!(first.ends_with(".txt"));

        let profile = pager_profile(&first);
        assert!(profile.name.is_empty());
        let argv = profile.command.expect("pager command");
        assert_eq!(argv[0], "/bin/sh");
        assert_eq!(argv[1], "-c");
        assert!(argv[2].contains("less -R"));
        assert!(argv[2].contains("more"));
        assert!(argv[2].contains("cat"));
        assert_eq!(argv.last().map(String::as_str), Some(first.as_str()));
    }
