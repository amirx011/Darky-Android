    use super::*;

    #[test]
    fn elide_preserves_grapheme_clusters_and_uses_binary_search() {
        let width = |value: &str| value.graphemes(true).count() as f32;
        assert_eq!(elide_to_width("short", 10.0, width), "short");
        assert_eq!(elide_to_width("short", 0.0, width), "");
        let family = "👨‍👩‍👧‍👦abc";
        assert_eq!(elide_to_width(family, 2.0, width), "👨‍👩‍👧‍👦…");
        let combining = "e\u{0301}x";
        assert_eq!(elide_to_width(combining, 1.5, width), "…");
        let long = "x".repeat(128);
        let mut calls = 0;
        let mut counted = |value: &str| {
            calls += 1;
            width(value)
        };
        let elided = elide_to_width(&long, 32.0, &mut counted);
        assert_eq!(elided, format!("{}…", "x".repeat(31)));
        assert!(calls <= 10, "expected O(log n) measurements, got {calls}");

        // Persian and ZWJ/flag grapheme clusters stay intact at every cut.
        let persian = "سلام دنیا 👨‍👩‍👧‍👦 🇮🇷 e\u{0301}";
        let width = |value: &str| value.graphemes(true).count() as f32;
        let clusters: Vec<&str> = persian.graphemes(true).collect();
        for limit in 0..=clusters.len() {
            let elided = elide_to_width(persian, limit as f32, width);
            match limit {
                0 => assert_eq!(elided, ""),
                n if n >= clusters.len() => assert_eq!(elided, persian),
                n => {
                    let expected = format!("{}…", clusters[..n - 1].concat());
                    assert_eq!(elided, expected, "limit {limit}");
                }
            }
        }
    }

    #[test]
    fn preedit_columns_use_unicode_display_width() {
        assert_eq!(preedit_columns("", 0, 10), 0);
        assert_eq!(preedit_columns("درود", 0, 10), 4);
        // Wide CJK occupies two cells even though it is one scalar value.
        assert_eq!(preedit_columns("界", 0, 10), 2);
        // Combining marks do not add extra cells.
        assert_eq!(preedit_columns("e\u{0301}", 0, 10), 1);
        assert_eq!(preedit_columns("\u{0301}", 0, 10), 1);
        // Clamp at the right edge, always reserving at least one cell.
        assert_eq!(preedit_columns("سلام", 8, 10), 2);
        assert_eq!(preedit_columns("سلام", 10, 10), 1);
    }

    #[test]
    fn terminal_style_generation_tracks_alternate_screen() {
        let mut term = Terminal::new(4, 2, 10);
        let primary = terminal_base_style_generation(
            &term,
            None,
            [0, 0, 0],
            [255, 255, 255],
            14.0,
            18.0,
            1.0,
            0,
        );
        term.feed(b"\x1b[?1049h");
        assert!(term.alt_active());
        let alternate = terminal_base_style_generation(
            &term,
            None,
            [0, 0, 0],
            [255, 255, 255],
            14.0,
            18.0,
            1.0,
            0,
        );
        assert_ne!(primary, alternate);
    }

    #[test]
    fn terminal_layout_metrics_snap_to_physical_pixels() {
        // Terminal cell width follows the integer hinted advance used by
        // shaping, not the unrounded float probe.
        assert_eq!(snapped_cell_width(7.8, 13.0), 8.0);
        assert_eq!(snapped_cell_width(8.4, 14.0), 8.0);
        assert_eq!(snapped_cell_width(7.2, 12.0), 7.0);
        assert_eq!(snapped_cell_width(9.6, 16.0), 10.0);
        assert_eq!(snapped_cell_width(0.0, 13.0), 8.0);
        assert_eq!(snapped_cell_width(f32::NAN, 10.0), 6.0);
        assert_eq!(snapped_layout_metrics(13.0, 1.0, 1.2), (13.0, 16.0));
        assert_eq!(snapped_layout_metrics(13.0, 1.25, 1.2), (16.0, 19.0));
        assert_eq!(snapped_layout_metrics(22.0, 1.0, 1.2), (22.0, 26.0));
        // Tiny or invalid sizes still keep a readable minimum cell height.
        assert_eq!(snapped_layout_metrics(2.0, 1.0, 1.2), (6.0, 7.0));
    }

    #[test]
    fn rtl_settings_panel_does_not_overlap_terminal() {
        let (overlay, panel, term) =
            panel_and_term_rects(980.0, 620.0, 1.0, true, true, Insets::default());
        assert!(!overlay);
        let panel = panel.expect("panel");
        assert_eq!(panel.x, 0.0);
        assert_eq!(panel.w, 340.0);
        assert_eq!(term.x, panel.right());
        assert_eq!(term.right(), 980.0);
        assert!(!term.intersects(&panel));

        let (_, ltr_panel, ltr_term) =
            panel_and_term_rects(980.0, 620.0, 1.0, true, false, Insets::default());
        let ltr_panel = ltr_panel.expect("panel");
        assert_eq!(ltr_panel.x, 640.0);
        assert_eq!(ltr_term.x, 0.0);
        assert_eq!(ltr_term.right(), ltr_panel.x);
        assert!(!ltr_term.intersects(&ltr_panel));

        // Narrow windows keep the terminal full-width under the overlay panel.
        let (overlay, panel, term) =
            panel_and_term_rects(640.0, 400.0, 1.0, true, true, Insets::default());
        assert!(overlay);
        assert_eq!(panel.expect("panel").x, 0.0);
        assert_eq!(term.x, 0.0);
        assert_eq!(term.w, 640.0);
    }

    #[test]
    fn titlebar_logo_is_large_and_wordmark_free() {
        let logo = titlebar_logo_rect(0.0, 980.0, 0.0, 34.0, 10.0, 1.0, false);
        assert_eq!(logo.w, 28.0);
        assert_eq!(logo.h, 28.0);
        assert_eq!(logo.x, 10.0);
        assert_eq!(logo.y, 3.0);
        let rtl = titlebar_logo_rect(0.0, 980.0, 0.0, 34.0, 10.0, 1.0, true);
        assert_eq!(rtl.x + rtl.w, 970.0);
    }

    #[test]
    fn topbar_splits_into_titlebar_and_toolbar() {
        let (title_h, tool_h) = topbar_heights(1.0);
        assert_eq!((title_h, tool_h), (34.0, 40.0));
        assert_eq!(title_h + tool_h, 74.0);
        let (title_h, tool_h) = topbar_heights(1.25);
        assert_eq!((title_h, tool_h), (42.5, 50.0));
        // The terminal and settings panel start below both bars.
        let (_, panel, term) =
            panel_and_term_rects(980.0, 620.0, 1.0, true, false, Insets::default());
        assert_eq!(panel.expect("panel").y, 74.0);
        assert_eq!(term.y, 74.0);
        assert_eq!(term.h, 620.0 - 74.0);
    }

    #[test]
    fn dropdown_menu_fits_inside_body() {
        use super::dropdown_menu_rect;
        let body = Rect::new(0.0, 100.0, 340.0, 400.0);
        let button = Rect::new(20.0, 130.0, 300.0, 34.0);
        let menu = dropdown_menu_rect(button, 8, body, 1.0);
        assert_eq!(menu.x, button.x);
        assert_eq!(menu.w, button.w);
        assert_eq!(menu.h, 8.0 * 44.0 + 8.0);
        assert!(menu.y >= body.y + 4.0 && menu.bottom() <= body.bottom() - 4.0);
        // Near the bottom edge the menu flips above the button.
        let low_button = Rect::new(20.0, 420.0, 300.0, 34.0);
        let flipped = dropdown_menu_rect(low_button, 4, body, 1.0);
        assert!(flipped.bottom() <= low_button.y);
        assert!(flipped.y >= body.y);
        // A tiny body still keeps the menu inside its clipped bounds.
        let tiny = Rect::new(0.0, 100.0, 340.0, 120.0);
        let clamped = dropdown_menu_rect(button, 8, tiny, 1.0);
        assert_eq!(clamped.y, tiny.y + 4.0);
        assert_eq!(clamped.x, button.x);
        assert!(clamped.bottom() <= tiny.bottom());
        // A long menu clamps to the body height and scrolls its visible rows.
        let short = Rect::new(0.0, 100.0, 340.0, 200.0);
        let long = dropdown_menu_rect(button, 12, short, 1.0);
        assert_eq!(long.h, short.h - 8.0);
        assert!(long.y >= short.y + 4.0 && long.bottom() <= short.bottom() - 4.0);
        let visible = super::dropdown_visible_items(long, 12, 1.0);
        assert_eq!(visible, 4);
        assert_eq!(super::dropdown_visible_items(long, 12, 1.0), 4);
    }

    #[test]
    fn selection_uses_theme_selection_palette() {
        let presets = darky_render::presets();
        for id in ["blue", "blue-light", "purple"] {
            let theme = presets.themes.get(id).expect("theme");
            let (bg, fg) = selection_colors(theme);
            assert_eq!(bg, hex_to_rgb(&theme.selection_background));
            assert_eq!(fg, hex_to_rgb(&theme.selection_foreground));
            assert_ne!(bg, hex_to_rgb(&theme.cursor));
        }
    }

    #[test]
    fn unfocused_pane_cursor_cell_does_not_invert_text() {
        assert!(!block_cursor_cell(
            false,
            0,
            true,
            1,
            2,
            (2, 1),
            CursorShape::Block
        ));
        assert!(block_cursor_cell(
            true,
            0,
            true,
            1,
            2,
            (2, 1),
            CursorShape::Block
        ));
    }

    #[allow(clippy::too_many_arguments)]
    fn test_placement(
        image_id: u32,
        placement_id: u32,
        cell_x: usize,
        abs_row: u64,
        parent: (u32, u32),
        rel_col: i32,
        rel_row: i32,
        virtual_placeholder: bool,
    ) -> darky_term::Placement {
        darky_term::Placement {
            image_id,
            placement_id,
            cell_x,
            cell_y: 0,
            abs_row,
            x_offset: 0,
            y_offset: 0,
            cols: 1,
            rows: 1,
            src_x: 0,
            src_y: 0,
            src_w: 0,
            src_h: 0,
            z_index: 0,
            cursor_moved: false,
            alt_screen: false,
            parent_image_id: parent.0,
            parent_placement_id: parent.1,
            rel_col_offset: rel_col,
            rel_row_offset: rel_row,
            virtual_placeholder,
        }
    }

    #[test]
    fn relative_placement_origins_chain_and_support_virtual_parents() {
        let base = test_placement(1, 1, 5, 10, (0, 0), 0, 0, false);
        let child = test_placement(2, 2, 0, 0, (1, 1), 2, 3, false);
        let grandchild = test_placement(3, 3, 0, 0, (2, 2), -1, 1, false);
        let placements = vec![&base, &child, &grandchild];
        let origins = HashMap::new();
        assert_eq!(
            resolve_placement_origin(&base, &placements, &origins, 0),
            Some((10, 5))
        );
        assert_eq!(
            resolve_placement_origin(&child, &placements, &origins, 0),
            Some((13, 7))
        );
        assert_eq!(
            resolve_placement_origin(&grandchild, &placements, &origins, 0),
            Some((14, 6))
        );

        let virtual_parent = test_placement(4, 4, 9, 99, (0, 0), 0, 0, true);
        let virtual_child = test_placement(5, 5, 0, 0, (4, 4), 1, 2, false);
        let placements = vec![&virtual_parent, &virtual_child];
        let mut origins = HashMap::new();
        origins.insert((4, 4), (20, 2));
        assert_eq!(
            resolve_placement_origin(&virtual_child, &placements, &origins, 0),
            Some((22, 3))
        );

        let orphan = test_placement(6, 6, 0, 0, (1, 9), 0, 0, false);
        let placements = vec![&base, &orphan];
        assert_eq!(
            resolve_placement_origin(&orphan, &placements, &HashMap::new(), 0),
            None
        );
    }

    #[test]
    fn collect_placeholders_decodes_and_inherits_diacritics() {
        let mut term = Terminal::new(8, 4, 10);
        term.feed(b"\x1b[38;5;77;58;5;5m");
        term.feed("\u{10EEEE}\u{0305}\u{0305}\u{10EEEE}".as_bytes());
        term.feed(b"\x1b[0m");
        let (groups, origins) = collect_placeholders(&term, 0, 4, 0);
        let cells = groups.get(&(77, 5)).expect("placeholder group");
        assert_eq!(cells.len(), 2);
        assert_eq!((cells[0].0, cells[0].1), (0, 0));
        assert_eq!((cells[0].2.row, cells[0].2.col), (0, 0));
        assert_eq!((cells[1].0, cells[1].1), (0, 1));
        assert_eq!((cells[1].2.row, cells[1].2.col), (0, 1));
        assert_eq!(origins.get(&(77, 5)), Some(&(0, 0)));
    }
    #[test]
    fn prompt_gutter_maps_exit_codes_and_running_state() {
        let marks = vec![
            ShellMark {
                kind: 'A',
                abs_row: 1,
                exit_code: None,
            },
            ShellMark {
                kind: 'D',
                abs_row: 2,
                exit_code: Some(0),
            },
            ShellMark {
                kind: 'A',
                abs_row: 3,
                exit_code: None,
            },
            ShellMark {
                kind: 'D',
                abs_row: 4,
                exit_code: Some(2),
            },
            ShellMark {
                kind: 'A',
                abs_row: 5,
                exit_code: None,
            },
            ShellMark {
                kind: 'D',
                abs_row: 6,
                exit_code: None,
            },
            ShellMark {
                kind: 'A',
                abs_row: 7,
                exit_code: None,
            },
        ];
        assert_eq!(prompt_gutter_state(&marks, 0), PromptGutter::Success);
        assert_eq!(prompt_gutter_state(&marks, 2), PromptGutter::Failure);
        // `D` without a code counts as finished successfully.
        assert_eq!(prompt_gutter_state(&marks, 4), PromptGutter::Success);
        // No following D mark means the command is still running.
        assert_eq!(prompt_gutter_state(&marks, 6), PromptGutter::Running);

        let accent = [148, 185, 248];
        let green = prompt_gutter_color(PromptGutter::Success, accent);
        let red = prompt_gutter_color(PromptGutter::Failure, accent);
        let running = prompt_gutter_color(PromptGutter::Running, accent);
        assert!(green[1] > green[0] && green[1] > green[2]);
        assert!(red[0] > red[1] && red[0] > red[2]);
        assert_eq!(
            running[..3],
            col(accent, 1.0)[..3],
            "running uses the theme accent"
        );
    }

    #[test]
    fn prompt_gutter_is_suppressed_on_alternate_screen() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let tabs = [text("tab", "/tmp")];
        let mut ui = UiState::default();
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let mut term = Terminal::new(40, 10, 100);
        term.feed(b"\x1b]133;A\x07prompt");
        let layout = headless_layout(800.0, 600.0);
        let term_rect = layout.term;
        let panes = [PaneView {
            tab_id: 1,
            term: &term,
            rect: term_rect,
            selection: None,
            focused: true,
            broadcast: false,
            flow_paused: false,
            kind: crate::TabKind::Terminal,
            display: None,
        }];
        let mut builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::Fa,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            0,
            &panes,
            true,
            empty_overlays(),
        );
        draw_prompt_gutter(
            &mut builder,
            &term,
            term_rect.y,
            term_rect,
            10,
            16.0,
            8.0,
            0,
            term_rect,
        );
        assert!(
            !builder.scene.quads.is_empty(),
            "primary screen must draw prompt gutter pills"
        );

        let mut alt_term = Terminal::new(40, 10, 100);
        alt_term.feed(b"\x1b]133;A\x07prompt\x1b[?1049h");
        assert!(alt_term.is_alt_screen());
        let alt_layout = headless_layout(800.0, 600.0);
        let alt_term_rect = alt_layout.term;
        let alt_panes = [PaneView {
            tab_id: 1,
            term: &alt_term,
            rect: alt_term_rect,
            selection: None,
            focused: true,
            broadcast: false,
            flow_paused: false,
            kind: crate::TabKind::Terminal,
            display: None,
        }];
        let mut scene = Scene::new();
        let mut ui = UiState::default();
        let mut measure = MeasureCache::default();
        let mut builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            alt_layout,
            Lang::Fa,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            0,
            &alt_panes,
            true,
            empty_overlays(),
        );
        draw_prompt_gutter(
            &mut builder,
            &alt_term,
            alt_term_rect.y,
            alt_term_rect,
            10,
            16.0,
            8.0,
            0,
            alt_term_rect,
        );
        assert!(
            builder.scene.quads.is_empty(),
            "alternate-screen apps must not get shell prompt gutter pills"
        );
    }

    fn headless_layout(width: f32, height: f32) -> Layout {
        let topbar_h = 74.0;
        Layout {
            scale: 1.0,
            width,
            height,
            insets: Insets::default(),
            topbar_h,
            titlebar_h: 34.0,
            toolbar_h: 40.0,
            settings_overlay: false,
            panel: None,
            term: Rect::new(0.0, topbar_h, width, (height - topbar_h).max(1.0)),
            font_px: 14.0,
            pad: 8.0,
            cell_w: 8.0,
            cell_h: 16.0,
            rtl: false,
            corner_radius: 0.0,
            bg_alpha: 1.0,
            mobile: false,
            keybar: Rect::new(0.0, height, width, 0.0),
            dock: Rect::new(0.0, height, width, 0.0),
        }
    }

    fn empty_overlays<'a>() -> FrameOverlays<'a> {
        FrameOverlays {
            search: None,
            palette: None,
            paste_confirm: false,
            clipboard_read_confirm: false,
            zmodem_confirm: None,
            rdp_tofu: None,
            rdp_credential: None,
            search_matches: &[],
            search_current: None,
            split_handles: &[],
            selection: None,
            selection_extras: &[],
            hints: None,
            list: None,
            hosts: None,
            broadcast: false,
            zoomed: false,
            dock_active: DockDestination::Terminal,
        }
    }

    fn scene_text(items: &[TextItem], needle: &str) -> bool {
        items.iter().any(|item| {
            let joined: String = item.spans.iter().map(|span| span.text.as_str()).collect();
            joined.contains(needle)
        })
    }

    fn text<'a>(tab: &'a str, cwd: &'a str) -> TabInfo<'a> {
        TabInfo {
            title: tab,
            cwd,
            tab_color: None,
            read_only: false,
            has_bell_badge: false,
            has_unread_activity: false,
            silence_alert: false,
        }
    }

    fn rects_overlap(a: Rect, b: Rect) -> bool {
        a.x < b.right() - 0.01
            && b.x < a.right() - 0.01
            && a.y < b.bottom() - 0.01
            && b.y < a.bottom() - 0.01
    }

    fn assert_grapheme_tail(original: &str, shown: &str) {
        let tail = shown
            .strip_prefix('…')
            .expect("oversized tooltip must start with an ellipsis");
        assert!(!tail.is_empty(), "trimmed tooltip must keep a visible tail");
        assert!(original.ends_with(tail), "tooltip must keep the tail");
        let start = original.len() - tail.len();
        assert!(
            original
                .grapheme_indices(true)
                .any(|(index, _)| index == start)
                || start == original.len(),
            "tail must begin on a grapheme cluster boundary"
        );
    }

    #[test]
    fn osc66_wrapped_persian_graphemes_shape_as_one_rtl_phrase() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let phrase = "نمودارهای تعاملی حرفه\u{200c}ای";
        let mut term = Terminal::new(80, 24, 100);
        term.feed(b"\x1b[?2027h\x1b[?1049h\x1b[13;7H");
        for grapheme in phrase.graphemes(true) {
            term.feed(format!("\x1b]66;w=1;{grapheme}\x1b\\").as_bytes());
        }
        let tabs = [text("tab", "/tmp")];
        let mut ui = UiState::default();
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let mut layout = headless_layout(800.0, 600.0);
        layout.term = Rect::new(0.0, 74.0, 800.0, 526.0);
        let panes = [PaneView {
            tab_id: 1,
            term: &term,
            rect: layout.term,
            selection: None,
            focused: true,
            broadcast: false,
            flow_paused: false,
            kind: crate::TabKind::Terminal,
            display: None,
        }];
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::Fa,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            0,
            &panes,
            true,
            empty_overlays(),
        );
        builder.build();
        let rtl_items: Vec<_> = scene
            .texts
            .iter()
            .filter(|item| {
                item.spans.iter().any(|span| {
                    span.text
                        .chars()
                        .any(|ch| ('\u{0600}'..='\u{06ff}').contains(&ch))
                })
            })
            .collect();
        assert_eq!(
            rtl_items.len(),
            1,
            "per-grapheme OSC 66 must not split the phrase into isolated runs"
        );
        let joined: String = rtl_items[0]
            .spans
            .iter()
            .map(|span| span.text.as_str())
            .collect();
        assert_eq!(joined, phrase);
    }

    #[test]
    fn terminal_rows_reuse_bidi_cache_across_frames_and_invalidate_on_edits() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut term = Terminal::new(24, 4, 10);
        term.feed("سلام دنیا\r\nline".as_bytes());
        let tabs = [text("tab", "/tmp")];
        let mut ui = UiState::default();
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let build = |scene: &mut Scene,
                     measure: &mut MeasureCache,
                     ui: &mut UiState,
                     term: &Terminal| {
            let mut layout = headless_layout(400.0, 300.0);
            layout.term = Rect::new(0.0, 74.0, 400.0, 226.0);
            let panes = [PaneView {
                tab_id: 1,
                term,
                rect: layout.term,
                selection: None,
                focused: true,
                broadcast: false,
                flow_paused: false,
                kind: crate::TabKind::Terminal,
                display: None,
            }];
            let builder = FrameBuilder::new_headless(
                scene,
                measure,
                layout,
                Lang::Fa,
                &config,
                &presets,
                theme,
                ui,
                &keybar,
                &tabs,
                0,
                &panes,
                true,
                empty_overlays(),
            );
            builder.build();
        };
        build(&mut scene, &mut measure, &mut ui, &term);
        let misses = ui.bidi_cache.misses();
        let hits = ui.bidi_cache.hits();
        assert!(misses > 0, "first frame must populate the row cache");

        build(&mut scene, &mut measure, &mut ui, &term);
        assert!(ui.bidi_cache.hits() > hits, "unchanged rows must reuse layouts");
        assert_eq!(ui.bidi_cache.misses(), misses);

        term.feed(b"\r\nnew row");
        build(&mut scene, &mut measure, &mut ui, &term);
        assert!(
            ui.bidi_cache.misses() > misses,
            "edited lines must invalidate their cached layouts"
        );
    }

    #[test]
    fn overlay_settings_hides_terminal_so_no_clipped_fragments_remain() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut term = Terminal::new(40, 5, 10);
        term.feed(b"UNIQUE_OVERLAY_SENTINEL");
        let tabs = [TabInfo {
            title: "tab",
            cwd: "/tmp",
            tab_color: None,
            read_only: false,
            has_bell_badge: false,
            has_unread_activity: false,
            silence_alert: false,
        }];

        // Overlay settings panel: terminal content must be skipped entirely.
        let mut layout = headless_layout(400.0, 700.0);
        layout.settings_overlay = true;
        layout.panel = Some(Rect::new(0.0, 74.0, 360.0, 626.0));
        let panes = [PaneView {
            tab_id: 1,
            term: &term,
            rect: layout.term,
            selection: None,
            focused: true,
            broadcast: false,
            flow_paused: false,
            kind: crate::TabKind::Terminal,
            display: None,
        }];
        let mut ui = UiState {
            settings_open: true,
            ..Default::default()
        };
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::Fa,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            0,
            &panes,
            true,
            empty_overlays(),
        );
        builder.build();
        assert!(
            !scene_text(&scene.texts, "UNIQUE_OVERLAY_SENTINEL"),
            "overlay settings must not draw clipped terminal text"
        );

        // Normal layout still renders the terminal content.
        let mut layout = headless_layout(900.0, 700.0);
        layout.panel = None;
        layout.settings_overlay = false;
        let panes = [PaneView {
            tab_id: 1,
            term: &term,
            rect: layout.term,
            selection: None,
            focused: true,
            broadcast: false,
            flow_paused: false,
            kind: crate::TabKind::Terminal,
            display: None,
        }];
        let mut ui = UiState::default();
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            0,
            &panes,
            true,
            empty_overlays(),
        );
        builder.build();
        assert!(scene_text(&scene.texts, "UNIQUE_OVERLAY_SENTINEL"));
    }

    #[test]
    fn overlay_modals_toast_and_palette_render_in_overlay_layer() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(900.0, 700.0);
        layout.panel = Some(Rect::new(580.0, 74.0, 320.0, 626.0));
        layout.settings_overlay = false;
        let mut ui = UiState {
            settings_open: true,
            toast: Some(("toast-visible-unique".to_string(), false)),
            ..Default::default()
        };
        let mut overlays = empty_overlays();
        overlays.palette = Some(PaletteOverlay {
            query: "palette-query-unique".to_string(),
            items: vec![PaletteOverlayItem {
                label: "palette-item".to_string(),
                group_label: String::new(),
            }],
            selected: 0,
            rename: false,
        });
        overlays.paste_confirm = true;
        let tabs = [TabInfo {
            title: "tab",
            cwd: "/tmp",
            tab_color: None,
            read_only: false,
            has_bell_badge: false,
            has_unread_activity: false,
            silence_alert: false,
        }];
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            0,
            &[],
            false,
            overlays,
        );
        builder.build();

        let paste_title = messages(Lang::En).paste_title;
        assert!(scene_text(&scene.overlay_texts, "toast-visible-unique"));
        assert!(scene_text(&scene.overlay_texts, "palette-query-unique"));
        assert!(scene_text(&scene.overlay_texts, paste_title));
        assert!(!scene_text(&scene.ui_texts, "toast-visible-unique"));
        assert!(!scene_text(&scene.ui_texts, "palette-query-unique"));
        assert!(!scene_text(&scene.ui_texts, paste_title));
        // The confirm modal's full-screen dim backdrop must be in the overlay
        // quad buffer, never in the base UI quad buffer.
        let is_backdrop = |quad: &Quad| {
            (quad.w - 900.0).abs() < 0.01
                && (quad.h - 700.0).abs() < 0.01
                && (quad.color[3] - 0.45).abs() < 0.01
        };
        assert!(scene.overlays.iter().any(is_backdrop));
        assert!(!scene.ui_quads.iter().any(is_backdrop));
    }

    #[test]
    fn android_storage_prompt_renders_blocking_modal_with_actions() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let layout = headless_layout(360.0, 720.0);
        let mut ui = UiState {
            android_storage_prompt: true,
            ..Default::default()
        };
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &[],
            false,
            empty_overlays(),
        );
        builder.build();

        let msg = messages(Lang::En);
        let normalize = |value: &str| {
            value
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let overlay_text = normalize(
            &scene
                .overlay_texts
                .iter()
                .flat_map(|item| item.spans.iter().map(|span| span.text.as_str()))
                .collect::<Vec<_>>()
                .join(" "),
        );
        for expected in [
            msg.android_storage_title,
            msg.android_storage_line1,
            msg.android_storage_line2,
            msg.android_storage_grant,
            msg.android_storage_continue,
        ] {
            assert!(
                overlay_text.contains(&normalize(expected)),
                "missing storage prompt text {expected:?} in {overlay_text:?}"
            );
        }
        assert!(!scene_text(&scene.ui_texts, msg.android_storage_title));

        let grant = ui
            .hits
            .iter()
            .find(|hit| matches!(hit.action, HitAction::AndroidStorageGrant))
            .expect("grant action")
            .rect;
        let proceed = ui
            .hits
            .iter()
            .find(|hit| matches!(hit.action, HitAction::AndroidStorageContinue))
            .expect("limited-mode action")
            .rect;
        assert!(grant.w > 0.0 && grant.h >= 34.0);
        assert!(proceed.w > 0.0 && proceed.h >= 34.0);
        let grant_hit = ui
            .hit_at(grant.x + grant.w * 0.5, grant.y + grant.h * 0.5)
            .expect("grant hit");
        assert!(matches!(grant_hit.action, HitAction::AndroidStorageGrant));
        let proceed_hit = ui
            .hit_at(proceed.x + proceed.w * 0.5, proceed.y + proceed.h * 0.5)
            .expect("continue hit");
        assert!(matches!(proceed_hit.action, HitAction::AndroidStorageContinue));
        let corner = ui.hit_at(4.0, 4.0).expect("blocking backdrop");
        assert!(
            matches!(corner.action, HitAction::Noop),
            "storage prompt backdrop must absorb clicks outside its buttons: {:?}",
            corner.action
        );
    }

    #[test]
    fn android_storage_limited_mode_surfaces_status_text() {
        let msg = messages(Lang::En);
        let mut ui = UiState::default();
        assert_eq!(ui.android_storage_status(msg), None);
        ui.android_storage_limited = true;
        assert_eq!(
            ui.android_storage_status(msg),
            Some(msg.android_storage_limited_status)
        );
    }

    #[test]
    fn ime_preedit_routes_to_search_overlay_not_terminal() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let layout = headless_layout(400.0, 500.0);
        let term = Terminal::new(20, 5, 10);
        let pane_rect = layout.term;
        let panes = [PaneView {
            tab_id: 1,
            term: &term,
            rect: pane_rect,
            selection: None,
            focused: true,
            broadcast: false,
            flow_paused: false,
            kind: crate::TabKind::Terminal,
            display: None,
        }];
        let mut ui = UiState {
            preedit: "تست".to_string(),
            ..Default::default()
        };
        let mut overlays = empty_overlays();
        overlays.search = Some(SearchOverlay {
            query: "abc".to_string(),
            case_sensitive: false,
            regex: false,
            whole_word: false,
            count: 1,
            current: 0,
        });
        let tabs = [TabInfo {
            title: "tab",
            cwd: "/tmp",
            tab_color: None,
            read_only: false,
            has_bell_badge: false,
            has_unread_activity: false,
            silence_alert: false,
        }];
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            1,
            &panes,
            false,
            overlays,
        );
        assert!(builder.has_text_input_overlay());
        builder.build();

        assert!(scene_text(&scene.ui_texts, "تست"));
        assert!(scene_text(&scene.ui_texts, "abc"));
        assert!(!scene_text(&scene.texts, "تست"));
    }

    #[test]
    fn confirm_modal_respects_safe_area_insets() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(400.0, 800.0);
        layout.insets.bottom = 400.0;
        let mut ui = UiState::default();
        let mut overlays = empty_overlays();
        overlays.paste_confirm = true;
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let mut builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &[],
            false,
            overlays,
        );
        let safe = builder.modal_safe_rect();
        assert!(safe.y + safe.h <= 400.0 + 0.001);
        builder.draw_paste_modal();
        for action in [HitAction::PasteConfirm, HitAction::PasteCancel] {
            let hit = builder
                .new_hits
                .iter()
                .find(|hit| std::mem::discriminant(&hit.action) == std::mem::discriminant(&action))
                .expect("modal button hit");
            assert!(
                hit.rect.y + hit.rect.h <= 400.0,
                "modal button must stay above the keyboard inset"
            );
        }
        // Backdrop still covers the full physical screen.
        assert!(builder
            .scene
            .quads
            .iter()
            .any(|quad| (quad.w - 400.0).abs() < 0.01 && (quad.h - 800.0).abs() < 0.01));
    }

    #[test]
    fn selection_toolbar_clears_selection_handle_hit_area_below_selection() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(400.0, 800.0);
        layout.mobile = true;
        layout.keybar = Rect::new(0.0, 720.0, 400.0, 80.0);
        let mut ui = UiState {
            grid: Some(GridGeom {
                origin_x: 8.0,
                origin_y: 82.0,
                cell_w: 8.0,
                cell_h: 16.0,
                cols: 40,
                rows: 30,
                clip: Rect::new(0.0, 74.0, 400.0, 600.0),
            }),
            ..Default::default()
        };
        let overlays = empty_overlays();
        let selection = SelectionOverlay {
            selection: Selection {
                anchor: (0, 0),
                head: (0, 0),
                mode: SelectionMode::Linear,
            },
            start_visible: true,
            end_visible: true,
        };
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let mut builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &[],
            false,
            overlays,
        );
        builder.ui_layer = true;
        builder.draw_selection_overlay(selection);
        let handle_bottom = builder
            .new_hits
            .iter()
            .filter(|hit| matches!(hit.action, HitAction::SelectionHandle(_)))
            .map(|hit| hit.rect.y + hit.rect.h)
            .fold(f32::MIN, f32::max);
        assert!(handle_bottom.is_finite());
        let toolbar = builder
            .new_hits
            .iter()
            .find(|hit| matches!(hit.action, HitAction::CopySelection))
            .expect("selection toolbar button");
        assert!(
            toolbar.rect.y > handle_bottom,
            "toolbar y {} must clear handle hit bottom {}",
            toolbar.rect.y,
            handle_bottom
        );
    }

    #[test]
    fn palette_backdrop_block_prevents_toolbar_click_through() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(400.0, 800.0);
        layout.mobile = true;
        layout.keybar = Rect::new(0.0, 720.0, 400.0, 80.0);
        let mut ui = UiState::default();
        let mut overlays = empty_overlays();
        overlays.palette = Some(PaletteOverlay {
            query: String::new(),
            items: vec![PaletteOverlayItem {
                label: "item".to_string(),
                group_label: String::new(),
            }],
            selected: 0,
            rename: false,
        });
        let tabs = [TabInfo {
            title: "tab",
            cwd: "/tmp",
            tab_color: None,
            read_only: false,
            has_bell_badge: false,
            has_unread_activity: false,
            silence_alert: false,
        }];
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            0,
            &[],
            false,
            overlays,
        );
        builder.build();

        let toolbar = ui
            .hits
            .iter()
            .find(|hit| {
                matches!(
                    hit.action,
                    HitAction::SettingsToggle
                        | HitAction::NewTab
                        | HitAction::SearchToggle
                        | HitAction::PaletteToggle
                )
            })
            .expect("toolbar button hit");
        let cx = toolbar.rect.center_x();
        let cy = toolbar.rect.center_y();
        let hit = ui.hit_at(cx, cy).expect("hit at toolbar button");
        assert!(
            matches!(hit.action, HitAction::PaletteClose),
            "tap on toolbar behind palette resolved to {:?} instead of PaletteClose",
            hit.action
        );
        // Tapping the dimmed backdrop beside the palette card also closes.
        let side = ui.hit_at(2.0, 400.0).expect("backdrop hit");
        assert!(matches!(side.action, HitAction::PaletteClose));
    }

    #[test]
    fn confirm_modal_buttons_have_distinct_rest_styles() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let layout = headless_layout(400.0, 800.0);
        let mut ui = UiState::default();
        assert!(ui.hover.is_none(), "buttons must be styled at rest");
        let mut overlays = empty_overlays();
        overlays.paste_confirm = true;
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &[],
            false,
            overlays,
        );
        builder.build();

        let confirm = ui
            .hits
            .iter()
            .find(|hit| matches!(hit.action, HitAction::PasteConfirm))
            .expect("confirm hit");
        let cancel = ui
            .hits
            .iter()
            .find(|hit| matches!(hit.action, HitAction::PasteCancel))
            .expect("cancel hit");
        let button_quad = |rect: Rect| {
            scene
                .overlays
                .iter()
                .find(|quad| {
                    (quad.x - rect.x).abs() < 0.01
                        && (quad.y - rect.y).abs() < 0.01
                        && (quad.w - rect.w).abs() < 0.01
                        && (quad.h - rect.h).abs() < 0.01
                        && quad.border > 0.0
                })
                .expect("styled modal button quad")
        };
        let confirm_quad = button_quad(confirm.rect);
        let cancel_quad = button_quad(cancel.rect);
        assert_ne!(
            confirm_quad.color, cancel_quad.color,
            "confirm and cancel fills must differ at rest"
        );
        assert_ne!(
            confirm_quad.border_color, cancel_quad.border_color,
            "confirm and cancel borders must differ at rest"
        );
    }

    #[test]
    fn input_tail_fitting_uses_logarithmic_measurements_and_keeps_graphemes() {
        let long = format!(
            "{}{}",
            "👨‍👩‍👧‍👦🇮🇷سلام‌دنیا/e\u{0301}/",
            "segment/".repeat(80)
        );
        let mut calls = 0usize;
        let mut width = |value: &str| {
            calls += 1;
            value.graphemes(true).count() as f32
        };
        let fitted = fit_input_tail(&long, 20.0, &mut width);
        assert!(calls <= 20, "expected O(log n) measurements, got {calls}");
        assert_grapheme_tail(&long, &fitted);
        assert!(fitted.graphemes(true).count() <= 20);

        let persian = "🚀سلام‌دنیا👨‍👩‍👧‍👦";
        let width = |value: &str| value.graphemes(true).count() as f32;
        for limit in 1..=persian.graphemes(true).count() {
            let fitted = fit_input_tail(persian, limit as f32, width);
            if limit == persian.graphemes(true).count() {
                assert_eq!(fitted, persian);
            } else if fitted == "…" {
                assert_eq!(limit, 1, "only a one-cell budget may drop the tail");
            } else {
                assert_grapheme_tail(persian, &fitted);
            }
        }
    }

    #[test]
    fn toolbar_tooltips_trim_long_persian_emoji_paths_without_breaking_graphemes() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let path = "سلام‌دنیا/👨‍👩‍👧‍👦/🇮🇷/مسیر_بسیار_طولانی/".repeat(14);
        let title = format!("تب‌های فارسی {}", "👨‍👩‍👧‍👦".repeat(12));
        let tabs = [text(&title, &path)];
        let tooltip_label = format!("{} {}", "راهنمای طولانی", "🚀".repeat(90));
        let layout = headless_layout(900.0, 240.0);
        let mut ui = UiState {
            hover: Some((60.0, 55.0)),
            ..Default::default()
        };
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let mut builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::Fa,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            0,
            &[],
            false,
            empty_overlays(),
        );
        builder.ui_layer = true;
        builder.draw_tabs(Rect::new(10.0, 34.0, 520.0, 40.0));
        let (path_label, _) = builder
            .ui
            .tooltip_text
            .as_ref()
            .expect("hovered tab path tooltip");
        assert_grapheme_tail(&path, path_label);
        builder.show_tooltip(Rect::new(40.0, 120.0, 40.0, 20.0), &tooltip_label);
        let (shown_label, _) = builder.ui.tooltip_text.as_ref().expect("tooltip");
        assert_grapheme_tail(&tooltip_label, shown_label);
        drop(builder);
        assert!(
            scene_text(&scene.ui_texts, &title),
            "long tab titles must keep their full grapheme clusters"
        );
    }

    #[test]
    fn mobile_topbar_buttons_have_44dp_targets_without_overlap_and_show_overflow_count() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(360.0, 800.0);
        layout.mobile = true;
        layout.titlebar_h = 0.0;
        layout.toolbar_h = 40.0;
        layout.topbar_h = 40.0;
        layout.term = Rect::new(0.0, 40.0, 360.0, 680.0);
        layout.keybar = Rect::new(0.0, 720.0, 360.0, 80.0);
        let tabs = [
            text("one", "/tmp/one"),
            text("two", "/tmp/two"),
            text("three", "/tmp/three"),
            text("four", "/tmp/four"),
            text("five", "/tmp/five"),
        ];
        let mut ui = UiState::default();
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            0,
            &[],
            false,
            empty_overlays(),
        );
        builder.build();

        let actions = [
            HitAction::NewTab,
            HitAction::SearchToggle,
            HitAction::PaletteToggle,
        ];
        let toolbar_hits: Vec<&HitBox> = ui
            .hits
            .iter()
            .filter(|hit| actions.iter().any(|a| std::mem::discriminant(a) == std::mem::discriminant(&hit.action)))
            .collect();
        assert_eq!(toolbar_hits.len(), actions.len());
        assert!(
            !ui.hits
                .iter()
                .any(|hit| matches!(hit.action, HitAction::SettingsToggle)),
            "mobile top bar must leave Settings to the bottom dock"
        );
        for hit in &toolbar_hits {
            assert!(
                hit.rect.w >= 44.0 && hit.rect.h >= 44.0,
                "toolbar hit target {:?} is smaller than 44dp: {:?}",
                hit.action,
                hit.rect
            );
            assert!(hit.rect.x >= 0.0 && hit.rect.right() <= 360.01);
            assert!(hit.rect.y >= 0.0 && hit.rect.bottom() <= 40.01 + 4.0);
        }
        for (i, a) in toolbar_hits.iter().enumerate() {
            for b in toolbar_hits.iter().skip(i + 1) {
                assert!(
                    !rects_overlap(a.rect, b.rect),
                    "toolbar targets overlap: {:?} {:?} and {:?} {:?}",
                    a.action,
                    a.rect,
                    b.action,
                    b.rect
                );
            }
        }
        let tab_hits: Vec<&HitBox> = ui
            .hits
            .iter()
            .filter(|hit| {
                matches!(
                    hit.action,
                    HitAction::SelectTab(_)
                        | HitAction::CloseTab(_)
                        | HitAction::TabListToggle
                )
            })
            .collect();
        assert!(
            tab_hits.iter().any(|hit| matches!(hit.action, HitAction::TabListToggle)),
            "five tabs must collapse behind the overflow button at 360dp"
        );
        for tab_hit in &tab_hits {
            for icon in &toolbar_hits {
                assert!(
                    !rects_overlap(tab_hit.rect, icon.rect),
                    "tab target {:?} overlaps toolbar target {:?}",
                    tab_hit.action,
                    icon.action
                );
            }
        }
        let drawn = ui
            .hits
            .iter()
            .filter(|hit| matches!(hit.action, HitAction::SelectTab(_)))
            .count();
        let expected_overflow = format!("…{}", 5usize.saturating_sub(drawn));
        assert!(
            scene_text(&scene.texts, &expected_overflow),
            "overflow button must display the hidden tab count {expected_overflow}"
        );
    }

    #[test]
    fn search_bar_buttons_have_non_overlapping_minimum_touch_targets() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let layout = headless_layout(400.0, 500.0);
        let mut ui = UiState::default();
        let mut overlays = empty_overlays();
        overlays.search = Some(SearchOverlay {
            query: "needle".to_string(),
            case_sensitive: false,
            regex: false,
            whole_word: false,
            count: 3,
            current: 1,
        });
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &[],
            false,
            overlays,
        );
        builder.build();

        let expected = [
            HitAction::SearchCase,
            HitAction::SearchRegex,
            HitAction::SearchWholeWord,
            HitAction::SearchPrev,
            HitAction::SearchNext,
            HitAction::SearchClose,
        ];
        let buttons: Vec<&HitBox> = ui
            .hits
            .iter()
            .filter(|hit| {
                expected
                    .iter()
                    .any(|a| std::mem::discriminant(a) == std::mem::discriminant(&hit.action))
            })
            .collect();
        assert_eq!(buttons.len(), expected.len());
        for button in &buttons {
            assert!(
                button.rect.w >= 36.0 && button.rect.h >= 36.0,
                "search button {:?} is smaller than 36dp: {:?}",
                button.action,
                button.rect
            );
        }
        for (i, a) in buttons.iter().enumerate() {
            for b in buttons.iter().skip(i + 1) {
                assert!(
                    !rects_overlap(a.rect, b.rect),
                    "search targets overlap: {:?} and {:?}",
                    a.action,
                    b.action
                );
            }
        }
        let bar = ui
            .hits
            .iter()
            .find(|hit| matches!(hit.action, HitAction::SearchBar))
            .expect("search bar hit");
        for button in &buttons {
            assert!(
                button.rect.x >= bar.rect.x - 0.01 && button.rect.right() <= bar.rect.right() + 0.01,
                "{:?} must stay inside the search bar",
                button.action
            );
        }
    }

    #[test]
    fn mobile_dock_draws_all_destinations_and_registers_hits() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(360.0, 640.0);
        layout.mobile = true;
        layout.titlebar_h = 0.0;
        layout.toolbar_h = 40.0;
        layout.topbar_h = 40.0;
        layout.term = Rect::new(0.0, 40.0, 360.0, 544.0);
        layout.keybar = Rect::new(0.0, 584.0, 360.0, 0.0);
        layout.dock = Rect::new(0.0, 584.0, 360.0, DOCK_BASE_H);
        let dock_y = layout.dock.y;
        let mut ui = UiState::default();
        let mut overlays = empty_overlays();
        overlays.dock_active = DockDestination::Display;
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &[],
            false,
            overlays,
        );
        builder.build();

        let mut dock_hits: Vec<(DockDestination, Rect)> = ui
            .hits
            .iter()
            .filter_map(|hit| match hit.action {
                HitAction::Dock(dest) => Some((dest, hit.rect)),
                _ => None,
            })
            .collect();
        dock_hits.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
        assert_eq!(
            dock_hits.iter().map(|(dest, _)| *dest).collect::<Vec<_>>(),
            vec![
                DockDestination::Terminal,
                DockDestination::Display,
                DockDestination::Hosts,
                DockDestination::Settings,
            ]
        );
        for (_, rect) in dock_hits {
            assert!((rect.h - DOCK_BASE_H).abs() < 0.01);
            assert!((rect.y - dock_y).abs() < 0.01);
        }
        for label in ["Terminal", "Display", "Hosts", "Settings"] {
            assert!(
                scene_text(&scene.ui_texts, label),
                "missing dock label {label}"
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn mobile_frame<'a>(
        layout: Layout,
        ui: &'a mut UiState,
        keybar: &'a crate::KeybarLayout,
        scene: &'a mut Scene,
        measure: &'a mut MeasureCache,
        config: &'a Config,
        presets: &'a PresetFile,
        theme: &'a ThemeDef,
    ) {
        let builder = FrameBuilder::new_headless(
            scene,
            measure,
            layout,
            Lang::En,
            config,
            presets,
            theme,
            ui,
            keybar,
            &[],
            0,
            &[],
            false,
            empty_overlays(),
        );
        builder.build();
    }

    #[test]
    fn mobile_keyboard_visible_hides_dock_but_keeps_keybar() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(360.0, 640.0);
        layout.mobile = true;
        layout.titlebar_h = 0.0;
        layout.toolbar_h = 40.0;
        layout.topbar_h = 40.0;
        layout.term = Rect::new(0.0, 40.0, 360.0, 520.0);
        layout.keybar = Rect::new(0.0, 560.0, 360.0, 80.0);
        layout.dock = Rect::new(0.0, 640.0, 360.0, 0.0);
        let mut ui = UiState::default();
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        mobile_frame(
            layout,
            &mut ui,
            &keybar,
            &mut scene,
            &mut measure,
            &config,
            &presets,
            theme,
        );

        assert!(
            !ui.hits
                .iter()
                .any(|hit| matches!(hit.action, HitAction::Dock(_))),
            "dock hits must disappear with the IME-visible dock"
        );
        assert!(
            !scene_text(&scene.ui_texts, "Hosts"),
            "hidden dock must not paint destination labels"
        );
        assert!(
            ui.hits
                .iter()
                .any(|hit| matches!(hit.action, HitAction::MobileKey(_))),
            "keybar stays available above the IME"
        );
    }

    #[test]
    fn mobile_keybar_default_rows_have_aligned_even_columns() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(400.0, 800.0);
        layout.mobile = true;
        layout.titlebar_h = 0.0;
        layout.toolbar_h = 40.0;
        layout.topbar_h = 40.0;
        layout.term = Rect::new(0.0, 40.0, 400.0, 639.0);
        layout.keybar = Rect::new(0.0, 719.0, 400.0, 81.0);
        layout.dock = Rect::new(0.0, 800.0, 400.0, 0.0);
        let keybar_y = layout.keybar.y;
        let mut ui = UiState::default();
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        mobile_frame(
            layout,
            &mut ui,
            &keybar,
            &mut scene,
            &mut measure,
            &config,
            &presets,
            theme,
        );

        let hits: Vec<&HitBox> = ui
            .hits
            .iter()
            .filter(|hit| matches!(hit.action, HitAction::MobileKey(_)))
            .collect();
        let mut row1: Vec<&HitBox> = hits
            .iter()
            .copied()
            .filter(|hit| hit.rect.y < keybar_y + 40.0)
            .collect();
        let mut row2: Vec<&HitBox> = hits
            .iter()
            .copied()
            .filter(|hit| hit.rect.y >= keybar_y + 40.0)
            .collect();
        row1.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
        row2.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
        let key_order = |row: &[&HitBox]| -> Vec<MobileKey> {
            row.iter()
                .map(|hit| match hit.action {
                    HitAction::MobileKey(key) => key,
                    _ => unreachable!(),
                })
                .collect()
        };
        assert_eq!(
            key_order(&row1),
            vec![
                MobileKey::Esc,
                MobileKey::Ctrl,
                MobileKey::Alt,
                MobileKey::Shift,
                MobileKey::Tab,
                MobileKey::Copy,
                MobileKey::Paste,
                MobileKey::Keyboard,
                MobileKey::More,
            ]
        );
        assert_eq!(
            key_order(&row2),
            vec![
                MobileKey::Home,
                MobileKey::End,
                MobileKey::PgUp,
                MobileKey::PgDn,
                MobileKey::Delete,
                MobileKey::Left,
                MobileKey::Up,
                MobileKey::Down,
                MobileKey::Right,
            ]
        );
        assert_eq!(row1.len(), row2.len());
        for (top, bottom) in row1.iter().zip(row2.iter()) {
            assert!(
                (top.rect.x - bottom.rect.x).abs() < 0.01
                    && (top.rect.w - bottom.rect.w).abs() < 0.01,
                "columns must align across both keybar rows"
            );
        }
        let first_w = row1[0].rect.w;
        assert!(
            row1.iter()
                .chain(row2.iter())
                .all(|hit| (hit.rect.w - first_w).abs() < 0.01),
            "all keys must share one even column width"
        );
    }

    #[test]
    fn settings_tabs_cover_appearance_terminal_and_system() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(400.0, 800.0);
        layout.mobile = true;
        layout.titlebar_h = 0.0;
        layout.toolbar_h = 40.0;
        layout.topbar_h = 40.0;
        layout.settings_overlay = true;
        layout.panel = Some(Rect::new(0.0, 40.0, 400.0, 760.0));
        layout.term = Rect::new(0.0, 40.0, 400.0, 760.0);
        let mut ui = UiState {
            settings_open: true,
            settings_tab: SettingsTab::System,
            settings_sections_open: SettingsSection::DEFAULT_OPEN,
            ..Default::default()
        };
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &[],
            false,
            empty_overlays(),
        );
        builder.build();

        let tabs: Vec<SettingsTab> = ui
            .hits
            .iter()
            .filter_map(|hit| match hit.action {
                HitAction::SettingsTab(tab) => Some(tab),
                _ => None,
            })
            .collect();
        assert_eq!(
            tabs,
            vec![
                SettingsTab::Appearance,
                SettingsTab::Terminal,
                SettingsTab::System
            ]
        );
        let msg = messages(Lang::En);
        assert!(scene_text(&scene.ui_texts, msg.tab_system));
        assert!(ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::LocalDisplayAutoStartToggle)));
    }

    #[test]
    fn settings_sliders_have_36dp_bands_and_preview_lives_on_appearance() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(400.0, 1500.0);
        layout.mobile = true;
        layout.titlebar_h = 0.0;
        layout.toolbar_h = 40.0;
        layout.topbar_h = 40.0;
        layout.settings_overlay = true;
        layout.panel = Some(Rect::new(0.0, 40.0, 400.0, 1460.0));
        layout.term = Rect::new(0.0, 40.0, 400.0, 1460.0);
        let mut ui = UiState {
            settings_open: true,
            settings_tab: SettingsTab::Terminal,
            settings_sections_open: SettingsSection::DEFAULT_OPEN,
            ..Default::default()
        };
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &[],
            false,
            empty_overlays(),
        );
        builder.build();

        let sliders = [SliderKind::FontSize, SliderKind::LineHeight, SliderKind::Padding];
        let mut rects = Vec::new();
        for kind in sliders {
            let hit = ui
                .hits
                .iter()
                .find(|hit| matches!(hit.action, HitAction::Slider(k) if k == kind))
                .expect("slider hit");
            assert!(
                (hit.rect.h - 36.0).abs() < 0.01,
                "slider band height should be 36dp, got {}",
                hit.rect.h
            );
            rects.push(hit.rect);
        }
        for (i, a) in rects.iter().enumerate() {
            for b in rects.iter().skip(i + 1) {
                assert!(!rects_overlap(*a, *b), "adjacent slider bands overlap");
            }
        }
        let msg = messages(Lang::En);
        assert!(!scene_text(&scene.ui_texts, msg.terminal_preview));
        assert!(!scene_text(&scene.ui_texts, "darky@phone:~$ ls"));
        assert!(!scene_text(&scene.ui_texts, "On branch main"));
    }

    #[test]
    fn settings_appearance_places_starship_selector_below_color_theme() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();

        let build = |ui: &mut UiState| {
            let mut layout = headless_layout(400.0, 1000.0);
            layout.mobile = true;
            layout.titlebar_h = 0.0;
            layout.toolbar_h = 40.0;
            layout.topbar_h = 40.0;
            layout.settings_overlay = true;
            layout.panel = Some(Rect::new(0.0, 40.0, 400.0, 960.0));
            layout.term = Rect::new(0.0, 40.0, 400.0, 960.0);
            let mut scene = Scene::new();
            let mut measure = MeasureCache::default();
            let builder = FrameBuilder::new_headless(
                &mut scene,
                &mut measure,
                layout,
                Lang::En,
                &config,
                &presets,
                theme,
                ui,
                &keybar,
                &[],
                0,
                &[],
                false,
                empty_overlays(),
            );
            builder.build();
            scene
        };

        let mut ui = UiState {
            settings_open: true,
            ..Default::default()
        };
        let scene = build(&mut ui);
        let msg = messages(Lang::En);
        let preview = scene
            .ui_texts
            .iter()
            .find(|item| {
                item.spans
                    .iter()
                    .any(|span| span.text.contains(msg.terminal_preview))
            })
            .expect("terminal preview on Appearance tab");
        let mode_btn = ui
            .hits
            .iter()
            .find(|hit| matches!(hit.action, HitAction::Mode(_)))
            .expect("appearance mode selector")
            .rect;
        assert!(
            preview.y < mode_btn.y,
            "terminal preview should appear above Appearance mode: {} vs {}",
            preview.y,
            mode_btn.y
        );
        let theme_btn = ui
            .hits
            .iter()
            .find(|hit| matches!(hit.action, HitAction::ThemeMenuToggle))
            .expect("color theme selector")
            .rect;
        let starship_btn = ui
            .hits
            .iter()
            .find(|hit| matches!(hit.action, HitAction::StarshipMenuToggle))
            .expect("starship theme selector")
            .rect;
        assert!(
            starship_btn.y >= theme_btn.bottom(),
            "starship selector should sit below color theme: {starship_btn:?} vs {theme_btn:?}"
        );

        ui.starship_menu_open = true;
        let scene = build(&mut ui);
        assert!(ui.dropdown_menu_rect.is_some());
        assert!(ui
            .hits
            .iter()
            .any(|hit| matches!(&hit.action, HitAction::StarshipPick(id) if !id.is_empty())));
        let msg = messages(Lang::En);
        assert!(scene_text(&scene.ui_texts, msg.starship));

        // The selector no longer lives on the Terminal tab.
        ui.settings_tab = SettingsTab::Terminal;
        ui.starship_menu_open = false;
        build(&mut ui);
        assert!(!ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::StarshipMenuToggle)));
    }

    #[test]
    fn settings_terminal_sections_collapse_and_expand() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();

        let build = |ui: &mut UiState| {
            let mut layout = headless_layout(400.0, 800.0);
            layout.mobile = true;
            layout.titlebar_h = 0.0;
            layout.toolbar_h = 40.0;
            layout.topbar_h = 40.0;
            layout.settings_overlay = true;
            layout.panel = Some(Rect::new(0.0, 40.0, 400.0, 760.0));
            layout.term = Rect::new(0.0, 40.0, 400.0, 760.0);
            let mut scene = Scene::new();
            let mut measure = MeasureCache::default();
            let builder = FrameBuilder::new_headless(
                &mut scene,
                &mut measure,
                layout,
                Lang::En,
                &config,
                &presets,
                theme,
                ui,
                &keybar,
                &[],
                0,
                &[],
                false,
                empty_overlays(),
            );
            builder.build();
            scene
        };

        let mut ui = UiState {
            settings_open: true,
            settings_tab: SettingsTab::Terminal,
            settings_sections_open: SettingsSection::DEFAULT_OPEN,
            ..Default::default()
        };
        build(&mut ui);
        let toggles: Vec<&HitBox> = ui
            .hits
            .iter()
            .filter(|hit| matches!(hit.action, HitAction::SettingsSectionToggle(_)))
            .collect();
        assert!(toggles.len() >= 2);
        for toggle in &toggles {
            assert!(
                toggle.rect.h >= 36.0,
                "section header {:?} is shorter than 36dp: {:?}",
                toggle.action,
                toggle.rect
            );
        }
        assert!(ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::Slider(SliderKind::FontSize))));
        assert!(!ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::LocalDisplayAutoStartToggle)));
        assert!(!ui.hits.iter().any(|hit| matches!(
            hit.action,
            HitAction::CursorBlinkToggle | HitAction::ConfirmPasteToggle
        )));
        let collapsed_scroll = ui.max_settings_scroll;

        ui.settings_sections_open[SettingsSection::TerminalBehavior.index()] = true;
        build(&mut ui);
        assert!(ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::CursorBlinkToggle)));
        assert!(ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::CursorStyle(_))));
        assert!(ui.max_settings_scroll > collapsed_scroll);

        ui.settings_tab = SettingsTab::System;
        ui.settings_sections_open = SettingsSection::DEFAULT_OPEN;
        build(&mut ui);
        assert!(ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::LocalDisplayAutoStartToggle)));
    }

    #[test]
    fn destructive_settings_actions_use_distinct_error_styling() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let layout = headless_layout(400.0, 400.0);
        let mut ui = UiState::default();
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let mut builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &[],
            false,
            empty_overlays(),
        );
        builder.ui_layer = true;
        let clip = Rect::new(0.0, 0.0, 400.0, 400.0);
        let normal = Rect::new(10.0, 10.0, 200.0, 34.0);
        let reset = Rect::new(10.0, 50.0, 200.0, 34.0);
        let disable = Rect::new(10.0, 90.0, 200.0, 34.0);
        builder.settings_action_button(normal, "Backup", HitAction::AndroidBackupRootfs, clip);
        builder.settings_action_button(reset, "Reset rootfs", HitAction::AndroidResetRootfs, clip);
        builder.settings_action_button(disable, "Disable", HitAction::AndroidRcDisable, clip);
        drop(builder);

        let quad_for = |rect: Rect| {
            scene
                .ui_quads
                .iter()
                .find(|quad| {
                    (quad.x - rect.x).abs() < 0.01
                        && (quad.y - rect.y).abs() < 0.01
                        && (quad.w - rect.w).abs() < 0.01
                        && (quad.h - rect.h).abs() < 0.01
                        && quad.border > 0.0
                })
                .expect("action button quad")
        };
        let normal_quad = quad_for(normal);
        let reset_quad = quad_for(reset);
        let disable_quad = quad_for(disable);
        assert_eq!(reset_quad.color, disable_quad.color);
        assert_eq!(reset_quad.border_color, disable_quad.border_color);
        assert_ne!(reset_quad.color, normal_quad.color);
        assert!(
            reset_quad.color[0] > reset_quad.color[1] && reset_quad.color[0] > reset_quad.color[2],
            "destructive button should have a red-tinted fill"
        );
    }

    #[test]
    fn keybar_paints_page_dots_only_when_multiple_pages_exist() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let bar = Rect::new(0.0, 720.0, 400.0, 44.0);
        let two_pages = crate::KeybarLayout {
            pages: vec![
                vec![vec![MobileKey::Esc, MobileKey::Ctrl]],
                vec![vec![MobileKey::Tab, MobileKey::Alt]],
            ],
        };
        let one_page = crate::KeybarLayout::default_layout();
        let dot_quads = |keybar: &crate::KeybarLayout| -> usize {
            let mut layout = headless_layout(400.0, 800.0);
            layout.mobile = true;
            layout.titlebar_h = 0.0;
            layout.toolbar_h = 40.0;
            layout.topbar_h = 40.0;
            layout.term = Rect::new(0.0, 40.0, 400.0, 680.0);
            layout.keybar = bar;
            let mut ui = UiState::default();
            let mut scene = Scene::new();
            let mut measure = MeasureCache::default();
            let builder = FrameBuilder::new_headless(
                &mut scene,
                &mut measure,
                layout,
                Lang::En,
                &config,
                &presets,
                theme,
                &mut ui,
                keybar,
                &[],
                0,
                &[],
                false,
                empty_overlays(),
            );
            builder.build();
            let dots: Vec<_> = scene
                .ui_quads
                .iter()
                .filter(|quad| {
                    quad.w <= 4.0
                        && quad.h <= 4.0
                        && (quad.w - quad.h).abs() < 0.01
                        && quad.y >= bar.bottom() - 5.0
                        && quad.y + quad.h <= bar.bottom() + 0.01
                })
                .collect();
            let max_key_bottom = ui
                .hits
                .iter()
                .filter(|hit| matches!(hit.action, HitAction::MobileKey(_)))
                .map(|hit| hit.rect.bottom())
                .fold(f32::MIN, f32::max);
            if !dots.is_empty() {
                assert!(
                    dots.iter().all(|dot| dot.y >= max_key_bottom - 0.01),
                    "page dots must not overlap keys"
                );
            }
            dots.len()
        };
        assert_eq!(dot_quads(&two_pages), 2, "two keybar pages need two page dots");
        assert_eq!(dot_quads(&one_page), 0, "single-page keybar hides page dots");
    }

    #[test]
    fn scrollback_indicator_shows_thumb_and_jump_to_bottom_pill() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(400.0, 800.0);
        layout.mobile = true;
        layout.titlebar_h = 0.0;
        layout.toolbar_h = 40.0;
        layout.topbar_h = 40.0;
        layout.term = Rect::new(0.0, 40.0, 400.0, 680.0);
        layout.keybar = Rect::new(0.0, 720.0, 400.0, 80.0);
        let term_rect = layout.term;

        let track = Rect::new(0.0, 0.0, 3.0, 100.0);
        let bottom_thumb = scrollbar_thumb_rect(track, 0, 50, 10, 24.0).expect("bottom thumb");
        let top_thumb = scrollbar_thumb_rect(track, 50, 50, 10, 24.0).expect("top thumb");
        assert!(bottom_thumb.y > top_thumb.y);
        assert!((top_thumb.y - track.y).abs() < 0.01);
        assert!((bottom_thumb.bottom() - track.bottom()).abs() < 0.01);
        assert!(scrollbar_thumb_rect(track, 0, 0, 10, 24.0).is_none());

        let mut term = Terminal::new(30, 5, 100);
        for i in 0..40 {
            term.feed(format!("scroll line {i}\r\n").as_bytes());
        }
        let max_scroll = term.max_scroll_offset();
        assert!(max_scroll > 0);
        term.scroll_offset = max_scroll;
        let panes = [PaneView {
            tab_id: 1,
            term: &term,
            rect: term_rect,
            selection: None,
            focused: true,
            broadcast: false,
            flow_paused: false,
            kind: crate::TabKind::Terminal,
            display: None,
        }];
        let mut ui = UiState::default();
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &panes,
            false,
            empty_overlays(),
        );
        builder.build();

        let pill = ui
            .hits
            .iter()
            .find(|hit| matches!(hit.action, HitAction::ScrollToBottom))
            .expect("jump to bottom pill hit");
        assert!(pill.rect.w > 0.0 && pill.rect.h >= 32.0);
        assert!(pill.rect.y >= term_rect.y && pill.rect.bottom() <= term_rect.bottom() + 0.01);
        assert!(scene_text(&scene.ui_texts, messages(Lang::En).jump_to_bottom));
        let thumb = scene
            .ui_quads
            .iter()
            .find(|quad| {
                quad.x >= term_rect.right() - 6.0
                    && quad.w <= 4.0
                    && (quad.color[3] - 0.42).abs() < 0.02
                    && quad.y >= term_rect.y
            })
            .expect("scrollback thumb quad");
        // Scrolled to the top: the thumb should sit near the top of its track.
        assert!(
            (thumb.y - (term_rect.y + 8.0)).abs() < 0.5,
            "top-of-history thumb y {} should be near track start",
            thumb.y
        );
    }

    #[test]
    fn display_pane_renders_stopped_placeholder_and_reserved_image_without_terminal_grid() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let term = Terminal::new(40, 10, 100);
        let tabs = [text("Display", "/tmp")];
        let rect = Rect::new(0.0, 74.0, 800.0, 526.0);
        let build = |display: DisplayPaneView, ui: &mut UiState| {
            let mut layout = headless_layout(800.0, 600.0);
            layout.term = rect;
            let panes = [PaneView {
                tab_id: 1,
                term: &term,
                rect,
                selection: None,
                focused: true,
                broadcast: false,
                flow_paused: false,
                kind: crate::TabKind::LocalDisplay,
                display: Some(display),
            }];
            let mut scene = Scene::new();
            let mut measure = MeasureCache::default();
            let builder = FrameBuilder::new_headless(
                &mut scene,
                &mut measure,
                layout,
                Lang::En,
                &config,
                &presets,
                theme,
                ui,
                &keybar,
                &tabs,
                0,
                &panes,
                false,
                empty_overlays(),
            );
            builder.build();
            scene
        };

        let stopped = DisplayPaneView {
            viewport: DisplayViewport::new(),
            trackpad: false,
            bar_collapsed: false,
            running: false,
            frame_width: 0,
            frame_height: 0,
            rdp: false,
            rdp_status: "",
            rdp_error: "",
        };
        let mut ui = UiState::default();
        let scene = build(stopped, &mut ui);
        assert!(ui.grid.is_none() && ui.term_rect.is_none());
        assert!(ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::LocalDisplayStartStop)));
        assert!(scene_text(
            &scene.texts,
            messages(Lang::En).display_stopped_title
        ));
        assert!(!scene
            .images
            .iter()
            .any(|image| image.image_id == DISPLAY_IMAGE_ID));

        let running = DisplayPaneView {
            viewport: DisplayViewport::new(),
            trackpad: false,
            bar_collapsed: false,
            running: true,
            frame_width: 1280,
            frame_height: 800,
            rdp: false,
            rdp_status: "",
            rdp_error: "",
        };
        let mut ui = UiState::default();
        let scene = build(running, &mut ui);
        assert!(scene
            .images
            .iter()
            .any(|image| image.image_id == DISPLAY_IMAGE_ID));
        assert!(ui.grid.is_none() && ui.term_rect.is_none());
        assert!(!ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::LocalDisplayStartStop)));
        assert!(!scene_text(
            &scene.texts,
            messages(Lang::En).display_stopped_title
        ));
    }

    #[test]
    fn rdp_stopped_pane_renders_rdp_placeholder_and_reconnect_action() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let term = Terminal::new(40, 10, 100);
        let tabs = [text("Lab", "/tmp")];
        let rect = Rect::new(0.0, 74.0, 800.0, 526.0);
        let mut layout = headless_layout(800.0, 600.0);
        layout.term = rect;
        let panes = [PaneView {
            tab_id: 1,
            term: &term,
            rect,
            selection: None,
            focused: true,
            broadcast: false,
            flow_paused: false,
            kind: crate::TabKind::RdpSession,
            display: Some(DisplayPaneView {
                viewport: DisplayViewport::new(),
                trackpad: false,
                bar_collapsed: false,
                running: false,
                frame_width: 0,
                frame_height: 0,
                rdp: true,
                rdp_status: "Connecting",
                rdp_error: "",
            }),
        }];
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let mut ui = UiState::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &tabs,
            0,
            &panes,
            false,
            empty_overlays(),
        );
        builder.build();
        assert!(ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::RdpPaneReconnect)));
        assert!(!ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::LocalDisplayStartStop)));
        assert!(scene_text(
            &scene.texts,
            messages(Lang::En).rdp_pane_connecting
        ));
        assert!(!scene_text(
            &scene.texts,
            messages(Lang::En).display_stopped_title
        ));
    }

    #[test]
    fn mobile_display_bar_exposes_actions_collapses_and_stays_inside_pane() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let term = Terminal::new(32, 10, 100);
        let tabs = [text("Display", "/tmp")];
        let rect = Rect::new(0.0, 40.0, 400.0, 680.0);
        let display = DisplayPaneView {
            viewport: DisplayViewport::new(),
            trackpad: false,
            bar_collapsed: false,
            running: true,
            frame_width: 1280,
            frame_height: 800,
            rdp: false,
            rdp_status: "",
            rdp_error: "",
        };
        let build = |display: DisplayPaneView, ui: &mut UiState| {
            let mut layout = headless_layout(400.0, 800.0);
            layout.mobile = true;
            layout.titlebar_h = 0.0;
            layout.toolbar_h = 40.0;
            layout.topbar_h = 40.0;
            layout.term = rect;
            layout.keybar = Rect::new(0.0, 720.0, 400.0, 80.0);
            let panes = [PaneView {
                tab_id: 1,
                term: &term,
                rect,
                selection: None,
                focused: true,
                broadcast: false,
                flow_paused: false,
                kind: crate::TabKind::LocalDisplay,
                display: Some(display),
            }];
            let mut scene = Scene::new();
            let mut measure = MeasureCache::default();
            let builder = FrameBuilder::new_headless(
                &mut scene,
                &mut measure,
                layout,
                Lang::En,
                &config,
                &presets,
                theme,
                ui,
                &keybar,
                &tabs,
                0,
                &panes,
                false,
                empty_overlays(),
            );
            builder.build();
            scene
        };
        let mut ui = UiState::default();
        let scene = build(display, &mut ui);
        let actions = [
            HitAction::DisplayBarCollapse,
            HitAction::DisplayModeToggle,
            HitAction::DisplayKeyboardToggle,
            HitAction::DisplayKeybarToggle,
            HitAction::DisplayRightClick,
            HitAction::DisplayZoomReset,
            HitAction::DisplayClose,
        ];
        let mut chip_rects = Vec::new();
        for action in actions {
            let hit = ui
                .hits
                .iter()
                .find(|hit| std::mem::discriminant(&hit.action) == std::mem::discriminant(&action))
                .expect("display bar chip hit");
            assert!(
                hit.rect.x >= rect.x - 0.01
                    && hit.rect.y >= rect.y - 0.01
                    && hit.rect.right() <= rect.right() + 0.01
                    && hit.rect.bottom() <= rect.bottom() + 0.01,
                "display bar chip must stay inside the display pane"
            );
            for other in &chip_rects {
                assert!(
                    !rects_overlap(hit.rect, *other),
                    "display bar chips must not overlap"
                );
            }
            chip_rects.push(hit.rect);
        }
        assert!(scene_text(
            &scene.ui_texts,
            messages(Lang::En).display_right_click
        ));

        let collapsed = DisplayPaneView {
            bar_collapsed: true,
            ..display
        };
        let mut ui = UiState::default();
        let scene = build(collapsed, &mut ui);
        assert!(ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::DisplayBarCollapse)));
        for action in [
            HitAction::DisplayModeToggle,
            HitAction::DisplayKeyboardToggle,
            HitAction::DisplayKeybarToggle,
            HitAction::DisplayRightClick,
            HitAction::DisplayZoomReset,
            HitAction::DisplayClose,
        ] {
            assert!(!ui
                .hits
                .iter()
                .any(|hit| std::mem::discriminant(&hit.action)
                    == std::mem::discriminant(&action)));
        }
        assert!(scene_text(&scene.ui_texts, messages(Lang::En).display_bar_show));

        let trackpad = DisplayPaneView {
            trackpad: true,
            ..display
        };
        let mut ui = UiState::default();
        let scene = build(trackpad, &mut ui);
        assert!(scene_text(
            &scene.ui_texts,
            messages(Lang::En).display_trackpad
        ));
    }

    #[test]
    fn settings_system_card_exposes_local_display_toggle_and_start_stop() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(400.0, 2600.0);
        layout.mobile = true;
        layout.titlebar_h = 0.0;
        layout.toolbar_h = 40.0;
        layout.topbar_h = 40.0;
        layout.settings_overlay = true;
        layout.panel = Some(Rect::new(0.0, 40.0, 400.0, 2560.0));
        layout.term = Rect::new(0.0, 40.0, 400.0, 2560.0);
        let mut ui = UiState {
            settings_open: true,
            settings_tab: SettingsTab::System,
            settings_sections_open: SettingsSection::DEFAULT_OPEN,
            ..Default::default()
        };
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &[],
            false,
            empty_overlays(),
        );
        builder.build();
        assert!(ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::LocalDisplayAutoStartToggle)));
        assert!(ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::LocalDisplayStartStop)));
        let msg = messages(Lang::En);
        assert!(scene_text(&scene.ui_texts, msg.local_display));
        assert!(scene_text(&scene.ui_texts, msg.local_display_auto_start));
        let joined = scene
            .ui_texts
            .iter()
            .flat_map(|item| item.spans.iter().map(|span| span.text.as_str()))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            joined.contains(msg.local_display_hint),
            "settings hint missing from {joined:?}"
        );
        assert!(
            scene_text(&scene.ui_texts, msg.local_display_running)
                || scene_text(&scene.ui_texts, msg.local_display_stopped)
        );
    }

    fn build_rdp_modal_scene(
        layout: Layout,
        overlays: FrameOverlays<'_>,
        ui: &mut UiState,
    ) -> (Scene, Vec<HitBox>) {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            ui,
            &keybar,
            &[],
            0,
            &[],
            false,
            overlays,
        );
        assert!(builder.has_text_input_overlay() || builder.overlays.rdp_tofu.is_some());
        builder.build();
        (scene, ui.hits.clone())
    }

    #[test]
    fn rdp_tofu_modal_renders_unknown_and_mismatch_details() {
        let layout = headless_layout(420.0, 520.0);
        let fp = "ab:cd:ef:01:23:45:67:89:ab:cd:ef:01:23:45:67:89";
        let mut overlays = empty_overlays();
        overlays.rdp_tofu = Some(TofuConfirmOverlay {
            host: "rdp.example.test".to_string(),
            port: 3389,
            expected: None,
            fingerprint: fp.to_string(),
        });
        let mut ui = UiState::default();
        let (scene, hits) = build_rdp_modal_scene(layout, overlays, &mut ui);
        let msg = messages(Lang::En);
        assert!(scene_text(&scene.overlay_texts, msg.rdp_tofu_title));
        assert!(scene_text(&scene.overlay_texts, "rdp.example.test:3389"));
        assert!(scene_text(&scene.overlay_texts, fp));
        assert!(scene_text(&scene.overlay_texts, msg.rdp_tofu_trust));
        assert!(scene_text(&scene.overlay_texts, msg.rdp_tofu_reject));
        assert!(!scene_text(&scene.ui_texts, msg.rdp_tofu_title));
        assert!(hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::RdpTofuAccept)));
        assert!(hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::RdpTofuReject)));

        let mut mismatch = empty_overlays();
        mismatch.rdp_tofu = Some(TofuConfirmOverlay {
            host: "rdp.example.test".to_string(),
            port: 3389,
            expected: Some("00:11:22".to_string()),
            fingerprint: fp.to_string(),
        });
        let mut ui = UiState::default();
        let (scene, hits) = build_rdp_modal_scene(
            headless_layout(420.0, 520.0),
            mismatch,
            &mut ui,
        );
        assert!(scene_text(&scene.overlay_texts, "00:11:22"));
        assert!(scene_text(&scene.overlay_texts, fp));
        assert!(scene_text(&scene.overlay_texts, msg.rdp_tofu_replace));
        assert!(hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::RdpTofuAccept)));
    }

    #[test]
    fn rdp_credential_modal_masks_password_and_exposes_field_hits() {
        let layout = headless_layout(420.0, 520.0);
        let mut overlays = empty_overlays();
        overlays.rdp_credential = Some(CredentialOverlay {
            host: "rdp.example.test".to_string(),
            port: 3389,
            username: "alice".to_string(),
            domain: "ACME".to_string(),
            password_len: 5,
            focus: RdpCredentialField::Password,
        });
        let mut ui = UiState {
            preedit: "xy".to_string(),
            ..Default::default()
        };
        let (scene, hits) = build_rdp_modal_scene(layout, overlays, &mut ui);
        let msg = messages(Lang::En);
        assert!(scene_text(&scene.overlay_texts, msg.rdp_credentials_title));
        assert!(scene_text(&scene.overlay_texts, "rdp.example.test:3389"));
        assert!(scene_text(&scene.overlay_texts, "alice"));
        assert!(scene_text(&scene.overlay_texts, "ACME"));
        assert!(scene_text(&scene.overlay_texts, "•••••••"));
        assert!(scene_text(&scene.overlay_texts, msg.rdp_connect));
        assert!(scene_text(&scene.overlay_texts, msg.rdp_cancel));
        assert!(hits.iter().any(|hit| matches!(
            hit.action,
            HitAction::RdpCredentialField(RdpCredentialField::Username)
        )));
        assert!(hits.iter().any(|hit| matches!(
            hit.action,
            HitAction::RdpCredentialField(RdpCredentialField::Domain)
        )));
        assert!(hits.iter().any(|hit| matches!(
            hit.action,
            HitAction::RdpCredentialField(RdpCredentialField::Password)
        )));
        assert!(hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::RdpCredentialConnect)));
        assert!(hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::RdpCredentialCancel)));
    }

    #[test]
    fn short_screen_credential_modal_keeps_password_field_above_buttons() {
        let mut overlays = empty_overlays();
        overlays.rdp_credential = Some(CredentialOverlay {
            host: "rdp.example.test".to_string(),
            port: 3389,
            username: "alice".to_string(),
            domain: "ACME".to_string(),
            password_len: 5,
            focus: RdpCredentialField::Password,
        });
        let mut ui = UiState::default();
        let (_, hits) = build_rdp_modal_scene(
            headless_layout(800.0, 300.0),
            overlays,
            &mut ui,
        );
        let password = hits
            .iter()
            .find(|hit| {
                matches!(
                    hit.action,
                    HitAction::RdpCredentialField(RdpCredentialField::Password)
                )
            })
            .expect("focused password field must be registered");
        let connect = hits
            .iter()
            .find(|hit| matches!(hit.action, HitAction::RdpCredentialConnect))
            .expect("connect button");
        let cancel = hits
            .iter()
            .find(|hit| matches!(hit.action, HitAction::RdpCredentialCancel))
            .expect("cancel button");
        assert!(password.rect.h > 0.0);
        assert!(
            password.rect.bottom() <= connect.rect.y + 0.01,
            "password field {:?} overlaps connect button {:?}",
            password.rect,
            connect.rect
        );
        assert!(
            password.rect.bottom() <= cancel.rect.y + 0.01,
            "password field {:?} overlaps cancel button {:?}",
            password.rect,
            cancel.rect
        );
        if let Some(clip) = password.clip {
            assert!(password.rect.y >= clip.y - 0.01);
            assert!(password.rect.bottom() <= clip.bottom() + 0.01);
        }
        assert!(connect.rect.intersect(&cancel.rect).is_none());
    }

    #[test]
    fn rdp_active_pane_renders_rdp_keybar_preset_row() {
        let presets = crate::presets();
        let config = Config::defaults(&presets);
        let theme =
            darky_render::theme::resolve_theme(&presets, &config.theme, &config.mode, Some(false))
                .expect("default theme");
        let keybar = crate::KeybarLayout::default_layout();
        let mut layout = headless_layout(400.0, 500.0);
        layout.mobile = true;
        layout.keybar = Rect::new(0.0, 440.0, 400.0, 60.0);
        let mut term = Terminal::new(80, 24, 10);
        term.feed(b"rdp");
        let panes = [PaneView {
            tab_id: 1,
            term: &term,
            rect: layout.term,
            selection: None,
            focused: true,
            broadcast: false,
            flow_paused: false,
            kind: crate::TabKind::RdpSession,
            display: None,
        }];
        let mut ui = UiState::default();
        let mut scene = Scene::new();
        let mut measure = MeasureCache::default();
        let builder = FrameBuilder::new_headless(
            &mut scene,
            &mut measure,
            layout,
            Lang::En,
            &config,
            &presets,
            theme,
            &mut ui,
            &keybar,
            &[],
            0,
            &panes,
            false,
            empty_overlays(),
        );
        builder.build();
        for key in [
            MobileKey::AltTab,
            MobileKey::CtrlAltDel,
            MobileKey::Esc,
            MobileKey::Super,
        ] {
            assert!(
                ui.hits
                    .iter()
                    .any(|hit| matches!(hit.action, HitAction::MobileKey(action) if action == key)),
                "RDP keybar must expose {key:?}"
            );
        }
        // The terminal layout's Shift/Home keys are not part of the RDP row.
        assert!(!ui
            .hits
            .iter()
            .any(|hit| matches!(hit.action, HitAction::MobileKey(MobileKey::Home))));
        assert!(scene_text(&scene.ui_texts, "Alt+Tab"));
        assert!(scene_text(&scene.ui_texts, "Ctrl+Alt+Del"));
    }
