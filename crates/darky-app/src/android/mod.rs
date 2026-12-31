//! Android entry point and platform glue.
//!
//! The Android build is a `cdylib` loaded by `android.app.NativeActivity`
//! through `android-activity`. In addition to the shared event loop and
//! renderer this module boots a bundled Debian guest (extracted from APK
//! assets at first launch), exposes it through proot, implements the Darky
//! helper socket protocol for app-level commands, and provides Android-specific
//! storage, clipboard and lifecycle integration.

mod bootstrap;
mod helper_server;
mod jni_bridge;
mod lifecycle;
mod storage;

pub(crate) use bootstrap::*;
pub(crate) use helper_server::*;
pub(crate) use jni_bridge::*;
pub(crate) use lifecycle::*;
pub(crate) use storage::*;

use crate::helper_proto::{
    self, expand_guest_path, parse_dialog_args, parse_notification_args, parse_shell_words,
    safe_share_file_name,
};
use crate::{App, ControlFlow, EventLoop};
use jni::objects::{JObject, JString, JValue};
use jni::vm::JavaVM;
use jni::{jni_sig, jni_str};
use std::collections::VecDeque;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{self, TrySendError};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use winit::platform::android::activity::AndroidApp;
use winit::platform::android::EventLoopBuilderExtAndroid;

static APP: RwLock<Option<AndroidApp>> = RwLock::new(None);
static ANDROID_GUEST_PATHS: RwLock<Option<AndroidGuestPaths>> = RwLock::new(None);
static NOTIFICATION_PROXY: RwLock<Option<winit::event_loop::EventLoopProxy>> = RwLock::new(None);
static NOTIFICATION_CLICKS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static SHARED_FILES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static IME_EVENTS: Mutex<Vec<ImeEvent>> = Mutex::new(Vec::new());
static IME_INSET_LEFT: AtomicI32 = AtomicI32::new(0);
static IME_INSET_TOP: AtomicI32 = AtomicI32::new(0);
static IME_INSET_RIGHT: AtomicI32 = AtomicI32::new(0);
static IME_INSET_BOTTOM: AtomicI32 = AtomicI32::new(0);
static IME_SCREEN_HEIGHT: AtomicI32 = AtomicI32::new(0);
static IME_VISIBLE: AtomicBool = AtomicBool::new(false);
static IME_USE_INSETS: AtomicBool = AtomicBool::new(false);
static IME_STATE_REPORTED: AtomicBool = AtomicBool::new(false);
static HARDWARE_META_STATE: AtomicI32 = AtomicI32::new(0);
/// Foreground state reported by DarkyActivity (`onResume` + window focus).
static HELPER_FOREGROUND: AtomicBool = AtomicBool::new(false);
/// Mirror of `osc52ReadPolicy`: 0 = off, 1 = ask, 2 = on.
static HELPER_CLIPBOARD_POLICY: AtomicU8 = AtomicU8::new(0);

pub(crate) fn set_helper_foreground(foreground: bool) {
    let previous = HELPER_FOREGROUND.swap(foreground, Ordering::SeqCst);
    if previous != foreground {
        log::info!("helper foreground changed: {foreground}");
    }
}

pub(crate) fn helper_foreground() -> bool {
    HELPER_FOREGROUND.load(Ordering::SeqCst)
}

pub(crate) fn set_helper_clipboard_policy(policy: &str) {
    let code = match policy {
        "on" => 2,
        "ask" => 1,
        _ => 0,
    };
    let previous = HELPER_CLIPBOARD_POLICY.swap(code, Ordering::SeqCst);
    if previous != code {
        log::info!("helper clipboard policy changed: {policy}");
    }
}

