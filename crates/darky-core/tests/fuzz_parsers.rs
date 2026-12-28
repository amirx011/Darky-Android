//! Deterministic parser fuzzing for core config/snippet/profile loaders.

use darky_core::profiles::load_profiles_from;
use darky_core::snippets::{load_snippets_from, parse_ssh_config};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "darky-core-fuzz-{tag}-{}-{}",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn xorshift(mut state: u64) -> impl FnMut() -> u64 {
    move || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

#[test]
fn parse_ssh_config_survives_arbitrary_and_malformed_text() {
    let alphabet: Vec<char> =
        "Host hostname user port identityfile =#\"'\\\t\r\n:/@[]{}()~`$!?*۰۱۱中文😀"
            .chars()
            .collect();
    let mut next = xorshift(0x5EED_1234_ABCD_0001);
    for _ in 0..400 {
        let len = (next() % 160) as usize;
        let mut input = String::with_capacity(len * 2);
        for _ in 0..len {
            let idx = (next() as usize) % alphabet.len();
            input.push(alphabet[idx]);
        }
        let hosts = parse_ssh_config(&input);
        // Every returned host must have a non-empty name and valid port bounds.
        for host in hosts {
            assert!(!host.name.trim().is_empty());
            if let Some(port) = host.port {
                assert!(port > 0, "port zero should not be parsed");
            }
        }
    }

    // Structured malformed configurations still parse valid concrete entries.
    let mixed = "Host valid-one\r\n  HostName one.example\r\n  Port 2222\r\n\
                 Host bad-port\r\n  Port 99999999999999999999\r\n  User survivor\r\n\
                 Host *.wildcard !negated\r\n  HostName ignored\r\n\
                 Host valid-two=two.example\r\n  User=root\r\n\
                 Host = broken\r\nHost\r\n\
                 Host another\r\n  IdentityFile ~/.ssh/id_ed25519\r\n";
    let hosts = parse_ssh_config(mixed);
    assert!(hosts
        .iter()
        .any(|h| h.name == "valid-one" && h.port == Some(2222)));
    assert!(hosts.iter().any(|h| h.name == "another"));
    assert!(hosts
        .iter()
        .any(|h| h.name == "bad-port" && h.user.as_deref() == Some("survivor")));
    assert!(!hosts
        .iter()
        .any(|h| h.name.contains('*') || h.name.contains('!')));
    assert!(!hosts.iter().any(|h| h.name.trim().is_empty()));
}

#[test]
fn snippets_and_profiles_survive_malformed_input_and_single_bad_entry() {
    let dir = temp_dir("loaders");
    let mut next = xorshift(0xABCD_9876_5432_10FE);

    // Random malformed UTF-8/JSON must never panic.
    for i in 0..80 {
        let path = dir.join(format!("random-{i}.json"));
        let len = (next() % 256) as usize;
        let bytes: Vec<u8> = (0..len).map(|_| next() as u8).collect();
        fs::write(&path, bytes).unwrap();
        let snippets = load_snippets_from(&path);
        assert!(snippets.snippets.is_empty());
        let profiles = load_profiles_from(&path);
        assert!(profiles.is_empty());
    }

    // Valid entries survive single-entry corruption and wrong field types.
    let snippets_path = dir.join("snippets.json");
    fs::write(
        &snippets_path,
        r#"{
            "snippets": [
                {"name": "good", "command": "echo ok"},
                {"name": 42, "command": ["not", "string"]},
                {"name": "", "command": "empty-name"},
                {"name": "no-command"},
                {"name": "second", "command": "pwd"}
            ],
            "ssh_hosts": [
                {"name": "host-a", "hostname": "a.example", "port": 22},
                {"name": "host-b", "port": "not-a-number"},
                {"name": "host-c", "port": 70000},
                "garbage",
                {"name": "host-d"}
            ]
        }"#,
    )
    .unwrap();
    let snippets = load_snippets_from(&snippets_path);
    let names: Vec<&str> = snippets.snippets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["good", "second"]);
    let host_names: Vec<&str> = snippets.ssh_hosts.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(host_names, vec!["host-a", "host-d"]);

    let profiles_path = dir.join("profiles.json");
    fs::write(
        &profiles_path,
        r#"[
            {"name": "alive", "scrollback_limit": 1234},
            {"name": 7},
            {"name": 123},
            {"name": "   ", "scrollback_limit": 5},
            {"name": "second", "font_size": "big", "scrollback_limit": 0}
        ]"#,
    )
    .unwrap();
    let profiles = load_profiles_from(&profiles_path);
    let names: Vec<&str> = profiles.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["alive"]);
    // The valid entry's fields are preserved.
    assert_eq!(profiles[0].scrollback_limit, 1234);

    // Richly nested JSON bombs and wrong top-level types are rejected safely.
    for raw in [
        "null",
        "true",
        "123456789012345678901234567890",
        "\"string\"",
        "{\"snippets\": {\"not\": \"array\"}}",
        "[".repeat(200).as_str(),
        "{\"a\": [[[[[[[[[[[[[[[[[[[[1]]]]]]]]]]]]]]]]]]]]}",
    ] {
        let path = dir.join("edge.json");
        fs::write(&path, raw).unwrap();
        let _ = load_snippets_from(&path);
        let _ = load_profiles_from(&path);
    }

    let _ = fs::remove_dir_all(&dir);
}
