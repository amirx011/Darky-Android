    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "darky-app-integrations-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn assert_private_mode(path: &Path) {
        let mode = fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{} must stay mode 0600", path.display());
    }

    #[test]
    fn starship_palette_rewrites_only_palette_line() {
        let text = starship_config_with_palette(None, "darky-purple");
        assert!(text.contains("palette = \"darky-purple\""));
        assert!(!text.contains("palette = \"darky-blue\""));
        assert!(text.contains("[palettes.darky-purple]"));
        let custom = format!("{text}\n[custom]\nkey = \"value\"\n");
        let again = starship_config_with_palette(Some(&custom), "darky-green");
        assert!(again.contains("palette = \"darky-green\""));
        assert!(again.contains("[custom]"));
        assert!(again.contains("key = \"value\""));
    }

    #[test]
    fn starship_palette_inserts_missing_key_and_upgrades_old_config() {
        let with_tables = "[palettes.darky-blue]\nprimary = \"#fff\"\n";
        let fixed = starship_config_with_palette(Some(with_tables), "darky-orange");
        assert!(fixed.contains("palette = \"darky-orange\""));
        assert!(fixed.contains("[palettes.darky-orange]"));
        assert!(fixed.contains("[palettes.darky-blue]"));
        // Old configuration without the Darky palettes falls back to the template.
        let old = "add_newline = true\npalette = \"darky\"\n";
        let upgraded = starship_config_with_palette(Some(old), "darky-green");
        assert!(upgraded.contains("palette = \"darky-green\""));
        assert!(upgraded.contains("[palettes.darky-green]"));
        assert!(!upgraded.contains("palette = \"darky\""));
    }

    #[test]
    fn apply_starship_palette_writes_atomically_with_backup() {
        let dir = temp_dir("starship-apply");
        let path = dir.join("starship.toml");
        let original = starship_config_with_palette(None, "darky-blue");
        fs::write(&path, &original).unwrap();
        apply_starship_palette(&path, "darky-orange").unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("palette = \"darky-orange\""));
        assert_eq!(
            fs::read_to_string(dir.join("starship.toml.darky-backup")).unwrap(),
            original
        );
        assert!(!dir
            .join(format!("starship.toml.{}.darky-tmp", std::process::id()))
            .exists());
        assert!(apply_starship_palette(&path, "bogus").is_err());
        let missing = dir.join("fresh/starship.toml");
        apply_starship_palette(&missing, "darky-blue").unwrap();
        assert!(missing.is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn executable_search_respects_path_order_and_permissions() {
        let dir = temp_dir("find-exe");
        let first = dir.join("first");
        let second = dir.join("second");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        let non_exec = second.join("fish");
        fs::write(&non_exec, "#!/bin/sh\n").unwrap();
        let path_env = format!("{}:{}", first.display(), second.display());
        assert_eq!(find_executable("fish", Some(&path_env), &[]), None);
        let exec = second.join("fish");
        fs::write(&exec, "#!/bin/sh\n").unwrap();
        let mut perms = fs::metadata(&exec).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&exec, perms).unwrap();
        assert_eq!(
            find_executable("fish", Some(&path_env), &[]),
            Some(exec.clone())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_starship_palette_exists_in_the_shipped_template() {
        for palette in STARSHIP_THEMES {
            assert!(
                STARSHIP_TEMPLATE.contains(&format!("[palettes.{palette}]")),
                "missing table for {palette}"
            );
            let text = starship_config_with_palette(None, palette);
            assert!(text.contains(&format!("palette = \"{palette}\"")));
            assert_eq!(
                text.matches("\npalette = ").count() + usize::from(text.starts_with("palette = ")),
                1,
                "exactly one top-level palette for {palette}"
            );
        }
    }

    #[test]
    fn shell_rc_paths_and_starship_init_lines_cover_supported_shells() {
        let home = Path::new("/tmp/example-home");
        assert_eq!(shell_rc_path(home, "bash"), Some(home.join(".bashrc")));
        assert_eq!(shell_rc_path(home, "zsh"), Some(home.join(".zshrc")));
        assert_eq!(
            shell_rc_path(home, "fish"),
            Some(home.join(".config/fish/config.fish"))
        );
        assert_eq!(shell_rc_path(home, "sh"), None);
        assert_eq!(shell_id_from_path("/usr/bin/bash"), Some("bash"));
        assert_eq!(shell_id_from_path("/usr/bin/zsh"), Some("zsh"));
        assert_eq!(shell_id_from_path("/usr/bin/fish"), Some("fish"));
        assert_eq!(shell_id_from_path("fish"), Some("fish"));
        assert_eq!(shell_id_from_path(""), None);
        assert_eq!(shell_id_from_path("/bin/tcsh"), None);
        assert_eq!(
            starship_init_line("bash"),
            Some("eval \"$(starship init bash)\"  # Darky")
        );
        assert_eq!(
            starship_init_line("zsh"),
            Some("eval \"$(starship init zsh)\"  # Darky")
        );
        assert_eq!(
            starship_init_line("fish"),
            Some("starship init fish | source  # Darky")
        );
        assert_eq!(starship_init_line("tcsh"), None);
    }

    #[test]
    fn ensure_starship_init_appends_path_and_init_once() {
        let dir = temp_dir("starship-rc");
        let bashrc = dir.join(".bashrc");
        fs::write(&bashrc, "export EDITOR=nano").unwrap();
        assert!(ensure_starship_init(&bashrc, "bash").unwrap());
        let first = fs::read_to_string(&bashrc).unwrap();
        assert!(first.contains("export EDITOR=nano\n"));
        assert!(first.contains("export PATH=\"$HOME/.local/bin:$PATH\"  # Darky"));
        assert!(first.contains("eval \"$(starship init bash)\"  # Darky"));
        assert!(!ensure_starship_init(&bashrc, "bash").unwrap());
        assert_eq!(fs::read_to_string(&bashrc).unwrap(), first);
        let zshrc = dir.join(".zshrc");
        assert!(ensure_starship_init(&zshrc, "zsh").unwrap());
        let zsh_text = fs::read_to_string(&zshrc).unwrap();
        assert!(zsh_text.contains("eval \"$(starship init zsh)\"  # Darky"));
        assert!(!ensure_starship_init(&zshrc, "zsh").unwrap());
        let fish_config = dir.join(".config/fish/config.fish");
        assert!(ensure_starship_init(&fish_config, "fish").unwrap());
        let fish_text = fs::read_to_string(&fish_config).unwrap();
        assert!(fish_text.contains("fish_add_path --global $HOME/.local/bin  # Darky"));
        assert!(fish_text.contains("starship init fish | source  # Darky"));
        assert!(!ensure_starship_init(&fish_config, "fish").unwrap());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enable_starship_updates_configured_and_login_shells() {
        let dir = temp_dir("starship-enable");
        fs::write(dir.join(".bashrc"), "# bash\n").unwrap();
        let changed =
            enable_starship_for_shells("/usr/bin/bash", Some("/usr/bin/bash"), &dir).unwrap();
        assert_eq!(changed.len(), 1);
        assert!(fs::read_to_string(dir.join(".bashrc"))
            .unwrap()
            .contains("starship init bash"));
        // Same shell twice keeps one set of lines.
        let changed =
            enable_starship_for_shells("/usr/bin/bash", Some("/usr/bin/bash"), &dir).unwrap();
        assert!(changed.is_empty());
        assert!(enable_starship_for_shells("", None, &dir).is_err());
        let zsh_changed =
            enable_starship_for_shells("/usr/bin/zsh", Some("/bin/zsh"), &dir).unwrap();
        assert_eq!(zsh_changed.len(), 1);
        assert!(fs::read_to_string(dir.join(".zshrc"))
            .unwrap()
            .contains("starship init zsh"));
        let fish_changed = enable_starship_for_shells("/usr/bin/fish", None, &dir).unwrap();
        assert_eq!(fish_changed.len(), 1);
        assert!(fs::read_to_string(dir.join(".config/fish/config.fish"))
            .unwrap()
            .contains("starship init fish | source"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn starship_pinned_release_has_verified_guest_checksums() {
        let (arm_url, arm_sha) = starship_pinned_release("aarch64").unwrap();
        assert_eq!(
            arm_url,
            "https://github.com/starship/starship/releases/download/v1.28.0/starship-aarch64-unknown-linux-musl.tar.gz"
        );
        assert_eq!(arm_sha.len(), 64);
        assert!(arm_sha.starts_with("d29296fa"));
        let (x86_url, x86_sha) = starship_pinned_release("x86_64").unwrap();
        assert_eq!(
            x86_url,
            "https://github.com/starship/starship/releases/download/v1.28.0/starship-x86_64-unknown-linux-musl.tar.gz"
        );
        assert_eq!(x86_sha.len(), 64);
        assert!(x86_sha.starts_with("fbb1a6b1"));
        assert!(starship_pinned_release("riscv64").is_none());
        assert_eq!(starship_pinned_release("arm64"), Some((arm_url, arm_sha)));
    }

    #[test]
    fn starship_release_url_maps_supported_arches() {
        assert_eq!(
            starship_release_url("x86_64").unwrap(),
            "https://github.com/starship/starship/releases/latest/download/starship-x86_64-unknown-linux-musl.tar.gz"
        );
        assert!(starship_release_url("aarch64")
            .unwrap()
            .contains("aarch64-unknown-linux-musl"));
        assert!(starship_release_url("armv7l").is_some());
        assert!(starship_release_url("riscv64").is_none());
    }

    #[test]
    fn find_starship_checks_user_local_bin() {
        let dir = temp_dir("starship-find");
        let bin_dir = dir.join(".local/bin");
        fs::create_dir_all(&bin_dir).unwrap();
        let starship = bin_dir.join("starship");
        fs::write(&starship, "#!/bin/sh\nexit 0\n").unwrap();
        let mut perms = fs::metadata(&starship).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&starship, perms).unwrap();
        assert_eq!(
            find_starship_in(Some(""), Some(&dir)),
            Some(starship.clone())
        );
        assert_eq!(
            find_starship_in(Some(""), Some(&dir.join("empty-home"))),
            None
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn starship_palette_upgrades_when_target_table_missing() {
        let old = "[palettes.darky-blue]\nprimary = \"#fff\"\n";
        let fixed = starship_config_with_palette(Some(old), "darky-teal");
        assert!(fixed.contains("palette = \"darky-teal\""));
        assert!(fixed.contains("[palettes.darky-teal]"));
    }

    #[test]
    fn starship_no_space_palette_is_replaced_once() {
        let text =
            STARSHIP_TEMPLATE.replacen("palette = \"darky-blue\"", "palette=\"darky-blue\"", 1);
        let fixed = starship_config_with_palette(Some(&text), "darky-rose");
        assert_eq!(
            fixed.matches("\npalette = ").count() + usize::from(fixed.starts_with("palette = ")),
            1
        );
        assert!(fixed.contains("palette = \"darky-rose\""));
        assert!(!fixed.contains("palette=\"darky-blue\""));
    }

    #[test]
    fn starship_path_check_requires_an_active_path_export() {
        let dir = temp_dir("starship-path-check");
        let rc = dir.join(".bashrc");
        fs::write(&rc, "echo \"$HOME/.local/bin\"\n").unwrap();
        assert!(ensure_starship_init(&rc, "bash").unwrap());
        let text = fs::read_to_string(&rc).unwrap();
        assert!(text.contains("export PATH=\"$HOME/.local/bin:$PATH\"  # Darky"));

        let zshrc = dir.join(".zshrc");
        fs::write(&zshrc, "export PATH=\"$PATH:$HOME/.local/bin\"\n").unwrap();
        assert!(ensure_starship_init(&zshrc, "zsh").unwrap());
        let text = fs::read_to_string(&zshrc).unwrap();
        assert!(!text.contains("export PATH=\"$HOME/.local/bin:$PATH\"  # Darky"));
        assert!(text.contains("starship init zsh"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn commented_starship_init_does_not_block_setup() {
        let dir = temp_dir("starship-commented");
        let rc = dir.join(".bashrc");
        fs::write(
            &rc,
            "# eval \"$(starship init bash)\"\n# export PATH=\"$HOME/.local/bin:$PATH\"\n",
        )
        .unwrap();
        assert!(ensure_starship_init(&rc, "bash").unwrap());
        let text = fs::read_to_string(&rc).unwrap();
        assert!(text.contains("eval \"$(starship init bash)\"  # Darky"));
        assert!(text.contains("export PATH=\"$HOME/.local/bin:$PATH\"  # Darky"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fastfetch_config_uses_compact_mobile_layout() {
        assert!(FASTFETCH_CONFIG.contains("\"logo\": {\n    \"type\": \"small\""));
        assert!(FASTFETCH_CONFIG.contains("\"position\": \"left\""));
        assert!(!FASTFETCH_CONFIG.contains("\"type\": \"none\""));
        assert!(FASTFETCH_CONFIG.contains(
            "\"color\": {\n      \"1\": \"38;2;148;185;248\"\n    }"
        ));
        assert!(FASTFETCH_CONFIG.contains("\"keys\": \"38;2;148;185;248\""));
        assert!(FASTFETCH_CONFIG.contains("\"title\": \"38;2;148;185;248\""));
        assert!(FASTFETCH_CONFIG.contains("\"separator\": \"38;2;197;218;255\""));
        assert!(FASTFETCH_CONFIG.contains("\"separator\": \": \""));
        assert!(FASTFETCH_CONFIG.contains("\"ndigits\": 1"));
        assert!(FASTFETCH_CONFIG.contains("\"type\": \"command\""));
        assert!(FASTFETCH_CONFIG.contains("\"text\": \"uname -r\""));
        assert!(FASTFETCH_CONFIG.contains("\"format\": \"{~0,30}…\""));
        assert!(FASTFETCH_CONFIG.contains(
            "\"type\": \"cpu\",\n      \"format\": \"{name}\""
        ));
        assert!(FASTFETCH_CONFIG.contains(
            "\"format\": \"{size-used} / {size-total} ({size-percentage})\""
        ));
        assert!(FASTFETCH_CONFIG.contains("\"paddingLeft\": 0"));
        assert!(FASTFETCH_CONFIG.contains("\"symbol\": \"circle\""));
        assert!(FASTFETCH_CONFIG.contains("\"modules\""));
        assert!(!FASTFETCH_CONFIG.contains("\"host\""));
        assert!(!FASTFETCH_CONFIG.contains("\"position\": \"top\""));
        assert!(!FASTFETCH_CONFIG.contains("\"paddingLeft\": 2"));
        assert!(!FASTFETCH_CONFIG.contains("\"right\": 2"));
    }

    #[test]
    fn fastfetch_config_parses_as_schema_valid_left_logo_json() {
        let value: serde_json::Value =
            serde_json::from_str(FASTFETCH_CONFIG).expect("fastfetch config must be valid JSON");
        assert_eq!(value["logo"]["type"], "small");
        assert_eq!(value["logo"]["position"], "left");
        assert_eq!(value["logo"]["padding"]["left"], 1);
        assert_eq!(value["logo"]["padding"]["right"], 1);
        assert_eq!(value["logo"]["padding"]["top"], 0);
        assert_eq!(value["logo"]["color"]["1"], "38;2;148;185;248");
        assert_eq!(value["display"]["separator"], ": ");
        assert_eq!(value["display"]["color"]["keys"], "38;2;148;185;248");
        assert_eq!(value["display"]["color"]["title"], "38;2;148;185;248");
        assert_eq!(value["display"]["color"]["separator"], "38;2;197;218;255");

        let modules = value["modules"].as_array().expect("modules array");
        assert!(!modules.iter().any(|module| module == "host"));
        assert!(modules.iter().any(|module| {
            module.get("type").and_then(|kind| kind.as_str()) == Some("command")
                && module.get("text").and_then(|text| text.as_str()) == Some("uname -r")
        }));
        assert!(modules.iter().any(|module| {
            module.get("type").and_then(|kind| kind.as_str()) == Some("disk")
                && module.get("format").and_then(|format| format.as_str())
                    == Some("{size-used} / {size-total} ({size-percentage})")
        }));

        for (accent, secondary) in [("#5FE0D0", "#A9F3E8"), ("#E95420", "#FFB489")] {
            let themed: serde_json::Value =
                serde_json::from_str(&fastfetch_config_for(accent, secondary))
                    .expect("themed config must be valid JSON");
            assert_eq!(themed["logo"]["position"], "left");
            assert!(!themed.to_string().contains(accent));
            assert!(!themed.to_string().contains(secondary));
        }
    }

    #[test]
    fn fastfetch_config_tracks_theme_colors() {
        let teal = fastfetch_config_for("#5fe0d0", "#a9f3e8");
        assert!(teal.contains("\"1\": \"38;2;95;224;208\""));
        assert!(teal.contains("\"keys\": \"38;2;95;224;208\""));
        assert!(teal.contains("\"title\": \"38;2;95;224;208\""));
        assert!(teal.contains("\"separator\": \"38;2;169;243;232\""));
        assert!(!teal.contains("38;2;148;185;248"));
        assert!(!teal.contains("38;2;197;218;255"));

        let fallback = fastfetch_config_for("bad", "also-bad");
        assert_eq!(fallback, FASTFETCH_CONFIG);
    }

    #[test]
    fn fastfetch_config_sync_updates_only_managed_files() {
        let dir = temp_dir("fastfetch-sync");
        let path = dir.join(".config/fastfetch/config.jsonc");

        // Missing file gets the active theme.
        assert!(sync_fastfetch_config_at(&path, "#E95420", "#FFB489").unwrap());
        assert_private_mode(&path);
        let orange = fs::read_to_string(&path).unwrap();
        assert_eq!(orange, fastfetch_config_for("#E95420", "#FFB489"));
        assert!(!sync_fastfetch_config_at(&path, "#E95420", "#FFB489").unwrap());

        // A generated file follows later theme changes.
        assert!(sync_fastfetch_config_at(&path, "#BD93F9", "#D6ACFF").unwrap());
        assert_private_mode(&path);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            fastfetch_config_for("#BD93F9", "#D6ACFF")
        );
        // Seeding default blue must not clobber a generated theme config.
        assert!(!seed_fastfetch_config_at(&path).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), fastfetch_config_for("#BD93F9", "#D6ACFF"));

        // Untouched legacy defaults are migrated by sync too.
        fs::write(&path, FASTFETCH_LEGACY_CONFIGS[0]).unwrap();
        assert!(sync_fastfetch_config_at(&path, "#5FE0D0", "#A9F3E8").unwrap());
        assert_private_mode(&path);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            fastfetch_config_for("#5FE0D0", "#A9F3E8")
        );

        // Custom and empty files are preserved.
        let custom = "{\"logo\": {\"type\": \"none\"}}\n";
        fs::write(&path, custom).unwrap();
        assert!(!sync_fastfetch_config_at(&path, "#9DD6A4", "#C5F0C8").unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), custom);

        fs::write(&path, "").unwrap();
        assert!(!sync_fastfetch_config_at(&path, "#9DD6A4", "#C5F0C8").unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fastfetch_config_seeds_only_when_missing() {
        let dir = temp_dir("fastfetch-seed");
        let path = dir.join(".config/fastfetch/config.jsonc");
        assert!(!path.exists());

        assert!(seed_fastfetch_config_at(&path).unwrap());
        assert_private_mode(&path);
        assert_eq!(fs::read_to_string(&path).unwrap(), FASTFETCH_CONFIG);
        assert!(!seed_fastfetch_config_at(&path).unwrap());

        let custom = "{\"logo\": {\"type\": \"none\"}}\n";
        fs::write(&path, custom).unwrap();
        assert!(!seed_fastfetch_config_at(&path).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), custom);

        fs::write(&path, "").unwrap();
        assert!(!seed_fastfetch_config_at(&path).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fastfetch_config_migrates_only_untouched_legacy_defaults() {
        let dir = temp_dir("fastfetch-migrate");
        let path = dir.join(".config/fastfetch/config.jsonc");

        for legacy in FASTFETCH_LEGACY_CONFIGS {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, legacy).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(seed_fastfetch_config_at(&path).unwrap());
            assert_private_mode(&path);
            assert_eq!(fs::read_to_string(&path).unwrap(), FASTFETCH_CONFIG);
        }

        // A single edit to an old default keeps the user's file intact.
        let edited = FASTFETCH_LEGACY_CONFIGS[1].replace("paddingLeft\": 2", "paddingLeft\": 4");
        fs::write(&path, &edited).unwrap();
        assert!(!seed_fastfetch_config_at(&path).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);

        let _ = fs::remove_dir_all(&dir);
    }
