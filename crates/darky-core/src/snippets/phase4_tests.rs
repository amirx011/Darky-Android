    use super::*;

    #[test]
    fn rdp_host_defaults_roundtrip_and_backward_compatible() {
        let legacy: RdpHost =
            serde_json::from_str(r#"{"name":"desktop","hostname":"rdp.example.com"}"#).unwrap();
        assert_eq!(legacy.effective_port(), 3389);
        assert_eq!(legacy.desktop_size(), (1280, 800));
        assert!(legacy.dynamic_resize);
        assert_eq!(legacy.clipboard, RdpClipboardPolicy::Disabled);
        assert_eq!(legacy.connect_endpoint(), ("rdp.example.com".into(), 3389));
        legacy.validate().unwrap();

        let host = RdpHost {
            name: "win".into(),
            hostname: Some("win.example.com".into()),
            port: Some(13389),
            username: Some("Administrator".into()),
            domain: Some("CORP".into()),
            width: Some(1920),
            height: Some(1080),
            dynamic_resize: false,
            clipboard: RdpClipboardPolicy::Enabled,
            ssh_host: Some("jump".into()),
            ssh_local_port: Some(23389),
            ssh_remote_host: Some("10.0.0.20".into()),
        };
        host.validate().unwrap();
        let json = serde_json::to_string(&host).unwrap();
        assert!(!json.contains("password"));
        let decoded: RdpHost = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, host);
        assert_eq!(decoded.connect_endpoint(), ("127.0.0.1".into(), 23389));
        assert_eq!(
            decoded.ssh_forward_spec(23389).unwrap(),
            "127.0.0.1:23389:10.0.0.20:13389"
        );

        let legacy_file: SnippetsFile =
            serde_json::from_str(r#"{"snippets":[],"ssh_hosts":[]}"#).unwrap();
        assert!(legacy_file.rdp_hosts.is_empty());
    }

    #[test]
    fn rdp_ssh_forward_wraps_bare_ipv6_remote_hosts() {
        let host = RdpHost {
            name: "win6".into(),
            hostname: Some("::1".into()),
            port: Some(3389),
            ssh_host: Some("jump".into()),
            ssh_local_port: Some(13389),
            ssh_remote_host: Some("::1".into()),
            ..RdpHost::default()
        };
        host.validate().unwrap();
        assert_eq!(
            host.ssh_forward_spec(13389).unwrap(),
            "127.0.0.1:13389:[::1]:3389"
        );
        let bracketed = RdpHost {
            ssh_remote_host: Some("[2001:db8::1]".into()),
            ..host
        };
        assert_eq!(
            bracketed.ssh_forward_spec(13389).unwrap(),
            "127.0.0.1:13389:[2001:db8::1]:3389"
        );
    }

    #[test]
    fn rdp_host_rejects_injected_values() {
        for bad in [
            RdpHost {
                name: " ".into(),
                ..RdpHost::default()
            },
            RdpHost {
                name: "-oProxyCommand=evil".into(),
                ..RdpHost::default()
            },
            RdpHost {
                name: "ok".into(),
                hostname: Some("host\nrm".into()),
                ..RdpHost::default()
            },
            RdpHost {
                name: "ok".into(),
                port: Some(0),
                ..RdpHost::default()
            },
            RdpHost {
                name: "ok".into(),
                username: Some("bad user".into()),
                ..RdpHost::default()
            },
            RdpHost {
                name: "ok".into(),
                domain: Some("-domain".into()),
                ..RdpHost::default()
            },
            RdpHost {
                name: "ok".into(),
                width: Some(0),
                ..RdpHost::default()
            },
            RdpHost {
                name: "ok".into(),
                height: Some(9999),
                ..RdpHost::default()
            },
            RdpHost {
                name: "ok".into(),
                ssh_host: Some("-jump".into()),
                ..RdpHost::default()
            },
            RdpHost {
                name: "ok".into(),
                ssh_local_port: Some(0),
                ..RdpHost::default()
            },
        ] {
            assert!(bad.validate().is_err(), "expected invalid: {bad:?}");
        }
    }

    #[test]
    fn rdp_hosts_are_loaded_from_snippets_file() {
        let path = std::env::temp_dir()
            .join("darky-snippets-tests")
            .join(format!("rdp-{}.json", std::process::id()));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{
                "snippets": [],
                "rdpHosts": [
                    {"name":"good","hostname":"rdp.example.com","clipboard":"enabled"},
                    {"name":"","hostname":"drop.example.com"},
                    {"name":"bad","port":"nope"}
                ]
            }"#,
        )
        .unwrap();
        let loaded = load_snippets_from(&path);
        assert_eq!(loaded.rdp_hosts.len(), 1);
        assert_eq!(loaded.rdp_hosts[0].name, "good");
        assert!(loaded.rdp_hosts[0].clipboard.enabled());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn ssh_host_builds_rdp_tunnel_argv() {
        let ssh = SshHost {
            name: "jump".into(),
            hostname: Some("jump.example.com".into()),
            user: Some("ops".into()),
            port: Some(2222),
            ..SshHost::default()
        };
        let argv = ssh.rdp_tunnel_argv(13389, "10.0.0.20", 3389).unwrap();
        assert_eq!(
            argv,
            vec![
                "ssh".to_string(),
                "-N".into(),
                "-p".into(),
                "2222".into(),
                "-o".into(),
                "BatchMode=yes".into(),
                "-o".into(),
                "ExitOnForwardFailure=yes".into(),
                "-L".into(),
                "127.0.0.1:13389:10.0.0.20:3389".into(),
                "--".into(),
                "ops@jump.example.com".into(),
            ]
        );
        assert!(ssh.rdp_tunnel_argv(0, "10.0.0.20", 3389).is_err());
        assert!(ssh.rdp_tunnel_argv(13389, "-oProxyCommand=evil", 3389).is_err());
    }

#[test]
fn ssh_tunnel_accepts_bare_ipv6_forward_target() {
    let ssh = SshHost {
        name: "v6".into(),
        hostname: Some("jump.example.com".into()),
        ..SshHost::default()
    };
    let argv = ssh.rdp_tunnel_argv(41001, "::1", 3389).unwrap();
    let index = argv
        .iter()
        .position(|arg| arg == "-L")
        .expect("ssh tunnel must contain -L");
    assert_eq!(argv[index + 1], "127.0.0.1:41001:[::1]:3389");
}