pub(crate) fn helper_clipboard_policy() -> &'static str {
    match HELPER_CLIPBOARD_POLICY.load(Ordering::SeqCst) {
        2 => "on",
        1 => "ask",
        _ => "off",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ImeEvent {
    Commit(String),
    Preedit(String),
    Delete { before: i32, after: i32 },
    Key { key_code: i32, meta_state: i32 },
    Action(i32),
}
static PICK_RESULT: Mutex<Option<(u64, mpsc::Sender<Option<String>>)>> = Mutex::new(None);
static PICK_ACTIVE: AtomicBool = AtomicBool::new(false);
static NEXT_PICK_REQUEST_ID: AtomicU64 = AtomicU64::new(1);
static STORAGE_ACCESS_REQUESTED: AtomicBool = AtomicBool::new(false);
static STORAGE_STATE_CHANGED: AtomicBool = AtomicBool::new(false);
static NETWORK_CHANGED: AtomicBool = AtomicBool::new(false);
static RELOAD_SETTINGS: AtomicBool = AtomicBool::new(false);
static PENDING_LOCALE: Mutex<Option<String>> = Mutex::new(None);
static EXIT_REQUESTED: AtomicBool = AtomicBool::new(false);
static EVENT_LOOP_ACTIVE: AtomicBool = AtomicBool::new(false);
static SYSTEM_LIGHT_TX: Mutex<Option<mpsc::Sender<Option<bool>>>> = Mutex::new(None);
static ATOMIC_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GuestSetupPhase {
    Idle,
    Working,
    Ready,
    Failed,
}

struct GuestSetupState {
    phase: GuestSetupPhase,
    progress: f32,
    error: Option<String>,
}

static GUEST_SETUP: Mutex<GuestSetupState> = Mutex::new(GuestSetupState {
    phase: GuestSetupPhase::Idle,
    progress: 0.0,
    error: None,
});
static GUEST_APT_LOCK: Mutex<()> = Mutex::new(());
static GUEST_SETUP_RUNNING: AtomicBool = AtomicBool::new(false);
static GUEST_SETUP_CANCEL: AtomicBool = AtomicBool::new(false);
static GUEST_SETUP_THREAD: Mutex<Option<thread::JoinHandle<()>>> = Mutex::new(None);

pub(crate) const ROOTFS_BACKUP_FILE: &str = "darky-rootfs-backup.zip";
static ROOTFS_BACKUP_ACTIVE: AtomicBool = AtomicBool::new(false);
static ROOTFS_USAGE_ACTIVE: AtomicBool = AtomicBool::new(false);
static ROOTFS_TASK_RESULT: Mutex<VecDeque<RootfsTaskOutcome>> = Mutex::new(VecDeque::new());

#[derive(Clone, Debug)]
pub(crate) enum RootfsTaskOutcome {
    Backup(Result<u64, String>),
    Usage(Result<u64, String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct GuestSetupView {
    pub active: bool,
    pub ready: bool,
    pub progress: f32,
    pub error: Option<String>,
    pub restore_pending: bool,
}

/// True while the blocking guest-setup modal is on screen. Used by input
/// handling to consume hardware key/Back events until setup finishes or the
/// user retries from the failure UI.
pub(crate) fn guest_setup_modal_active() -> bool {
    let setup = guest_setup_view();
    setup.active || setup.error.is_some()
}

const SHARE_DIR_NAME: &str = "shared";
const PICKED_DIR_NAME: &str = "picked";
const PICK_TIMEOUT: Duration = Duration::from_secs(300);
const HELPER_SOCKET_DIR: &str = "run";
const HELPER_SOCKET_FILE: &str = "am.sock";
const HELPER_IO_TIMEOUT: Duration = Duration::from_secs(5);
const HELPER_WORKERS: usize = 8;
const HELPER_QUEUE: usize = 32;
const DEFAULT_DNS: [&str; 2] = ["1.1.1.1", "8.8.8.8"];
const HELPER_SYMLINKS: [&str; 24] = [
    "darky-open-url",
    "xdg-open",
    "darky-clipboard-get",
    "darky-clipboard-set",
    "darky-setup-storage",
    "darky-wake-lock",
    "darky-wake-unlock",
    "darky-rc",
    "darky-share",
    "darky-pick-file",
    "darky-storage-get",
    "darky-toast",
    "darky-notification",
    "darky-notification-cancel",
    "darky-battery-status",
    "darky-network-info",
    "darky-media-scan",
    "darky-dialog",
    "darky-vibrate",
    "darky-reload-settings",
    "darky-rc-intent-enable",
    "darky-rc-intent-disable",
    "darky-display",
    "darky-xwayland",
];

/// Serialize every internal apt/dpkg operation so the background repair,
/// helper `install-pack`, and shell installation paths cannot contend on
/// dpkg's lock or interleave an `apt-get update` with another install.
pub(crate) fn with_guest_package_lock<T>(f: impl FnOnce() -> T) -> T {
    let _guard = GUEST_APT_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    f()
}

#[derive(Clone, Debug)]
pub(crate) struct AndroidGuestPaths {
    base: PathBuf,
    host_runtime: PathBuf,
    host_home: PathBuf,
    host_cache: PathBuf,
    rootfs: PathBuf,
    rootfs_staging: PathBuf,
    runtime_staging: PathBuf,
    launch_wrapper: PathBuf,
    ready_marker: PathBuf,
    fail_marker: PathBuf,
    version_marker: PathBuf,
    helper_socket: PathBuf,
}

const APT_SOURCES: &str = "Types: deb\nURIs: https://deb.debian.org/debian\nSuites: trixie trixie-updates\nComponents: main\nSigned-By: /usr/share/keyrings/debian-archive-keyring.pgp\n\nTypes: deb\nURIs: https://deb.debian.org/debian-security\nSuites: trixie-security\nComponents: main\nSigned-By: /usr/share/keyrings/debian-archive-keyring.pgp\n";
const APT_CONF: &str = "APT::Sandbox::User \"root\";\nAcquire::Retries \"3\";\nDPkg::Lock::Timeout \"60\";\nDPkg::Options { \"--force-confdef\"; \"--force-confold\"; };\nDPkg::Post-Invoke { \"/usr/local/sbin/darky-dpkg-hook\"; };\n";
const POLICY_RC_D: &str = "#!/bin/sh\nexit 101\n";
const DPKG_HOOK_SH: &str = include_str!("../../../../packaging/hooks/darky-dpkg-hook.sh");
const OSC7_SH: &str = r#"# Darky: report CWD (OSC 7) and OSC 133 shell integration markers.
__darky_osc7_encode() {
  if [ -n "${ZSH_VERSION-}" ]; then
    setopt localoptions nomultibyte
  fi
  local LC_ALL=C
  local __darky_in="$1"
  local __darky_out=
  local __darky_ch
  while [ -n "$__darky_in" ]; do
    __darky_ch=${__darky_in%"${__darky_in#?}"}
    __darky_in=${__darky_in#?}
    case "$__darky_ch" in
      [A-Za-z0-9._~/-]) __darky_out=$__darky_out$__darky_ch ;;
      *) __darky_out=$__darky_out$(printf '%%%02X' "'$__darky_ch") ;;
    esac
  done
  printf '%s' "$__darky_out"
}
__darky_osc7_emit() {
  local __darky_host=${HOSTNAME:-}
  [ -n "$__darky_host" ] || __darky_host=$(uname -n 2>/dev/null)
  [ -n "$__darky_host" ] || __darky_host=darky
  printf '\033]7;file://%s%s\033\\' "$__darky_host" "$(__darky_osc7_encode "$PWD")"
}
__darky_precmd() {
  local __darky_status=$?
  printf '\033]133;D;%s\033\\' "$__darky_status"
  __darky_osc7_emit
  printf '\033]133;A\033\\\033]133;B\033\\'
  __darky_need_c=1
}
__darky_preexec() {
  if [ "${__darky_need_c-0}" != 1 ]; then
    return 0
  fi
  # Bash fires DEBUG before PROMPT_COMMAND entries too; never treat those as
  # a user command (Starship would otherwise get an early OSC 133;C).
  case "${BASH_COMMAND-}" in
    __darky_precmd|__darky_precmd\ *) return 0 ;;
  esac
  case ";${PROMPT_COMMAND-};" in
    *";${BASH_COMMAND-};"*) return 0 ;;
  esac
  __darky_need_c=0
  printf '\033]133;C\033\\'
}
if [ -n "${BASH_VERSION-}" ]; then
  if [ "${__darky_hooks_installed-0}" != 1 ]; then
    case ";${PROMPT_COMMAND-};" in
      *";__darky_precmd;"*) ;;
      *) PROMPT_COMMAND="${PROMPT_COMMAND:+$PROMPT_COMMAND;}__darky_precmd" ;;
    esac
    trap '__darky_preexec' DEBUG
    __darky_hooks_installed=1
  fi
