    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "darky-icons-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_kde_and_gtk_theme_settings() {
        let kde = "[General]\nColorScheme=BreezeDark\n\n[Icons]\nTheme=Papirus-Dark\n";
        assert_eq!(parse_kde_icon_theme(kde).as_deref(), Some("Papirus-Dark"));
        assert_eq!(parse_kde_icon_theme("[General]\nTheme=Nope\n"), None);
        let gtk = "[Settings]\ngtk-icon-theme-name=Adwaita\n";
        assert_eq!(parse_gtk_icon_theme(gtk).as_deref(), Some("Adwaita"));
    }

    #[test]
    fn follows_theme_inheritance_and_prefers_svg_actions() {
        let root = temp_dir("inherit");
        let data_home = root.join("data");
        let base = data_home.join("icons");
        let child = base.join("custom");
        let parent = base.join("parent");
        std::fs::create_dir_all(child.join("22x22/actions")).unwrap();
        std::fs::create_dir_all(parent.join("22x22/actions")).unwrap();
        std::fs::write(
            child.join("index.theme"),
            "[Icon Theme]\nName=Custom\nInherits=parent,hicolor\nDirectories=22x22/actions\n",
        )
        .unwrap();
        std::fs::write(parent.join("index.theme"), "[Icon Theme]\nName=Parent\n").unwrap();
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="22" height="22" viewBox="0 0 22 22"><g transform="translate(3,3)"><path style="fill:currentColor" d="M 5,10 L 5,12 L 11,12 L 11,10 Z"/></g></svg>"##;
        std::fs::write(child.join("22x22/actions/window-minimize.svg"), svg).unwrap();
        std::fs::write(parent.join("22x22/actions/window-close.svg"), svg).unwrap();
        let dirs = vec![base];
        let chain = theme_chain(&dirs, "custom");
        assert_eq!(chain, vec!["custom", "parent", "hicolor"]);
        assert_eq!(
            find_icon(&dirs, &chain, "window-minimize"),
            Some(child.join("22x22/actions/window-minimize.svg"))
        );
        assert_eq!(
            find_icon(&dirs, &chain, "window-close"),
            Some(parent.join("22x22/actions/window-close.svg"))
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn renders_monochrome_svg_and_tints_hover_variants() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="22" height="22" viewBox="0 0 22 22"><defs><style>.ColorScheme-Text { color:#dfdfdf; }</style></defs><path style="fill:currentColor" d="M 5,10 L 5,12 L 11,12 L 11,10 Z"/></svg>"##;
        let resolved = resolve_current_color(svg);
        assert!(resolved.contains("#dfdfdf"));
        assert!(!resolved.contains("currentColor"));
        let (w, h, pixels) = rasterize_svg(&resolved, None, 32).unwrap();
        assert_eq!((w, h), (32, 32));
        assert!(detect_monochrome(&pixels));
        let source = SourceIcon {
            width: w,
            height: h,
            pixels,
            monochrome: true,
        };
        let normal = source.image(WIN_MIN_ID, [10, 20, 30], false, 1);
        let hover = source.image(WIN_MIN_HOVER_ID, [200, 210, 220], true, 1);
        let opaque = normal
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .find(|px| px[3] > 200)
            .expect("opaque pixel");
        assert_eq!(&opaque[..3], &[10, 20, 30]);
        let hover_px = hover
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .find(|px| px[3] > 200)
            .expect("opaque hover pixel");
        assert_eq!(&hover_px[..3], &[200, 210, 220]);
    }

    #[test]
    fn parses_kwin_decoration_settings() {
        let rc = "[org.kde.kdecoration2]\nlibrary=org.kde.vinyl\ntheme=Vinyl\n";
        assert_eq!(
            parse_kwin_decoration(rc),
            Some(KdeDecoration {
                library: "org.kde.vinyl".to_string(),
                theme: "Vinyl".to_string(),
            })
        );
        let rc3 = "[org.kde.kdecoration3]\nlibrary=org.kde.aurorae\ntheme=Materia\n";
        assert_eq!(
            parse_kwin_decoration(rc3),
            Some(KdeDecoration {
                library: "org.kde.aurorae".to_string(),
                theme: "Materia".to_string(),
            })
        );
        assert_eq!(parse_kwin_decoration("[Other]\nlibrary=x\n"), None);
    }

    #[test]
    fn loads_aurorae_button_assets() {
        let root = temp_dir("aurorae");
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="22" height="22" viewBox="0 0 22 22"><path fill="#ffffff" d="M 5,10 L 5,12 L 11,12 L 11,10 Z"/></svg>"##;
        std::fs::write(root.join("minimize.svg"), svg).unwrap();
        std::fs::write(root.join("maximize.svg"), svg).unwrap();
        std::fs::write(root.join("close.svg"), svg).unwrap();
        let sources = WindowIconSources::load_aurorae(&root).expect("aurorae assets");
        assert_eq!(
            sources.availability(),
            ICON_FLAG_MIN | ICON_FLAG_MAX | ICON_FLAG_RESTORE | ICON_FLAG_CLOSE
        );
        let empty = temp_dir("aurorae-empty");
        assert!(WindowIconSources::load_aurorae(&empty).is_none());
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(empty);
    }

    #[test]
    fn does_not_tint_multicolour_icons() {
        let pixels = vec![
            255, 0, 0, 255, // red
            0, 0, 255, 255, // blue
        ];
        assert!(!detect_monochrome(&pixels));
        let source = SourceIcon {
            width: 2,
            height: 1,
            pixels,
            monochrome: false,
        };
        let image = source.image(WIN_CLOSE_ID, [1, 2, 3], false, 1);
        assert_eq!(&image.pixels[..4], &[255, 0, 0, 255]);
    }
