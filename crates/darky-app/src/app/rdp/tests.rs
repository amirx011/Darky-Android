    use super::*;
    use darky_core::snippets::SshHost;
    use darky_rdp::credentials::RdpCredentials;
    use darky_rdp::tofu::{Fingerprint, TofuDecision};
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;
    use std::time::Duration;

    fn host_with_username(username: Option<&str>) -> RdpHost {
        RdpHost {
            name: "Lab".to_string(),
            hostname: Some("rdp.example.test".to_string()),
            port: Some(3389),
            username: username.map(str::to_string),
            ..RdpHost::default()
        }
    }

    #[test]
    fn tofu_modal_accept_and_reject_reply_to_pending_challenge() {
        let mut app = App::new_for_test();
        app.tabs.push(test_tab(1, 1));
        let challenge = TofuChallenge {
            host: "rdp.example.test".to_string(),
            port: 3389,
            decision: TofuDecision::Unknown,
            fingerprint: Fingerprint::from_text("ab:cd:ef"),
        };
        let (reply, wait) = mpsc::channel();
        app.tabs[0].rdp.pending_tofu = Some((challenge.clone(), reply));
        assert!(app.has_rdp_modal());
        assert_eq!(
            app.pending_rdp_tofu().map(|item| item.host.as_str()),
            Some("rdp.example.test")
        );

        app.confirm_rdp_tofu();
        assert!(wait.recv_timeout(Duration::from_secs(1)).unwrap());
        assert!(app.tabs[0].rdp.pending_tofu.is_none());
        assert!(!app.has_rdp_modal());

        let (reply, wait) = mpsc::channel();
        app.tabs[0].rdp.pending_tofu = Some((challenge, reply));
        app.reject_rdp_tofu();
        assert!(!wait.recv_timeout(Duration::from_secs(1)).unwrap());
        assert!(app.tabs[0].rdp.pending_tofu.is_none());
    }

    #[test]
    fn credential_modal_edits_fields_and_wipes_password_on_cancel() {
        let mut app = App::new_for_test();
        app.open_rdp_credential_modal(host_with_username(None));
        assert_eq!(
            app.rdp_credential.as_ref().map(|prompt| prompt.focus),
            Some(RdpCredentialField::Username)
        );
        app.rdp_credential_append("alice");
        app.focus_rdp_credential_field(RdpCredentialField::Domain);
        app.rdp_credential_append("ACME");
        app.focus_rdp_credential_field(RdpCredentialField::Password);
        app.rdp_credential_append("secret");
        app.rdp_credential_backspace();
        {
            let prompt = app.rdp_credential.as_ref().unwrap();
            assert_eq!(prompt.username, "alice");
            assert_eq!(prompt.domain, "ACME");
            assert_eq!(prompt.password.len(), 5);
        }
        // A password buffer handed to RDP credentials is wiped explicitly.
        let prompt = app.rdp_credential.take().unwrap();
        let mut credentials = prompt.password.into_credentials("alice", Some("ACME"));
        assert_eq!(credentials.password(), "secre");
        credentials.zeroize_password();
        assert!(credentials.password_is_empty());

        app.open_rdp_credential_modal(host_with_username(Some("bob")));
        assert_eq!(
            app.rdp_credential.as_ref().map(|prompt| prompt.focus),
            Some(RdpCredentialField::Password)
        );
        app.rdp_credential_append("pw");
        app.cancel_rdp_credential();
        assert!(app.rdp_credential.is_none());
    }

    #[test]
    fn credential_submit_requires_username_and_keeps_modal_open() {
        let mut app = App::new_for_test();
        app.open_rdp_credential_modal(host_with_username(None));
        app.focus_rdp_credential_field(RdpCredentialField::Password);
        app.rdp_credential_append("hidden");
        app.submit_rdp_credential();
        assert!(app.rdp_credential.is_some());
    }

    #[test]
    fn rdp_clipboard_policy_requires_app_opt_in_and_host_policy() {
        let mut app = App::new_for_test();
        let host = RdpHost {
            clipboard: darky_core::snippets::RdpClipboardPolicy::Enabled,
            ..RdpHost::default()
        };
        assert_eq!(
            app.rdp_clipboard_policy(&host),
            darky_core::snippets::RdpClipboardPolicy::Disabled
        );
        app.config.rdp_clipboard_enabled = true;
        assert_eq!(
            app.rdp_clipboard_policy(&host),
            darky_core::snippets::RdpClipboardPolicy::Enabled
        );
        let disabled_host = RdpHost::default();
        assert_eq!(
            app.rdp_clipboard_policy(&disabled_host),
            darky_core::snippets::RdpClipboardPolicy::Disabled
        );
        app.config.rdp_clipboard_enabled = false;
        assert_eq!(
            app.rdp_clipboard_policy(&host),
            darky_core::snippets::RdpClipboardPolicy::Disabled
        );
    }

    #[test]
    fn rdp_tunnel_plan_uses_configured_or_ephemeral_loopback_port() {
        let ssh = SshHost {
            name: "jump".into(),
            hostname: Some("jump.example.test".into()),
            user: Some("ops".into()),
            port: Some(2222),
            ..SshHost::default()
        };
        let host = RdpHost {
            name: "Lab".into(),
            hostname: Some("10.0.0.20".into()),
            ssh_host: Some("jump".into()),
            ssh_remote_host: Some("internal-rdp".into()),
            ..RdpHost::default()
        };
        let (port, argv) = plan_rdp_tunnel(&host, std::slice::from_ref(&ssh), Some(41001))
            .unwrap()
            .expect("tunnel plan");
        assert_eq!(port, 41001);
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
                "127.0.0.1:41001:internal-rdp:3389".into(),
                "--".into(),
                "ops@jump.example.test".into(),
            ]
        );
        // A configured local port wins over the ephemeral fallback.
        let fixed = RdpHost {
            ssh_local_port: Some(23389),
            ..host.clone()
        };
        let (port, argv) = plan_rdp_tunnel(&fixed, std::slice::from_ref(&ssh), Some(41001))
            .unwrap()
            .unwrap();
        assert_eq!(port, 23389);
        assert!(argv.iter().any(|arg| arg.contains("127.0.0.1:23389:")));
        // Missing SSH hosts and invalid hosts are rejected.
        assert!(plan_rdp_tunnel(&host, &[], Some(41001)).is_err());
        let mut bad = host.clone();
        bad.ssh_remote_host = Some("-oProxyCommand=evil".into());
        assert!(plan_rdp_tunnel(&bad, &[ssh], Some(41001)).is_err());
        // No tunnel configured yields None.
        assert!(plan_rdp_tunnel(&RdpHost::default(), &[], None)
            .unwrap()
            .is_none());

        let ephemeral = allocate_ephemeral_local_port().expect("ephemeral port");
        assert!(ephemeral > 0);
    }

    #[test]
    fn closing_rdp_tab_unblocks_pending_tofu_prompt() {
        let mut app = App::new_for_test();
        let mut tab = crate::test_tab(1, 1);
        tab.kind = TabKind::RdpSession;
        let close_flag = std::sync::Arc::new(AtomicBool::new(false));
        tab.rdp.close_flag = Some(close_flag.clone());
        let (reply, wait) = mpsc::channel();
        tab.rdp.pending_tofu = Some((
            TofuChallenge {
                host: "rdp.example.test".to_string(),
                port: 3389,
                decision: TofuDecision::Unknown,
                fingerprint: Fingerprint::from_text("ab:cd:ef"),
            },
            reply,
        ));
        app.tabs.push(tab);
        let worker_flag = close_flag.clone();
        let worker =
            std::thread::spawn(move || wait_for_tofu_reply(&wait, &worker_flag));
        std::thread::sleep(Duration::from_millis(40));
        let started = std::time::Instant::now();
        app.close_tab(0);
        assert!(!worker.join().expect("tofu worker panicked"));
        assert!(started.elapsed() < Duration::from_millis(500));
        assert!(close_flag.load(Ordering::SeqCst));
    }

    #[test]
    fn tunnel_ready_waits_for_listener_and_fails_fast_on_early_exit() {
        let mut early = std::process::Command::new("sh")
            .args(["-c", "exit 7"])
            .spawn()
            .expect("spawn early exit child");
        let err = wait_for_tunnel_ready(&mut early, 9).expect_err("early exit must fail");
        assert!(err.contains("exited early"), "unexpected error: {err}");

        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("listener");
        let port = listener.local_addr().expect("local addr").port();
        let mut sleeper = std::process::Command::new("sh")
            .args(["-c", "sleep 5"])
            .spawn()
            .expect("spawn sleeper");
        let started = std::time::Instant::now();
        wait_for_tunnel_ready(&mut sleeper, port).expect("listener ready");
        assert!(started.elapsed() < Duration::from_secs(1));
        let _ = sleeper.kill();
        let _ = sleeper.wait();
        drop(listener);
    }

    fn closed_loopback_port() -> u16 {
        let listener =
            std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback listener");
        let port = listener.local_addr().expect("local addr").port();
        drop(listener);
        port
    }

    #[test]
    fn failed_rdp_session_is_closed_and_cleared_for_reconnect_placeholder() {
        let port = closed_loopback_port();
        let credentials = RdpCredentials::new("alice", None, "pw");
        let config = RdpSessionConfig::new("127.0.0.1", port, credentials);
        let session = RdpSession::spawn(config).expect("spawn session");
        let mut app = App::new_for_test();
        let mut tab = test_tab(1, 1);
        tab.kind = TabKind::RdpSession;
        tab.rdp.host = Some(RdpHost {
            name: "Lab".into(),
            hostname: Some("127.0.0.1".into()),
            port: Some(port),
            username: Some("alice".into()),
            ..RdpHost::default()
        });
        tab.rdp.session = Some(session);
        tab.rdp.connected = true;
        app.tabs.push(tab);
        app.active = 0;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline && app.tabs[0].rdp.session.is_some() {
            app.drain_rdp_events();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            app.tabs[0].rdp.session.is_none(),
            "failed RDP session must be joined and cleared"
        );
        assert!(!app.tabs[0].rdp.connected);
        assert_eq!(app.tabs[0].rdp.status, "Failed");
        assert!(!app.tabs[0].rdp.error.is_empty());
        assert!(app.tabs[0].rdp.tunnel.is_none());
        assert!(app.tabs[0].rdp.launch.is_none());
    }

    #[test]
    fn rdp_reconnect_reuses_tab_and_ephemeral_tunnel_plan_keeps_host_clean() {
        let port = closed_loopback_port();
        let host = RdpHost {
            name: "Lab".into(),
            hostname: Some("127.0.0.1".into()),
            port: Some(port),
            username: Some("alice".into()),
            ..RdpHost::default()
        };
        let mut app = App::new_for_test();
        let first = app
            .start_rdp_session(host.clone(), RdpCredentials::new("alice", None, "pw"), None)
            .expect("initial rdp tab");
        let tab_id = app.tabs[first].id;
        assert_eq!(app.tabs.len(), 1);
        app.open_rdp_credential_modal_at(host.clone(), Some(tab_id));
        assert_eq!(
            app.rdp_credential.as_ref().and_then(|prompt| prompt.reconnect_tab_id),
            Some(tab_id)
        );
        app.rdp_credential_append("pw2");
        app.submit_rdp_credential();
        assert_eq!(app.tabs.len(), 1, "reconnect must reuse the existing RDP tab");
        assert_eq!(app.tabs[0].id, tab_id);
        assert!(
            app.tabs[0].rdp.session.is_some() || app.tabs[0].rdp.launch.is_some(),
            "reconnected tab must start a session"
        );

        let ssh = SshHost {
            name: "jump".into(),
            hostname: Some("jump.example.test".into()),
            ..SshHost::default()
        };
        let tunnel_host = RdpHost {
            name: "Lab".into(),
            hostname: Some("10.0.0.20".into()),
            ssh_host: Some("jump".into()),
            ssh_remote_host: Some("internal-rdp".into()),
            ..RdpHost::default()
        };
        let (local_port, argv) = plan_rdp_connection(&tunnel_host, std::slice::from_ref(&ssh))
            .expect("plan tunnel")
            .expect("tunnel plan");
        assert!(local_port > 0);
        assert!(argv.iter().any(|arg| arg.contains(&format!("127.0.0.1:{local_port}:"))));
        assert_eq!(
            tunnel_host.ssh_local_port, None,
            "ephemeral tunnel port must not be written back to the stored host bookmark"
        );
    }

    #[test]
    fn display_stop_is_idempotent_and_app_drop_is_clean() {
        crate::display::stop();
        crate::display::stop();
        assert!(!crate::display::is_running());
        let mut app = App::new_for_test();
        let mut tab = test_tab(1, 1);
        tab.kind = TabKind::RdpSession;
        app.tabs.push(tab);
        drop(app);
        assert!(!crate::display::is_running());
    }
