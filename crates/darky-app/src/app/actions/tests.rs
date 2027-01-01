    use super::*;

    #[test]
    fn dock_switches_tabs_settings_and_hosts_without_resetting_open_hosts() {
        let mut app = App::new_for_test();
        app.tabs.push(crate::test_tab(1, 1));
        let mut display = crate::test_tab(2, 2);
        display.kind = TabKind::LocalDisplay;
        app.tabs.push(display);
        app.active = 0;

        app.handle_dock(DockDestination::Display);
        assert!(app.display_active());
        assert_eq!(app.active, 1);

        app.handle_dock(DockDestination::Settings);
        assert!(app.ui.settings_open);
        app.handle_dock(DockDestination::Settings);
        assert!(app.ui.settings_open, "active Settings dock tap keeps it open");

        app.open_palette();
        app.search_open = true;
        app.hints_open = true;
        app.ui.tab_list_open = true;
        app.handle_dock(DockDestination::Terminal);
        assert!(!app.ui.settings_open);
        assert!(!app.display_active());
        assert_eq!(app.active, 0);
        assert!(!app.palette_open);
        assert!(!app.search_open);
        assert!(!app.hints_open);
        assert!(!app.ui.tab_list_open);

        app.handle_dock(DockDestination::Settings);
        app.handle_dock(DockDestination::Hosts);
        assert!(!app.ui.settings_open);
        assert!(app.ui.hosts_open);
        assert_eq!(app.ui.hosts_tab, HostsTab::Ssh);
        app.hosts_query = "prod".to_string();
        app.ui.hosts_search_focus = true;
        app.handle_dock(DockDestination::Hosts);
        assert!(app.ui.hosts_open);
        assert_eq!(app.hosts_query, "prod");
        assert!(app.ui.hosts_search_focus);

        app.handle_dock(DockDestination::Display);
        assert!(!app.ui.hosts_open);
        assert!(!app.palette_open);
    }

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
            dock: Rect::new(0.0, 320.0, 160.0, 0.0),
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

    struct CapturePty {
        dir: std::path::PathBuf,
        file: std::path::PathBuf,
        _rx: std::sync::mpsc::Receiver<PtyEvent>,
    }

    fn spawn_capture_pty(app: &mut App, tag: &str, count: usize) -> (u32, CapturePty) {
        let dir = std::env::temp_dir().join(format!(
            "darky-paste-{tag}-{}-{}",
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

    #[test]
    fn paste_text_on_display_tab_does_not_write_to_terminal_pty() {
        let mut app = App::new_for_test();
        let (pty_id, capture) = spawn_capture_pty(&mut app, "display", 8);
        let mut tab = crate::test_tab(1, 1);
        tab.kind = TabKind::LocalDisplay;
        tab.pty = Some(pty_id);
        app.tabs.push(tab);
        app.active = 0;

        app.paste_text("hello");

        std::thread::sleep(Duration::from_millis(250));
        let captured = std::fs::read(&capture.file).unwrap_or_default();
        assert!(
            captured.is_empty(),
            "display paste must not be sent to a terminal PTY, got {captured:?}"
        );
        let _ = app.pty.close(pty_id);
        let _ = std::fs::remove_dir_all(&capture.dir);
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