elif [ -n "${ZSH_VERSION-}" ]; then
  if [ "${__darky_hooks_installed-0}" != 1 ]; then
    autoload -Uz add-zsh-hook 2>/dev/null && {
      add-zsh-hook precmd __darky_precmd
      add-zsh-hook preexec __darky_preexec
    }
    __darky_hooks_installed=1
  fi
fi
"#;

const OSC7_ZSH: &str = r#"# Darky: report CWD (OSC 7) and OSC 133 shell integration markers.
__darky_osc7_encode() {
  setopt localoptions nomultibyte
  local LC_ALL=C
  local __darky_in="$1"
  local __darky_out=
  local __darky_ch
  while [ -n "$__darky_in" ]; do
    __darky_ch=${__darky_in%"${__darky_in#?}"}
    __darky_in=${__darky_in#?}
    case "$__darky_ch" in
      [A-Za-z0-9._~/-]) __darky_out=$__darky_out$__darky_ch ;;
      *) __darky_out=$__darky_out$(printf '%%%02X' "'$__darky_ch") ;;
    esac
  done
  printf '%s' "$__darky_out"
}
__darky_osc7_emit() {
  local __darky_host=${HOSTNAME:-}
  [ -n "$__darky_host" ] || __darky_host=$(uname -n 2>/dev/null)
  [ -n "$__darky_host" ] || __darky_host=darky
  printf '\033]7;file://%s%s\033\\' "$__darky_host" "$(__darky_osc7_encode "$PWD")"
}
__darky_precmd() {
  local __darky_status=$?
  printf '\033]133;D;%s\033\\' "$__darky_status"
  __darky_osc7_emit
  printf '\033]133;A\033\\\033]133;B\033\\'
  __darky_need_c=1
}
__darky_preexec() {
  if [ "${__darky_need_c-0}" = 1 ]; then
    __darky_need_c=0
    printf '\033]133;C\033\\'
  fi
}
if [ "${__darky_hooks_installed-0}" != 1 ]; then
  autoload -Uz add-zsh-hook 2>/dev/null && {
    add-zsh-hook precmd __darky_precmd
    add-zsh-hook preexec __darky_preexec
  }
  __darky_hooks_installed=1
