    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn temp_paths(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir()
            .join("darky-cli-tests")
            .join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        (dir.join("snippets.json"), dir.join("ssh_config"))
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn add_list_command_remove_and_sftp() {
        let (snippets_file, ssh_config) = temp_paths("bookmarks");
        let add = dispatch_cli(
            &args(&[
                "ssh",
                "add",
                "prod",
                "--hostname",
                "prod.example.com",
                "--user",
                "deploy",
                "--port",
                "2222",
                "--identity",
                "~/.ssh/prod",
                "--sftp",
            ]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(add.code, 0, "{}", add.stderr);
        let listed =
            dispatch_cli(&args(&["ssh", "list"]), &snippets_file, Some(&ssh_config)).unwrap();
        assert!(listed
            .stdout
            .contains("prod\tdeploy@prod.example.com port=2222 sftp bookmark"));
        let command = dispatch_cli(
            &args(&["ssh", "command", "prod"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(
            command.stdout,
            "sftp -P 2222 -i ~/.ssh/prod -- deploy@prod.example.com\n"
        );
        let connect = dispatch_cli(
            &args(&["ssh", "connect", "prod"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(
            connect.launch.unwrap(),
            vec![
                "sftp",
                "-P",
                "2222",
                "-i",
                "~/.ssh/prod",
                "--",
                "deploy@prod.example.com"
            ]
        );
        let remove = dispatch_cli(
            &args(&["ssh", "remove", "prod"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(remove.code, 0);
        assert!(
            dispatch_cli(
                &args(&["ssh", "command", "prod"]),
                &snippets_file,
                Some(&ssh_config)
            )
            .unwrap()
            .code
                != 0
        );
        let _ = fs::remove_dir_all(snippets_file.parent().unwrap());
    }

    #[test]
    fn import_reads_concrete_ssh_config_hosts() {
        let (snippets_file, ssh_config) = temp_paths("import");
        fs::write(
            &ssh_config,
            "Host *\n  User nobody\nHost stage\n  HostName stage.example.com\n  User ops\n  Port 2200\n",
        )
        .unwrap();
        let imported = dispatch_cli(
            &args(&["sftp", "import", ssh_config.to_str().unwrap()]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(imported.code, 0, "{}", imported.stderr);
        assert!(imported.stdout.contains("imported 1 host"));
        let command = dispatch_cli(
            &args(&["sftp", "command", "stage"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(command.stdout, "sftp -P 2200 -- ops@stage.example.com\n");
        let data = snippets::load_snippets_from(&snippets_file);
        assert_eq!(data.ssh_hosts.len(), 1);
        assert!(data.ssh_hosts[0].bookmark);
        let _ = fs::remove_dir_all(snippets_file.parent().unwrap());
    }

    #[test]
    fn add_reports_updated_non_last_bookmark() {
        let (snippets_file, ssh_config) = temp_paths("update-bookmark");
        let first = dispatch_cli(
            &args(&["ssh", "add", "alpha", "--hostname", "alpha.example.com"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(first.code, 0, "{}", first.stderr);
        assert_eq!(first.stdout, "saved bookmark alpha\n");
        let second = dispatch_cli(
            &args(&["ssh", "add", "beta", "--hostname", "beta.example.com"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(second.code, 0, "{}", second.stderr);
        let updated = dispatch_cli(
            &args(&["sftp", "add", "alpha", "--hostname", "alpha2.example.com"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(updated.code, 0, "{}", updated.stderr);
        assert_eq!(updated.stdout, "saved bookmark alpha\n");
        let listed =
            dispatch_cli(&args(&["ssh", "list"]), &snippets_file, Some(&ssh_config)).unwrap();
        assert!(listed
            .stdout
            .contains("alpha\talpha2.example.com sftp bookmark"));
        let data = snippets::load_snippets_from(&snippets_file);
        assert_eq!(data.ssh_hosts.len(), 2);
        let _ = fs::remove_dir_all(snippets_file.parent().unwrap());
    }

    #[test]
    fn add_command_supports_mosh_forwards_tunnel_and_remote_command() {
        let (snippets_file, ssh_config) = temp_paths("agent-forward");
        let add = dispatch_cli(
            &args(&[
                "ssh",
                "add",
                "agent",
                "--hostname",
                "agent.example.com",
                "--user",
                "ops",
                "--port",
                "2222",
                "--identity",
                "~/.ssh/agent",
                "--mosh",
                "--local-forward",
                "8080:127.0.0.1:8080",
                "-L",
                "127.0.0.1:8443:localhost:443",
                "--dynamic-port",
                "1080",
                "--remote-command",
                "tmux new-session -A -s darky",
            ]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(add.code, 0, "{}", add.stderr);
        let data = snippets::load_snippets_from(&snippets_file);
        let host = &data.ssh_hosts[0];
        assert!(host.use_mosh);
        assert_eq!(
            host.local_forwards,
            vec![
                "8080:127.0.0.1:8080".to_string(),
                "127.0.0.1:8443:localhost:443".to_string()
            ]
        );
        assert_eq!(host.dynamic_port, Some(1080));
        assert_eq!(
            host.remote_command.as_deref(),
            Some("tmux new-session -A -s darky")
        );
        let command = dispatch_cli(
            &args(&["ssh", "command", "agent"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(command.code, 0, "{}", command.stderr);
        assert!(command.stdout.starts_with("mosh "));
        assert!(command.stdout.contains("--ssh="));
        assert!(command.stdout.contains("-L 8080:127.0.0.1:8080"));
        assert!(command.stdout.contains("-D 1080"));
        let listed =
            dispatch_cli(&args(&["ssh", "list"]), &snippets_file, Some(&ssh_config)).unwrap();
        assert!(listed.stdout.contains("mosh bookmark"));

        let bad = dispatch_cli(
            &args(&[
                "ssh",
                "add",
                "bad",
                "--local-forward",
                "-oProxyCommand=evil",
            ]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_ne!(bad.code, 0);
        assert!(bad.stderr.contains("invalid local forward"));
        let _ = fs::remove_dir_all(snippets_file.parent().unwrap());
    }

    #[test]
    fn rdp_add_list_connect_and_remove() {
        let (snippets_file, ssh_config) = temp_paths("rdp-bookmarks");
        let jump = dispatch_cli(
            &args(&[
                "ssh",
                "add",
                "jump",
                "--hostname",
                "jump.example.com",
                "--user",
                "ops",
                "--port",
                "2222",
            ]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(jump.code, 0, "{}", jump.stderr);

        let add = dispatch_cli(
            &args(&[
                "rdp",
                "add",
                "lab",
                "--hostname",
                "10.0.0.20",
                "--user",
                "alice",
                "--domain",
                "ACME",
                "--port",
                "3390",
                "--width",
                "1600",
                "--height",
                "900",
                "--clipboard",
                "--ssh",
                "jump",
                "--ssh-local-port",
                "13389",
                "--ssh-remote-host",
                "internal-rdp",
            ]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(add.code, 0, "{}", add.stderr);
        assert_eq!(add.stdout, "saved RDP bookmark lab\n");

        let data = snippets::load_snippets_from(&snippets_file);
        let host = &data.rdp_hosts[0];
        assert_eq!(host.name, "lab");
        assert_eq!(host.hostname.as_deref(), Some("10.0.0.20"));
        assert_eq!(host.username.as_deref(), Some("alice"));
        assert_eq!(host.domain.as_deref(), Some("ACME"));
        assert_eq!(host.port, Some(3390));
        assert_eq!(host.width, Some(1600));
        assert_eq!(host.height, Some(900));
        assert!(host.clipboard.enabled());
        assert_eq!(host.ssh_host.as_deref(), Some("jump"));
        assert_eq!(host.ssh_local_port, Some(13389));
        assert_eq!(host.ssh_remote_host.as_deref(), Some("internal-rdp"));

        let listed = dispatch_cli(
            &args(&["rdp", "list"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(listed.code, 0, "{}", listed.stderr);
        assert_eq!(
            listed.stdout,
            "lab\talice@10.0.0.20 port=3390 domain=ACME clipboard ssh=jump:13389\n"
        );

        let connect = dispatch_cli(
            &args(&["rdp", "connect", "lab"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(connect.code, 0, "{}", connect.stderr);
        assert_eq!(connect.desktop_rdp.as_deref(), Some("lab"));
        assert!(connect.launch.is_none());

        let remove = dispatch_cli(
            &args(&["rdp", "remove", "lab"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(remove.code, 0, "{}", remove.stderr);
        let listed = dispatch_cli(
            &args(&["rdp", "list"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert!(listed.stdout.is_empty());
        let missing = dispatch_cli(
            &args(&["rdp", "connect", "lab"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_ne!(missing.code, 0);
        let _ = fs::remove_dir_all(snippets_file.parent().unwrap());
    }

    #[test]
    fn rdp_cli_validates_tunnel_hosts_and_unsafe_options() {
        let (snippets_file, ssh_config) = temp_paths("rdp-validation");
        let add = dispatch_cli(
            &args(&[
                "rdp",
                "add",
                "tunneled",
                "--hostname",
                "10.0.0.30",
                "--ssh",
                "jump",
            ]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(add.code, 0, "{}", add.stderr);
        let connect = dispatch_cli(
            &args(&["rdp", "connect", "tunneled"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_ne!(connect.code, 0);
        assert!(connect.stderr.contains("unknown SSH host for RDP tunnel"));

        // Once the SSH bookmark exists, an unset local port is allowed and
        // allocated ephemerally when the app opens the tunnel.
        let jump = dispatch_cli(
            &args(&["ssh", "add", "jump", "--hostname", "jump.example.com"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(jump.code, 0, "{}", jump.stderr);
        let connect = dispatch_cli(
            &args(&["rdp", "connect", "tunneled"]),
            &snippets_file,
            Some(&ssh_config),
        )
        .unwrap();
        assert_eq!(connect.code, 0, "{}", connect.stderr);
        assert_eq!(connect.desktop_rdp.as_deref(), Some("tunneled"));

        for bad in [
            vec!["rdp", "add", "evil", "--hostname", "-oProxyCommand=evil"],
            vec!["rdp", "add", "evil", "--ssh", "-oProxyCommand=evil"],
            vec!["rdp", "add", "evil", "--ssh-local-port", "0"],
            vec!["rdp", "add", "evil", "--port", "0"],
            vec!["rdp", "add", "evil", "--width", "0"],
        ] {
            let outcome =
                dispatch_cli(&args(&bad), &snippets_file, Some(&ssh_config)).unwrap();
            assert_ne!(outcome.code, 0, "accepted unsafe args {bad:?}");
        }
        let help = dispatch_cli(&args(&["rdp", "help"]), &snippets_file, Some(&ssh_config))
            .unwrap();
        assert_eq!(help.code, 0);
        assert!(help.stdout.contains("rdp list"));
        let _ = fs::remove_dir_all(snippets_file.parent().unwrap());
    }

    #[test]
    fn unknown_first_argument_defers_to_desktop() {
        assert!(dispatch_cli(&args(&["--version"]), Path::new("/tmp/nope"), None).is_none());
        assert!(dispatch_cli(&[], Path::new("/tmp/nope"), None).is_none());
    }
