    use super::*;

    #[test]
    fn darky_ssh_config_dropin_keeps_mobile_sessions_alive() {
        for line in [
            "Host *",
            "ServerAliveInterval 30",
            "ServerAliveCountMax 3",
            "TCPKeepAlive yes",
            "ControlMaster auto",
            "ControlPath /tmp/ssh-%C",
            "ControlPersist 60s",
        ] {
            assert!(
                DARKY_SSH_CONFIG.contains(line),
                "missing SSH drop-in directive: {line}"
            );
        }
    }

    #[test]
    fn ssh_argv_emits_mosh_forwards_dynamic_port_and_remote_command() {
        let host = SshHost {
            name: "prod".into(),
            hostname: Some("prod.example.com".into()),
            user: Some("deploy".into()),
            port: Some(2222),
            identity_file: Some("~/.ssh/prod".into()),
            use_mosh: false,
            local_forwards: vec![
                "8080:localhost:80".into(),
                "127.0.0.1:8443:internal:443".into(),
            ],
            dynamic_port: Some(1080),
            remote_command: Some("tmux new-session -A -s darky".into()),
            ..SshHost::default()
        };
        host.validate().expect("valid host");
        assert_eq!(
            host.argv(),
            vec![
                "ssh",
                "-p",
                "2222",
                "-i",
                "~/.ssh/prod",
                "-L",
                "8080:localhost:80",
                "-L",
                "127.0.0.1:8443:internal:443",
                "-D",
                "1080",
                "-t",
                "--",
                "deploy@prod.example.com",
                "tmux new-session -A -s darky",
            ]
        );
        assert_eq!(
            host.sftp_argv(),
            vec![
                "sftp",
                "-P",
                "2222",
                "-i",
                "~/.ssh/prod",
                "--",
                "deploy@prod.example.com",
            ]
        );

        let mut mosh = host.clone();
        mosh.remote_command = None;
        mosh.use_mosh = true;
        assert_eq!(
            mosh.argv(),
            vec![
                "mosh",
                "--ssh=ssh -p 2222 -i ~/.ssh/prod -L 8080:localhost:80 -L 127.0.0.1:8443:internal:443 -D 1080",
                "--",
                "deploy@prod.example.com",
            ]
        );
        mosh.remote_command = Some("tmux new-session -A -s darky".into());
        assert_eq!(
            mosh.argv(),
            vec![
                "mosh",
                "--ssh=ssh -p 2222 -i ~/.ssh/prod -L 8080:localhost:80 -L 127.0.0.1:8443:internal:443 -D 1080",
                "--",
                "deploy@prod.example.com",
                "--",
                "tmux new-session -A -s darky",
            ]
        );
    }

    #[test]
    fn local_forward_specs_support_bracketed_ipv6_hosts() {
        for good in [
            "3389:[::1]:3389",
            "127.0.0.1:3389:[::1]:3389",
            "[::1]:3389:[2001:db8::1]:3389",
        ] {
            assert!(valid_local_forward_spec(good), "expected valid: {good:?}");
        }
        for bad in [
            "[::1:3389:[::1]:3389",
            "[not-ipv6]:3389:host:22",
            "[]:3389:host:22",
            "3389:-bad:3389",
        ] {
            assert!(!valid_local_forward_spec(bad), "expected invalid: {bad:?}");
        }
    }

    #[test]
    fn ssh_host_rejects_injected_flags_control_chars_and_bad_forwards() {
        for bad in [
            "",
            " ",
            "-oProxyCommand=evil",
            "8080:host",
            "0:host:80",
            "65536:host:80",
            "8080:host:0",
            "8080::80",
            "8080:-host:80",
            "8080:host:-80",
            "-1:8080:host:80",
            "127.0.0.1:8080:host:80:extra",
            "8080:host:80\n",
            "8080:host:80\0",
        ] {
            let host = SshHost {
                name: "prod".into(),
                local_forwards: vec![bad.into()],
                ..SshHost::default()
            };
            assert!(
                host.validate().is_err(),
                "forward spec should be rejected: {bad:?}"
            );
        }

        let dirty = SshHost {
            name: "prod".into(),
            hostname: Some("prod\n-oProxyCommand=evil".into()),
            local_forwards: vec![
                "-oProxyCommand=evil".into(),
                "8080:localhost:80".into(),
                "bad:spec".into(),
            ],
            dynamic_port: Some(0),
            remote_command: Some("tmux\nrm -rf /".into()),
            ..SshHost::default()
        };
        assert!(dirty.validate().is_err());
        assert_eq!(
            dirty.argv(),
            vec!["ssh", "-L", "8080:localhost:80", "--", "prod"]
        );
        assert!(!dirty.argv().iter().any(|arg| arg.contains('\n')));

        let leading_dash_target = SshHost {
            name: "-oProxyCommand=evil".into(),
            ..SshHost::default()
        };
        assert!(leading_dash_target.validate().is_err());
        assert_eq!(
            leading_dash_target.argv(),
            vec!["ssh", "--", "-oProxyCommand=evil"]
        );
        assert_eq!(
            leading_dash_target.sftp_argv(),
            vec!["sftp", "--", "-oProxyCommand=evil"]
        );
    }

    #[test]
    fn ssh_host_new_fields_roundtrip_and_default_for_older_json() {
        let host = SshHost {
            name: "agent".into(),
            hostname: Some("agent.example.com".into()),
            user: Some("ops".into()),
            port: Some(2222),
            identity_file: Some("~/.ssh/agent".into()),
            bookmark: true,
            sftp: false,
            use_mosh: true,
            local_forwards: vec!["1080:127.0.0.1:8080".into()],
            dynamic_port: Some(1090),
            remote_command: Some("tmux new-session -A -s darky".into()),
        };
        host.validate().unwrap();
        let json = serde_json::to_string(&host).unwrap();
        let decoded: SshHost = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, host);

        let legacy: SshHost =
            serde_json::from_str(r#"{"name":"old","hostname":"old.example.com"}"#).unwrap();
        assert!(!legacy.use_mosh);
        assert!(legacy.local_forwards.is_empty());
        assert_eq!(legacy.dynamic_port, None);
        assert_eq!(legacy.remote_command, None);
        assert_eq!(legacy.argv(), vec!["ssh", "--", "old.example.com"]);
    }