fi
"#;

const OSC7_FISH: &str = r#"# Darky: report the guest working directory via OSC 7.
function __darky_osc7 --on-event fish_prompt
    set -l __darky_host $hostname
    if test -z "$__darky_host"
        set __darky_host darky
    end
    set -l __darky_path (string escape --style=url -- "$PWD" | string replace -a '%2F' '/' | string replace -a '%2f' '/')
    printf '\e]7;file://%s%s\e\\' $__darky_host $__darky_path
end
"#;

const ZSH_HOOK_LOOP: &str = "for __darky_hook in /etc/zsh/zshrc.d/*.zsh(N); do\n  [ -r \"$__darky_hook\" ] && source \"$__darky_hook\"\ndone\nunset __darky_hook\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GuestUpdate {
    UpToDate,
    UpdateRuntime,
    FreshExtract,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guest_updates_preserve_existing_rootfs() {
        assert_eq!(guest_update_action(true, true, true), GuestUpdate::UpToDate);
        assert_eq!(
            guest_update_action(true, true, false),
            GuestUpdate::UpdateRuntime
        );
        assert_eq!(
            guest_update_action(true, false, false),
            GuestUpdate::UpdateRuntime
        );
        assert_eq!(
            guest_update_action(false, false, false),
            GuestUpdate::FreshExtract
        );
    }

    #[test]
    fn launch_wrapper_only_disables_seccomp_as_fallback() {
        let dir = std::env::temp_dir().join(format!(
            "darky-wrapper-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let paths = AndroidGuestPaths {
            base: dir.clone(),
            host_runtime: dir.join("runtime"),
            host_home: dir.join("home"),
            host_cache: dir.join("cache"),
            rootfs: dir.join("rootfs"),
            rootfs_staging: dir.join("rootfs-staging"),
            runtime_staging: dir.join("runtime-staging"),
            launch_wrapper: dir.join("launch"),
            ready_marker: dir.join("ready"),
            fail_marker: dir.join("fail"),
            version_marker: dir.join("rootfs/etc/darky/rootfs-version"),
            helper_socket: dir.join("apps/run/am.sock"),
        };
        write_launch_wrapper(&paths).unwrap();
        let script = fs::read_to_string(&paths.launch_wrapper).unwrap();
        assert!(script.contains("PROBE_OK"));
        assert!(script.contains("PROBE_OFF"));
        assert!(script.contains("export PROOT_NO_SECCOMP=1"));
        // Seccomp stays enabled unless the first-run probe explicitly fails.
        assert!(script.contains("if [ -f \"$PROBE_OFF\" ]; then export PROOT_NO_SECCOMP=1; fi"));
        assert!(!script.contains("\nexport PROOT_NO_SECCOMP=1\nexec"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn generated_rc_tokens_are_lowercase_hex_and_unique() {
        let first = try_generate_rc_token().expect("urandom token");
        let second = try_generate_rc_token().expect("urandom token");
        assert_eq!(first.len(), 32);
        assert!(first
            .chars()
            .all(|ch| ch.is_ascii_digit() || ('a'..='f').contains(&ch)));
        assert!(second
            .chars()
            .all(|ch| ch.is_ascii_digit() || ('a'..='f').contains(&ch)));
        assert_ne!(first, second);
    }

    #[test]
    fn helper_symlinks_include_xdg_open_for_cli_browser_launchers() {
        let dir = std::env::temp_dir().join(format!(
            "darky-helper-links-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let bin = dir.join("usr/local/bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("darky"), b"helper").unwrap();
        ensure_helper_symlinks(&dir).unwrap();
        assert!(HELPER_SYMLINKS.contains(&"xdg-open"));
        for name in HELPER_SYMLINKS {
            let link = bin.join(name);
            assert_eq!(
                fs::read_link(&link).unwrap(),
                PathBuf::from("darky"),
                "{name} must resolve to the helper"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn zsh_rc_patch_adds_guarded_glob_once() {
        let dir = std::env::temp_dir().join(format!(
            "darky-zshrc-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let zshrc = dir.join(".zshrc");
        fs::write(&zshrc, "setopt prompt_subst\n").unwrap();
        patch_zshrc(&zshrc).unwrap();
        patch_zshrc(&zshrc).unwrap();
        let text = fs::read_to_string(&zshrc).unwrap();
        assert_eq!(text.matches("Darky shell integration").count(), 1);
        assert!(text.contains("/etc/zsh/zshrc.d/*.zsh(N)"));
        let _ = fs::remove_dir_all(&dir);
    }
}
