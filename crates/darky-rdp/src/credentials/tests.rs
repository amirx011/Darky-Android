use super::*;

#[test]
fn debug_output_redacts_password() {
    let creds = RdpCredentials::new("alice", Some("ACME".into()), "s3cr3t-pass");
    let shown = format!("{creds:?}");
    assert!(shown.contains("alice"));
    assert!(shown.contains("ACME"));
    assert!(!shown.contains("s3cr3t-pass"));
    assert!(shown.contains("redacted"));
}

#[test]
fn zeroize_password_wipes_buffer_and_clears_value() {
    let mut creds = RdpCredentials::new("alice", None, "super-secret");
    assert_eq!(creds.password(), "super-secret");
    creds.zeroize_password();
    assert!(creds.password_is_empty());
    assert_eq!(creds.password(), "");
    // The underlying allocation must no longer contain the secret.
    let connector = creds.to_connector();
    match connector {
        Credentials::UsernamePassword { password, .. } => {
            assert!(password.is_empty());
        }
        Credentials::SmartCard { .. } => panic!("expected username/password credentials"),
    }
}

#[test]
fn domain_is_trimmed_and_empty_domain_dropped() {
    let creds = RdpCredentials::new(" alice ", Some("  ".into()), "pw");
    assert_eq!(creds.username(), "alice");
    assert_eq!(creds.domain(), None);
    let creds = RdpCredentials::new("bob", Some(" CORP ".into()), "pw");
    assert_eq!(creds.domain(), Some("CORP"));
}

#[test]
fn connector_credentials_carry_username_and_password() {
    let creds = RdpCredentials::new("alice", Some("CORP".into()), "pw");
    let mut connector = creds.to_connector();
    match &connector {
        Credentials::UsernamePassword { username, password } => {
            assert_eq!(username, "alice");
            assert_eq!(password, "pw");
        }
        Credentials::SmartCard { .. } => panic!("expected username/password credentials"),
    }
    zeroize_connector_credentials(&mut connector);
    match connector {
        Credentials::UsernamePassword { password, .. } => assert!(password.is_empty()),
        Credentials::SmartCard { .. } => panic!("expected username/password credentials"),
    }
}
