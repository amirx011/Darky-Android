    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join("darky-snippets-tests")
            .join(format!("{name}-{}.json", std::process::id()))
    }

    #[test]
    fn snippets_roundtrip_and_accept_plain_array() {
        let path = temp_path("roundtrip");
        let _ = fs::remove_file(&path);
        let mut stage = Snippet::new("Deploy", "ops", "make deploy");
        stage.auto_enter = false;
        let data = SnippetsFile {
            snippets: vec![
                stage.clone(),
                Snippet::new("Git status", "git", "git status"),
            ],
            ssh_hosts: vec![SshHost {
                name: "prod".into(),
                hostname: Some("prod.example.com".into()),
                user: Some("deploy".into()),
                port: Some(2222),
                identity_file: Some("~/.ssh/prod".into()),
                bookmark: true,
                sftp: false,
                use_mosh: false,
                local_forwards: Vec::new(),
                dynamic_port: None,
                remote_command: None,
            }],
            rdp_hosts: vec![RdpHost {
                name: "win".into(),
                hostname: Some("win.example.com".into()),
                port: Some(3389),
                username: Some("Administrator".into()),
                domain: Some("CORP".into()),
                width: Some(1920),
                height: Some(1080),
                dynamic_resize: true,
                clipboard: RdpClipboardPolicy::Enabled,
                ssh_host: Some("prod".into()),
                ssh_local_port: Some(13389),
                ssh_remote_host: Some("10.0.0.20".into()),
            }],
        };
        save_snippets_to(&path, &data).unwrap();
        let loaded = load_snippets_from(&path);
        assert_eq!(loaded, data);
        assert!(!loaded.snippets[0].auto_enter);
        assert_eq!(
            loaded.ssh_hosts[0].command(),
            "ssh -p 2222 -i ~/.ssh/prod -- deploy@prod.example.com"
        );

        fs::write(
            &path,
            r#"[{"name":"ls","command":"ls -la"},{"name":"","command":"nope"},{"name":"bad"}]"#,
        )
        .unwrap();
        let from_array = load_snippets_from(&path);
        assert_eq!(from_array.snippets.len(), 1);
        assert_eq!(from_array.snippets[0].name, "ls");
        assert!(from_array.snippets[0].auto_enter);
        let _ = fs::remove_file(&path);
        assert!(load_snippets_from(&path).snippets.is_empty());
    }

    #[test]
    fn snippets_object_skips_invalid_entries_individually_and_backs_up_corrupt() {
        let path = temp_path("partial");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut backup = path.as_os_str().to_os_string();
        backup.push(".darky-backup");
        let backup = PathBuf::from(backup);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(&backup);

        fs::write(
            &path,
            r#"{
                "snippets": [
                    {"name":"ok","command":"echo ok"},
                    {"name":"","command":"drop me"},
                    {"name":"bad","command":7}
                ],
                "sshHosts": [
                    {"name":"prod","hostname":"prod.example.com","port":"nope"},
                    {"name":"files","hostname":"files.example.com","sftp":true}
                ]
            }"#,
        )
        .unwrap();
        let loaded = load_snippets_from(&path);
        assert_eq!(loaded.snippets.len(), 1);
        assert_eq!(loaded.snippets[0].name, "ok");
        assert_eq!(loaded.ssh_hosts.len(), 1);
        assert_eq!(loaded.ssh_hosts[0].name, "files");
        assert!(loaded.ssh_hosts[0].sftp);

        // A corrupt whole file still loads empty, but is preserved before a
        // later save can overwrite it.
        fs::write(&path, "not json").unwrap();
        assert_eq!(load_snippets_from(&path), SnippetsFile::default());
        assert_eq!(fs::read_to_string(&backup).unwrap(), "not json");

        save_snippets_to(&path, &loaded).unwrap();
        assert_eq!(load_snippets_from(&path), loaded);
        let tmp = crate::config::temp_path_for(&path);
        assert!(!tmp.exists());
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(&backup);
    }

    #[test]
    fn ssh_config_parses_concrete_hosts_and_skips_wildcards() {
        let raw = r#"
            # global comment
            Host *
                User fallback
                IdentityFile ~/.ssh/id_ed25519

            Host prod web-1
                HostName prod.example.com
                User deploy
                Port 2200

            Host staging
                Hostname stage.example.com
                IdentityFile ~/.ssh/stage

            Host !excluded *.internal
                User nobody
        "#;
        let hosts = parse_ssh_config(raw);
        let names: Vec<&str> = hosts.iter().map(|h| h.name.as_str()).collect();
        assert_eq!(names, vec!["prod", "web-1", "staging"]);
        assert_eq!(hosts[0].hostname.as_deref(), Some("prod.example.com"));
        assert_eq!(hosts[0].user.as_deref(), Some("deploy"));
        assert_eq!(hosts[0].port, Some(2200));
        assert_eq!(hosts[1].command(), "ssh -p 2200 -- deploy@prod.example.com");
        assert_eq!(
            hosts[2].command(),
            "ssh -i ~/.ssh/stage -- stage.example.com"
        );
        assert!(hosts.iter().all(|h| !h.bookmark));
    }

    #[test]
    fn ssh_config_accepts_equals_and_keeps_first_value() {
        let raw = r#"
            Host=prod
                HostName=first.example.com
                HostName second.example.com
                User=deploy
                User other
                Port=2200
                Port=2222
                IdentityFile=~/.ssh/first
                IdentityFile ~/.ssh/second

            Host prod
                HostName duplicate.example.com
                User duplicate
                IdentityFile ~/.ssh/duplicate
        "#;
        let hosts = parse_ssh_config(raw);
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].name, "prod");
        assert_eq!(hosts[0].hostname.as_deref(), Some("first.example.com"));
        assert_eq!(hosts[0].user.as_deref(), Some("deploy"));
        assert_eq!(hosts[0].port, Some(2200));
        assert_eq!(hosts[0].identity_file.as_deref(), Some("~/.ssh/first"));

        let spaced = parse_ssh_config(
            "Host spaced\n  HostName = host.example.com\n  User = ops\n  Port = 2022\n",
        );
        assert_eq!(spaced.len(), 1);
        assert_eq!(spaced[0].hostname.as_deref(), Some("host.example.com"));
        assert_eq!(spaced[0].user.as_deref(), Some("ops"));
        assert_eq!(spaced[0].port, Some(2022));
    }

    #[test]
    fn ssh_config_strips_inline_comments_but_keeps_quoted_hashes() {
        let raw = r#"
            Host prod # trailing comment
                HostName "prod#1.example.com" # hostname comment
                User deploy#ignored
                IdentityFile "~/.ssh/key#1" # key comment
                Port 2222 # port comment
            Host single-quoted
                HostName 'sq#host.example.com' # comment
                IdentityFile '~/.ssh/it#s key'
        "#;
        let hosts = parse_ssh_config(raw);
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].name, "prod");
        assert_eq!(hosts[0].hostname.as_deref(), Some("prod#1.example.com"));
        assert_eq!(hosts[0].user.as_deref(), Some("deploy"));
        assert_eq!(hosts[0].identity_file.as_deref(), Some("~/.ssh/key#1"));
        assert_eq!(hosts[0].port, Some(2222));
        assert_eq!(
            hosts[1].hostname.as_deref(),
            Some("sq#host.example.com")
        );
        assert_eq!(hosts[1].identity_file.as_deref(), Some("~/.ssh/it#s key"));
    }

    #[test]
    fn ssh_config_follows_local_includes_with_depth_and_cycle_limits() {
        let dir = std::env::temp_dir().join(format!(
            "darky-ssh-include-tests-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("conf.d")).unwrap();

        fs::write(
            dir.join("config"),
            r#"
                Include conf.d/*.conf # wildcard include
                Include missing.conf
                Host root
                    HostName root.example.com
            "#,
        )
        .unwrap();
        fs::write(
            dir.join("conf.d/10-prod.conf"),
            r#"
                Host prod
                    HostName "prod#internal.example.com"
                    User deploy
            "#,
        )
        .unwrap();
        fs::write(
            dir.join("conf.d/20-cycle.conf"),
            r#"
                Include config
                Include 20-cycle.conf
                Host cycle-target
                    HostName cycle.example.com
            "#,
        )
        .unwrap();
        // Build an include chain deeper than MAX_SSH_INCLUDE_DEPTH.
        fs::write(
            dir.join("level1.conf"),
            "Include level2.conf\nHost level1\n  HostName one.example.com\n",
        )
        .unwrap();
        fs::write(
            dir.join("level2.conf"),
            "Include level3.conf\nHost level2\n  HostName two.example.com\n",
        )
        .unwrap();
        fs::write(
            dir.join("level3.conf"),
            "Include level4.conf\nHost level3\n  HostName three.example.com\n",
        )
        .unwrap();
        fs::write(
            dir.join("level4.conf"),
            "Include level5.conf\nHost level4\n  HostName four.example.com\n",
        )
        .unwrap();
        fs::write(
            dir.join("level5.conf"),
            "Host level5\n  HostName five.example.com\n",
        )
        .unwrap();
        // Include the chain from a second config so depth starts at the root.
        fs::write(dir.join("deep-root"), "Include level1.conf\nHost deep-root\n").unwrap();

        let hosts = parse_ssh_config_file(&dir.join("config"));
        let names: Vec<&str> = hosts.iter().map(|host| host.name.as_str()).collect();
        assert!(names.contains(&"root"));
        assert!(names.contains(&"prod"));
        assert!(names.contains(&"cycle-target"));
        let prod = hosts.iter().find(|host| host.name == "prod").unwrap();
        assert_eq!(prod.hostname.as_deref(), Some("prod#internal.example.com"));
        assert_eq!(prod.user.as_deref(), Some("deploy"));
        assert_eq!(
            hosts
                .iter()
                .filter(|host| host.name == "prod")
                .count(),
            1,
            "cyclic includes must terminate without duplicating hosts"
        );

        let deep = parse_ssh_config_file(&dir.join("deep-root"));
        let deep_names: Vec<&str> = deep.iter().map(|host| host.name.as_str()).collect();
        assert!(deep_names.contains(&"deep-root"));
        assert!(deep_names.contains(&"level1"));
        assert!(deep_names.contains(&"level4"));
        assert!(
            !deep_names.contains(&"level5"),
            "includes beyond MAX_SSH_INCLUDE_DEPTH must be ignored"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ssh_include_expands_wildcard_directories_for_final_files() {
        let dir = std::env::temp_dir().join(format!(
            "darky-ssh-include-dir-tests-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        for sub in ["a", "b"] {
            fs::create_dir_all(dir.join("conf.d").join(sub)).unwrap();
            fs::write(
                dir.join("conf.d").join(sub).join("hosts.conf"),
                format!("Host host-{sub}\n  HostName {sub}.example.com\n"),
            )
            .unwrap();
        }
        let config = dir.join("config");
        fs::write(&config, "Include conf.d/*/hosts.conf\n").unwrap();
        let hosts = parse_ssh_config_file(&config);
        let names: Vec<&str> = hosts.iter().map(|host| host.name.as_str()).collect();
        assert!(names.contains(&"host-a"), "names: {names:?}");
        assert!(names.contains(&"host-b"), "names: {names:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ssh_argv_terminates_options_before_target() {
        let host = SshHost {
            name: "-oProxyCommand=evil".into(),
            ..SshHost::default()
        };
        assert_eq!(host.argv(), vec!["ssh", "--", "-oProxyCommand=evil"]);
        assert_eq!(host.sftp_argv(), vec!["sftp", "--", "-oProxyCommand=evil"]);
    }

    #[test]
    fn sftp_argv_uses_uppercase_port_flag() {
        let host = SshHost {
            name: "files".into(),
            hostname: Some("files.example.com".into()),
            user: Some("ops".into()),
            port: Some(2222),
            identity_file: Some("~/.ssh/files".into()),
            bookmark: true,
            sftp: true,
            ..SshHost::default()
        };
        assert_eq!(
            host.sftp_argv(),
            vec![
                "sftp",
                "-P",
                "2222",
                "-i",
                "~/.ssh/files",
                "--",
                "ops@files.example.com"
            ]
        );
        assert_eq!(
            host.sftp_command(),
            "sftp -P 2222 -i ~/.ssh/files -- ops@files.example.com"
        );
        assert!(host
            .argv()
            .starts_with(&["ssh".to_string(), "-p".to_string()]));
    }
