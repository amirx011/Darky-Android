//! RDP credentials with explicit zeroization of password buffers.

use std::fmt;

use ironrdp_connector::Credentials;
use zeroize::{Zeroize, Zeroizing};

/// Small zeroizing string buffer re-exported so consumers (e.g. the credential
/// modal) can hold secret input without re-implementing manual wiping.
#[derive(Clone, Default)]
pub struct SecretBuffer(Zeroizing<String>);

impl SecretBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_str(&mut self, text: &str) {
        self.0.push_str(text);
    }

    pub fn pop(&mut self) -> Option<char> {
        self.0.pop()
    }

    pub fn len(&self) -> usize {
        self.0.chars().count()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// Explicitly wipe and clear the buffer.
    pub fn zeroize(&mut self) {
        self.0.zeroize();
        self.0.clear();
    }

    /// Take the secret out as an owned `String` (for transfer into another
    /// zeroizing owner). Leaves this buffer empty.
    pub fn take(&mut self) -> String {
        std::mem::take(&mut self.0).to_string()
    }
}

impl fmt::Debug for SecretBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Username/domain/password bundle for an RDP connection.
///
/// The password is stored in a [`Zeroizing`] buffer and is wiped when this
/// value is dropped or when [`RdpCredentials::zeroize_password`] is called.
/// `Debug` output never includes the password.
#[derive(Clone)]
pub struct RdpCredentials {
    username: String,
    domain: Option<String>,
    password: Zeroizing<String>,
}

impl RdpCredentials {
    pub fn new(username: impl Into<String>, domain: Option<String>, password: impl Into<String>) -> Self {
        let domain = domain
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        Self {
            username: username.into().trim().to_string(),
            domain,
            password: Zeroizing::new(password.into()),
        }
    }

    pub fn username(&self) -> &str {
        &self.username
    }

    pub fn domain(&self) -> Option<&str> {
        self.domain.as_deref()
    }

    pub fn password(&self) -> &str {
        self.password.as_str()
    }

    /// Build the credential value expected by IronRDP's connector.
    ///
    /// The connector requires owned `String` values; the copy created here is
    /// scoped to the connection handshake. Callers should wipe this value once
    /// the connector is no longer needed where possible.
    pub fn to_connector(&self) -> Credentials {
        Credentials::UsernamePassword {
            username: self.username.clone(),
            password: self.password.as_str().to_string(),
        }
    }

    /// Wipe the password buffer in place.
    pub fn zeroize_password(&mut self) {
        self.password.zeroize();
        // `String::zeroize` fills the allocation with zeros; clear the logical
        // length so the value cannot be accidentally reused.
        self.password.clear();
    }

    /// True when the password buffer is empty (after explicit zeroization).
    pub fn password_is_empty(&self) -> bool {
        self.password.is_empty()
    }
}

impl fmt::Debug for RdpCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RdpCredentials")
            .field("username", &self.username)
            .field("domain", &self.domain)
            .field("password", &"<redacted>")
            .finish()
    }
}

/// Best-effort wipe of the password inside an IronRDP [`Credentials`] value
/// when it is no longer needed.
pub fn zeroize_connector_credentials(credentials: &mut Credentials) {
    match credentials {
        Credentials::UsernamePassword { password, .. } => password.zeroize(),
        Credentials::SmartCard { pin, .. } => pin.zeroize(),
    }
}

#[cfg(test)]
mod tests {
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
}
