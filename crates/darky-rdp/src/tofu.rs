//! TOFU (Trust On First Use) certificate fingerprint storage.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// SHA-256 fingerprint of a DER-encoded certificate, rendered as lowercase
/// colon-separated hex (for example `ab:cd:...`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Fingerprint(String);

impl Fingerprint {
    pub fn from_der(der: &[u8]) -> Self {
        let digest = Sha256::digest(der);
        let hex = hex::encode(digest);
        let mut formatted = String::with_capacity(hex.len() + hex.len() / 2);
        for (index, byte) in hex.as_bytes().chunks(2).enumerate() {
            if index > 0 {
                formatted.push(':');
            }
            formatted.push_str(std::str::from_utf8(byte).unwrap_or_default());
        }
        Self(formatted)
    }

    pub fn from_text(text: &str) -> Self {
        Self(text.trim().to_ascii_lowercase().replace('-', ":"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct KnownHostEntry {
    pub host: String,
    pub port: u16,
    pub sha256: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
struct TofuFile {
    #[serde(default)]
    hosts: BTreeMap<String, KnownHostEntry>,
}

/// Persistent store of accepted RDP certificate fingerprints.
#[derive(Clone, Debug)]
pub struct TofuStore {
    path: PathBuf,
    entries: BTreeMap<String, KnownHostEntry>,
}

fn host_key(host: &str, port: u16) -> String {
    sort_host_key(host.trim().to_ascii_lowercase(), port)
}

fn sort_host_key(host: String, port: u16) -> String {
    format!("{host}:{port}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TofuDecision {
    /// Certificate matches the stored fingerprint.
    Trusted,
    /// First connection to this host: user must accept or reject.
    Unknown,
    /// Stored fingerprint differs from the presented certificate.
    Mismatch {
        expected: Fingerprint,
        presented: Fingerprint,
    },
}

impl TofuStore {
    /// Path used for the persistent known-host database:
    /// `~/.config/darky/known_rdp_hosts.json` (honoring Darky's config overrides).
    pub fn default_path() -> PathBuf {
        darky_core::config::config_path().with_file_name("known_rdp_hosts.json")
    }

    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let entries = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<TofuFile>(&raw).ok())
            .map(|file| file.hosts)
            .unwrap_or_default();
        Self { path, entries }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn check(&self, host: &str, port: u16, presented: &Fingerprint) -> TofuDecision {
        match self.entries.get(&host_key(host, port)) {
            None => TofuDecision::Unknown,
            Some(entry) => {
                let stored = Fingerprint::from_text(&entry.sha256);
                if stored == *presented {
                    TofuDecision::Trusted
                } else {
                    TofuDecision::Mismatch {
                        expected: stored,
                        presented: presented.clone(),
                    }
                }
            }
        }
    }

    /// Persist `presented` as the trusted fingerprint for `host:port`.
    pub fn trust(&mut self, host: &str, port: u16, presented: &Fingerprint) -> Result<(), String> {
        let key = host_key(host, port);
        self.entries.insert(
            key,
            KnownHostEntry {
                host: host.trim().to_ascii_lowercase(),
                port,
                sha256: presented.as_str().to_string(),
            },
        );
        let file = TofuFile {
            hosts: self.entries.clone(),
        };
        let mut json = serde_json::to_string_pretty(&file)
            .map_err(|err| format!("could not encode known RDP hosts: {err}"))?;
        json.push('\n');
        darky_core::config::write_atomic(&self.path, json.as_bytes())
    }

    /// Remove a previously accepted fingerprint (used when the user explicitly
    /// accepts a replaced certificate after a mismatch prompt).
    pub fn forget(&mut self, host: &str, port: u16) -> Result<(), String> {
        let key = host_key(host, port);
        if self.entries.remove(&key).is_none() {
            return Ok(());
        }
        let file = TofuFile {
            hosts: self.entries.clone(),
        };
        let mut json = serde_json::to_string_pretty(&file)
            .map_err(|err| format!("could not encode known RDP hosts: {err}"))?;
        json.push('\n');
        darky_core::config::write_atomic(&self.path, json.as_bytes())
    }
}

/// Outcome of checking a presented certificate through TOFU.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerificationOutcome {
    Trusted,
    AcceptedNew,
    AcceptedMismatch,
    Rejected(TofuDecision),
}

/// Verify a certificate fingerprint against `store`, calling `prompt` only for
/// unknown hosts or mismatches. The prompt receives the decision state and
/// must return `true` to accept (persisting the new fingerprint).
pub fn verify_fingerprint(
    store: &mut TofuStore,
    host: &str,
    port: u16,
    presented: &Fingerprint,
    prompt: impl FnOnce(&TofuDecision, &Fingerprint) -> bool,
) -> Result<VerificationOutcome, String> {
    let decision = store.check(host, port, presented);
    match decision {
        TofuDecision::Trusted => Ok(VerificationOutcome::Trusted),
        TofuDecision::Unknown => {
            if prompt(&decision, presented) {
                store.trust(host, port, presented)?;
                Ok(VerificationOutcome::AcceptedNew)
            } else {
                Ok(VerificationOutcome::Rejected(decision))
            }
        }
        TofuDecision::Mismatch { .. } => {
            if prompt(&decision, presented) {
                // Replace only after explicit confirmation of the changed cert.
                store.trust(host, port, presented)?;
                Ok(VerificationOutcome::AcceptedMismatch)
            } else {
                Ok(VerificationOutcome::Rejected(decision))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("darky-rdp-tofu-{}-{name}", std::process::id()))
            .join("known_rdp_hosts.json")
    }

    #[test]
    fn fingerprint_formats_sha256_as_colon_hex() {
        let fp = Fingerprint::from_der(b"hello");
        assert_eq!(
            fp.as_str(),
            "2c:f2:4d:ba:5f:b0:a3:0e:26:e8:3b:2a:c5:b9:e2:9e:1b:16:1e:5c:1f:a7:42:5e:73:04:33:62:93:8b:98:24"
        );
        assert_eq!(Fingerprint::from_text("2C-F2-4D-BA"), Fingerprint("2c:f2:4d:ba".into()));
    }

    #[test]
    fn tofu_accepts_first_use_then_rejects_mismatch() {
        let path = temp_store("mismatch");
        let _ = fs::remove_file(&path);
        let mut store = TofuStore::load(&path);
        let first = Fingerprint::from_der(b"cert-one");
        let second = Fingerprint::from_der(b"cert-two");

        assert_eq!(store.check("rdp.example.com", 3389, &first), TofuDecision::Unknown);
        let outcome = verify_fingerprint(&mut store, "rdp.example.com", 3389, &first, |_, _| true)
            .expect("accept");
        assert_eq!(outcome, VerificationOutcome::AcceptedNew);
        assert!(path.exists());

        // Reload from disk and ensure the fingerprint persisted.
        let mut reloaded = TofuStore::load(&path);
        assert_eq!(
            reloaded.check("rdp.example.com", 3389, &first),
            TofuDecision::Trusted
        );
        assert!(matches!(
            reloaded.check("rdp.example.com", 3389, &second),
            TofuDecision::Mismatch { .. }
        ));

        // A mismatch must never be silently accepted: rejecting keeps old cert.
        let mut prompted = false;
        let outcome =
            verify_fingerprint(&mut reloaded, "rdp.example.com", 3389, &second, |decision, _| {
                prompted = true;
                assert!(matches!(decision, TofuDecision::Mismatch { .. }));
                false
            })
            .expect("reject");
        assert!(prompted);
        assert!(matches!(outcome, VerificationOutcome::Rejected(_)));
        assert_eq!(
            reloaded.check("rdp.example.com", 3389, &first),
            TofuDecision::Trusted
        );

        // Explicit confirmation replaces the stored fingerprint.
        let outcome =
            verify_fingerprint(&mut reloaded, "rdp.example.com", 3389, &second, |_, _| true)
                .expect("replace");
        assert_eq!(outcome, VerificationOutcome::AcceptedMismatch);
        let again = TofuStore::load(&path);
        assert_eq!(
            again.check("rdp.example.com", 3389, &second),
            TofuDecision::Trusted
        );

        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn tofu_rejects_unknown_host_without_persisting() {
        let path = temp_store("reject-new");
        let _ = fs::remove_file(&path);
        let mut store = TofuStore::load(&path);
        let fp = Fingerprint::from_der(b"cert");
        let outcome = verify_fingerprint(&mut store, "10.0.0.5", 13389, &fp, |_, _| false)
            .expect("reject");
        assert!(matches!(
            outcome,
            VerificationOutcome::Rejected(TofuDecision::Unknown)
        ));
        assert!(!path.exists());
    }

    #[test]
    fn tofu_host_keys_are_case_insensitive_and_port_scoped() {
        let path = temp_store("ports");
        let _ = fs::remove_file(&path);
        let mut store = TofuStore::load(&path);
        let fp = Fingerprint::from_der(b"cert");
        store.trust("RDP.Example.COM", 3389, &fp).unwrap();
        assert_eq!(
            store.check("rdp.example.com", 3389, &fp),
            TofuDecision::Trusted
        );
        assert_eq!(
            store.check("rdp.example.com", 13389, &fp),
            TofuDecision::Unknown
        );
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
