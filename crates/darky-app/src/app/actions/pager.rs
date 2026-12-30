use crate::*;
use std::sync::atomic::{AtomicU64, Ordering};


/// Allocate a unique guest-visible `/tmp` file path for the output pager.
pub(crate) fn pager_output_guest_path() -> String {
    static PAGER_OUTPUT_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = PAGER_OUTPUT_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("/tmp/darky-output-{}-{nanos}-{seq}.txt", std::process::id())
}

/// Build the throwaway profile that runs a pager directly in the new pane.
/// `less` is preferred (with ANSI colour passthrough), falling back to `more`
/// or `cat` when the `dev` pack is not installed.
pub(crate) fn pager_profile(guest_path: &str) -> Profile {
    let mut profile = Profile::new("");
    profile.command = Some(vec![
        "/bin/sh".to_string(),
        "-c".to_string(),
        "if command -v less >/dev/null 2>&1; then less -R \"$1\"; \
         elif command -v more >/dev/null 2>&1; then more \"$1\"; \
         else cat \"$1\"; fi; \
         status=$?; rm -f \"$1\"; exit $status"
            .to_string(),
        "darky-pager".to_string(),
        guest_path.to_string(),
    ]);
    profile
}
