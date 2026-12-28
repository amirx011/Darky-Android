#![no_main]

use libfuzzer_sys::fuzz_target;

/// Independent oracle for a relative symlink stored at `usr/bin/tool`:
/// relative targets may use `..` as long as they never climb above root, and
/// absolute targets must not contain `..` or start with `//`.
fn escapes_root(target: &[u8]) -> bool {
    if target.starts_with(b"//") {
        return true;
    }
    if target.starts_with(b"/") {
        return target.split(|byte| *byte == b'/').any(|part| part == b"..");
    }
    // Parent of `usr/bin/tool` is `usr/bin`, so the starting depth is 2.
    let mut depth = 2isize;
    for part in target.split(|byte| *byte == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            _ => depth += 1,
        }
    }
    false
}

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
        assert!(
            !escapes_root(target),
            "escaping symlink accepted: {:?}",
            String::from_utf8_lossy(target)
        );
    }
});
