    use super::*;

    #[test]
    fn session_config_validates_host_port_and_desktop_bounds() {
        let creds = RdpCredentials::new("alice", None, "secret");
        let mut config = RdpSessionConfig::new("rdp.example.com", 3389, creds.clone());
        assert!(config.validate().is_ok());
        assert_eq!(config.connect_host, "rdp.example.com");
        assert_eq!(config.connect_port, 3389);

        config.host = "bad host".into();
        assert!(config.validate().is_err());

        config.host = "rdp.example.com".into();
        config.port = 0;
        assert!(config.validate().is_err());

        config.port = 3389;
        config.connect_port = 0;
        assert!(config.validate().is_err());

        config.connect_port = 3389;
        config.desktop_width = 0;
        assert!(config.validate().is_err());
        config.desktop_width = 8193;
        assert!(config.validate().is_err());
        config.desktop_width = 1280;
        config.desktop_height = 0;
        assert!(config.validate().is_err());
    }

    #[test]
    fn session_config_defaults_disable_clipboard_and_use_default_tofu_path() {
        let creds = RdpCredentials::new("alice", None, "secret");
        let config = RdpSessionConfig::new("rdp.example.com", 3389, creds);
        assert_eq!(config.clipboard_policy, RdpClipboardPolicy::Disabled);
        assert!(!config.clipboard_foreground);
        assert!(config.dynamic_resize);
        assert!(config.tofu_prompt.is_none());
        assert_eq!(
            config.tofu_path(),
            darky_core::config::config_path().with_file_name("known_rdp_hosts.json")
        );
    }
