#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Split arbitrary input into member/base/target pieces and feed path
    // validators with arbitrary raw bytes (including NUL and non-UTF-8).
    let split = data.len() / 3;
    let (member, rest) = data.split_at(split);
    let (base, target) = rest.split_at(rest.len() / 2);
    let _ = darky_app::fuzz_api::archive_paths(member, base, target);

    // A valid relative member with an escaping target must never be accepted.
    let resolved = darky_app::fuzz_api::archive_paths(b"usr/bin/tool", b"usr/bin/tool", target);
    if resolved {
        // If the helper reported acceptance, the target must not obviously
        // traverse above the root for relative paths.
        let text = String::from_utf8_lossy(target);
        assert!(!text.contains("/../"), "escaping symlink accepted: {text:?}");
    }
});
