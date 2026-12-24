//! Android entry point and platform glue.
//!
//! The Android build is a `cdylib` loaded by `android.app.NativeActivity`
//! through `android-activity`. In addition to the shared event loop and
//! renderer this module boots a bundled Debian guest (extracted from APK
//! assets at first launch), exposes it through proot, implements the Darky
//! helper socket protocol for app-level commands, and provides Android-specific
//! storage, clipboard and lifecycle integration.

use crate::helper_proto::{self, expand_guest_path, parse_shell_words, safe_share_file_name};
use crate::{App, ControlFlow, EventLoop};
use jni::objects::{JObject, JString, JValue};
use jni::vm::JavaVM;
use jni::{jni_sig, jni_str};
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, TrySendError};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use winit::platform::android::activity::AndroidApp;
use winit::platform::android::EventLoopBuilderExtAndroid;

static APP: RwLock<Option<AndroidApp>> = RwLock::new(None);
static ANDROID_GUEST_PATHS: RwLock<Option<AndroidGuestPaths>> = RwLock::new(None);
static NOTIFICATION_PROXY: RwLock<Option<winit::event_loop::EventLoopProxy>> = RwLock::new(None);
static NOTIFICATION_CLICKS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static PICK_RESULT: Mutex<Option<mpsc::Sender<Option<String>>>> = Mutex::new(None);
static STORAGE_ACCESS_REQUESTED: AtomicBool = AtomicBool::new(false);
static ATOMIC_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);
const SHARE_DIR_NAME: &str = "shared";
const PICKED_DIR_NAME: &str = "picked";
const PICK_TIMEOUT: Duration = Duration::from_secs(300);
const HELPER_SOCKET_DIR: &str = "run";
const HELPER_SOCKET_FILE: &str = "am.sock";
const HELPER_IO_TIMEOUT: Duration = Duration::from_secs(5);
const HELPER_WORKERS: usize = 8;
const HELPER_QUEUE: usize = 32;
// Decoded at runtime so the retired agent name is never embedded in binaries.
fn legacy_agent_name() -> String {
    let encoded = std::hint::black_box([0x21u8, 0x30, 0x27, 0x38, 0x20, 0x2d]);
    let key = std::hint::black_box(0x55u8);
    encoded.iter().map(|byte| (byte ^ key) as char).collect()
}
const DEFAULT_DNS: [&str; 2] = ["1.1.1.1", "8.8.8.8"];
const HELPER_SYMLINKS: [&str; 9] = [
    "darky-open-url",
    "darky-clipboard-get",
    "darky-clipboard-set",
    "darky-setup-storage",
    "darky-wake-lock",
    "darky-wake-unlock",
    "darky-rc",
    "darky-share",
    "darky-pick-file",
];

#[derive(Clone, Debug)]
struct AndroidGuestPaths {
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

fn android_abi() -> &'static str {
    #[cfg(target_arch = "aarch64")]
    {
        "aarch64"
    }
    #[cfg(target_arch = "x86_64")]
    {
        "x86_64"
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        "unsupported"
    }
}

/// Run `f` on an attached JNI thread with the current Activity object.
fn with_activity<R>(
    f: impl FnOnce(&mut jni::Env<'_>, &JObject<'_>) -> jni::errors::Result<R>,
) -> Option<R> {
    with_activity_checked(f).and_then(Result::ok)
}

fn with_activity_checked<R>(
    f: impl FnOnce(&mut jni::Env<'_>, &JObject<'_>) -> jni::errors::Result<R>,
) -> Option<jni::errors::Result<R>> {
    let guard = APP.read().ok()?;
    let app = guard.as_ref()?;
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let activity_ptr = app.activity_as_ptr() as jni::sys::jobject;
    let result = vm.attach_current_thread(|env| -> jni::errors::Result<R> {
        // SAFETY: android-activity guarantees the Activity reference is valid
        // for the lifetime of the AndroidApp and until MainEvent::Destroy.
        let activity = unsafe { env.as_cast_raw::<JObject>(&activity_ptr)? };
        f(env, activity.as_ref())
    });
    Some(result)
}

fn java_string(env: &mut jni::Env<'_>, object: &JObject<'_>) -> jni::errors::Result<String> {
    let raw = object.as_raw();
    let jstr = unsafe { env.as_cast_raw::<JString>(&raw)? };
    jstr.try_to_string(env)
}

fn android_sdk_int() -> i32 {
    with_activity(|env, _| {
        let class = env.find_class(jni_str!("android/os/Build$VERSION"))?;
        let value = env.get_static_field(&class, jni_str!("SDK_INT"), jni_sig!(jint))?;
        value.i()
    })
    .unwrap_or(26)
}

/// Whether Android's current UI mode prefers a light colour scheme.
pub fn system_prefers_light() -> Option<bool> {
    with_activity(|env, activity| {
        let resources = env
            .call_method(
                activity,
                jni_str!("getResources"),
                jni_sig!("()Landroid/content/res/Resources;"),
                &[],
            )?
            .l()?;
        let config = env
            .call_method(
                &resources,
                jni_str!("getConfiguration"),
                jni_sig!("()Landroid/content/res/Configuration;"),
                &[],
            )?
            .l()?;
        let ui_mode = env
            .get_field(&config, jni_str!("uiMode"), jni_sig!(jint))?
            .i()?;
        Ok(match ui_mode & 0x30 {
            0x20 => Some(false), // UI_MODE_NIGHT_YES
            0x10 => Some(true),  // UI_MODE_NIGHT_NO
            _ => None,
        })
    })
    .flatten()
}

fn android_locale() -> Option<String> {
    with_activity(|env, _| {
        let locale_class = env.find_class(jni_str!("java/util/Locale"))?;
        let locale = env
            .call_static_method(
                &locale_class,
                jni_str!("getDefault"),
                jni_sig!(() -> java.util.Locale),
                &[],
            )?
            .l()?;
        let text = env
            .call_method(
                &locale,
                jni_str!("toString"),
                jni_sig!(() -> java.lang.String),
                &[],
            )?
            .l()?;
        java_string(env, &text)
    })
    .filter(|value| !value.trim().is_empty())
}

fn android_timezone() -> Option<String> {
    with_activity(|env, _| {
        let tz_class = env.find_class(jni_str!("java/util/TimeZone"))?;
        let tz = env
            .call_static_method(
                &tz_class,
                jni_str!("getDefault"),
                jni_sig!("()Ljava/util/TimeZone;"),
                &[],
            )?
            .l()?;
        let id = env
            .call_method(
                &tz,
                jni_str!("getID"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        java_string(env, &id)
    })
    .filter(|value| !value.trim().is_empty())
}

/// Show the soft keyboard even if winit already believes IME is enabled
/// (e.g. Android hid it with the system Back gesture).
pub fn show_soft_keyboard() {
    if let Ok(guard) = APP.read() {
        if let Some(app) = guard.as_ref() {
            app.show_soft_input(true);
        }
    }
}

pub fn hide_soft_keyboard() {
    if let Ok(guard) = APP.read() {
        if let Some(app) = guard.as_ref() {
            app.hide_soft_input(false);
        }
    }
}

/// Toggle immersive fullscreen (hide status/navigation bars) without recreating
/// the Activity or requiring an extra EventLoop. The Java side picks
/// `WindowInsetsController` on API 30+ and the legacy flags below that.
pub fn set_immersive(enabled: bool) {
    let result = with_activity_checked(|env, activity| {
        env.call_method(
            activity,
            jni_str!("setImmersiveFullscreen"),
            jni_sig!("(Z)V"),
            &[JValue::Bool(enabled)],
        )?;
        Ok(())
    });
    match result {
        Some(Ok(())) => {}
        Some(Err(err)) => log::warn!("could not toggle Android immersive mode: {err:?}"),
        None => log::warn!("could not toggle Android immersive mode: Activity unavailable"),
    }
}

/// Apply an OSC 22 pointer icon id (see `PointerShape::android_icon`).
pub fn set_pointer_icon(icon: i32) {
    let result = with_activity_checked(|env, activity| {
        env.call_method(
            activity,
            jni_str!("setPointerIcon"),
            jni_sig!("(I)V"),
            &[JValue::Int(icon)],
        )?;
        Ok(())
    });
    if let Some(Err(err)) = result {
        log::warn!("could not set Android pointer icon: {err:?}");
    }
}

/// Share plain text through the Android share sheet.
pub fn share_text(text: &str) -> bool {
    let result = with_activity_checked(|env, activity| {
        let value = env.new_string(text)?;
        env.call_method(
            activity,
            jni_str!("shareText"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(value.as_ref())],
        )?;
        Ok(())
    });
    match result {
        Some(Ok(())) => true,
        Some(Err(err)) => {
            log::warn!("could not share Android text: {err:?}");
            false
        }
        None => {
            log::warn!("could not share Android text: Activity unavailable");
            false
        }
    }
}

fn safe_share_name(path: &Path) -> String {
    safe_share_file_name(path)
}

/// Copy a host file into `cacheDir/shared/` and open the Android share sheet.
pub fn share_file(path: &Path) -> bool {
    if !path.is_file() {
        log::warn!("could not share {}: not a file", path.display());
        return false;
    }
    let host_cache = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().map(|paths| paths.host_cache.clone()))
        .or_else(|| {
            // Fall back to $DARKY_ANDROID_GUEST_CACHE / cache sibling of data.
            std::env::var_os("DARKY_ANDROID_GUEST_CACHE").map(PathBuf::from)
        });
    let Some(host_cache) = host_cache else {
        log::warn!("could not share {}: Android cache directory unavailable", path.display());
        return false;
    };
    let shared = host_cache.join(SHARE_DIR_NAME);
    if let Err(err) = fs::create_dir_all(&shared) {
        log::warn!("could not create shared cache directory: {err}");
        return false;
    }
    let name = safe_share_name(path);
    let destination = shared.join(&name);
    if fs::copy(path, &destination).is_err() {
        // Retry once after removing a read-only/stale destination.
        let _ = fs::remove_file(&destination);
        if fs::copy(path, &destination).is_err() {
            log::warn!("could not copy {} for sharing", path.display());
            return false;
        }
    }
    let result = with_activity_checked(|env, activity| {
        let name_obj = env.new_string(&name)?;
        env.call_method(
            activity,
            jni_str!("shareFile"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(name_obj.as_ref())],
        )?;
        Ok(())
    });
    match result {
        Some(Ok(())) => true,
        Some(Err(err)) => {
            log::warn!("could not share Android file: {err:?}");
            false
        }
        None => {
            log::warn!("could not share Android file: Activity unavailable");
            false
        }
    }
}

fn deliver_pick_result(result: Option<String>) {
    let sender = PICK_RESULT.lock().ok().and_then(|mut slot| slot.take());
    if let Some(sender) = sender {
        let _ = sender.send(result);
    }
}

/// Prompt the user to pick a file with `ACTION_OPEN_DOCUMENT`. The Java side
/// copies the chosen stream into `$HOST_TMP/picked/` and replies through the
/// `nativeOnFilePicked` callback with the sanitized file name. Returns the
/// guest-visible path (`/tmp/picked/<name>`).
pub fn pick_file() -> Option<String> {
    let host_tmp = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().map(|paths| paths.base.join("tmp")));
    let Some(host_tmp) = host_tmp else {
        log::warn!("could not pick a file: Android paths unavailable");
        return None;
    };
    let picked = host_tmp.join(PICKED_DIR_NAME);
    if let Err(err) = fs::create_dir_all(&picked) {
        log::warn!("could not create picked directory: {err}");
        return None;
    }
    let (tx, rx) = mpsc::channel();
    if let Ok(mut slot) = PICK_RESULT.lock() {
        *slot = Some(tx);
    } else {
        return None;
    }
    let dest = picked.to_string_lossy().to_string();
    let result = with_activity_checked(|env, activity| {
        let dir = env.new_string(&dest)?;
        env.call_method(
            activity,
            jni_str!("pickFile"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(dir.as_ref())],
        )?;
        Ok(())
    });
    match result {
        Some(Ok(())) => {}
        Some(Err(err)) => {
            log::warn!("could not start Android file picker: {err:?}");
            deliver_pick_result(None);
            return None;
        }
        None => {
            log::warn!("could not start Android file picker: Activity unavailable");
            deliver_pick_result(None);
            return None;
        }
    }
    match rx.recv_timeout(PICK_TIMEOUT) {
        Ok(Some(name)) => {
            let name = safe_share_name(Path::new(&name));
            let host_path = picked.join(&name);
            if !host_path.is_file() {
                log::warn!("picked file is missing on host: {}", host_path.display());
                return None;
            }
            Some(format!("/tmp/{PICKED_DIR_NAME}/{name}"))
        }
        Ok(None) => None,
        Err(_) => {
            if let Ok(mut slot) = PICK_RESULT.lock() {
                *slot = None;
            }
            log::warn!("timed out waiting for Android file picker");
            None
        }
    }
}

/// Opt the Activity's remote-control Intent bridge in or out. The token is
/// required on every `RUN_COMMAND` Intent when enabled.
pub fn configure_rc_intent(enabled: bool, token: Option<&str>) -> bool {
    let result = with_activity_checked(|env, activity| {
        let token_obj = match token {
            Some(token) => Some(env.new_string(token)?),
            None => None,
        };
        let null = JObject::null();
        let token_arg = match &token_obj {
            Some(token) => JValue::Object(token.as_ref()),
            None => JValue::Object(null.as_ref()),
        };
        env.call_method(
            activity,
            jni_str!("configureRcIntent"),
            jni_sig!("(ZLjava/lang/String;)V"),
            &[JValue::Bool(enabled), token_arg],
        )?;
        Ok(())
    });
    matches!(result, Some(Ok(())))
}

/// Send the task to the background instead of finishing the Activity.
///
/// winit's Android backend only allows one EventLoop per process, while
/// finishing the Activity can leave the process cached and call `android_main`
/// again on relaunch. Keeping the Activity alive preserves the terminal session
/// and avoids that recreation.
pub fn move_task_to_back() {
    let result = with_activity(|env, activity| {
        env.call_method(
            activity,
            jni_str!("moveTaskToBack"),
            jni_sig!((jboolean) -> jboolean),
            &[JValue::Bool(true)],
        )?;
        Ok(())
    });
    if result.is_none() {
        log::warn!("could not move Android task to back");
    }
}

fn clipboard_manager<'local>(
    env: &mut jni::Env<'local>,
    activity: &JObject<'_>,
) -> jni::errors::Result<JObject<'local>> {
    let service = env.new_string("clipboard")?;
    let manager = env
        .call_method(
            activity,
            jni_str!("getSystemService"),
            jni_sig!((java.lang.String) -> java.lang.Object),
            &[JValue::Object(service.as_ref())],
        )?
        .l()?;
    Ok(manager)
}

pub fn clipboard_store(text: &str) -> bool {
    let result = with_activity_checked(|env, activity| {
        let manager = clipboard_manager(env, activity)?;
        let label = env.new_string("Darky")?;
        let value = env.new_string(text)?;
        let clip_class = env.find_class(jni_str!("android/content/ClipData"))?;
        let clip = env
            .call_static_method(
                &clip_class,
                jni_str!("newPlainText"),
                jni_sig!((java.lang.CharSequence, java.lang.CharSequence) -> android.content.ClipData),
                &[JValue::Object(label.as_ref()), JValue::Object(value.as_ref())],
            )?
            .l()?;
        env.call_method(
            &manager,
            jni_str!("setPrimaryClip"),
            jni_sig!((android.content.ClipData) -> void),
            &[JValue::Object(clip.as_ref())],
        )?;
        Ok(())
    });
    match result {
        Some(Ok(())) => true,
        Some(Err(err)) => {
            log::warn!("could not write Android clipboard: {err:?}");
            false
        }
        None => {
            log::warn!("could not write Android clipboard: Activity unavailable");
            false
        }
    }
}

/// Publish a PNG image on the Android clipboard (Kitty OSC 5522).
pub fn clipboard_store_image(png: &[u8]) -> bool {
    let result = with_activity_checked(|env, activity| {
        let bytes = env.byte_array_from_slice(png)?;
        env.call_method(
            activity,
            jni_str!("clipboardStoreImage"),
            jni_sig!(([jbyte]) -> void),
            &[JValue::Object(bytes.as_ref())],
        )?;
        Ok(())
    });
    match result {
        Some(Ok(())) => true,
        Some(Err(err)) => {
            log::warn!("could not write Android clipboard image: {err:?}");
            false
        }
        None => {
            log::warn!("could not write Android clipboard image: Activity unavailable");
            false
        }
    }
}

pub fn clipboard_load() -> Option<String> {
    let result = with_activity(|env, activity| {
        let manager = clipboard_manager(env, activity)?;
        let clip = env
            .call_method(
                &manager,
                jni_str!("getPrimaryClip"),
                jni_sig!(() -> android.content.ClipData),
                &[],
            )?
            .l()?;
        if clip.is_null() {
            return Ok(None);
        }
        let count = env
            .call_method(&clip, jni_str!("getItemCount"), jni_sig!(() -> jint), &[])?
            .i()?;
        if count <= 0 {
            return Ok(None);
        }
        let item = env
            .call_method(
                &clip,
                jni_str!("getItemAt"),
                jni_sig!((jint) -> "android.content.ClipData$Item"),
                &[JValue::Int(0)],
            )?
            .l()?;
        if item.is_null() {
            return Ok(None);
        }
        let text = env
            .call_method(
                &item,
                jni_str!("getText"),
                jni_sig!(() -> java.lang.CharSequence),
                &[],
            )?
            .l()?;
        if text.is_null() {
            return Ok(None);
        }
        let string_obj = env
            .call_method(
                &text,
                jni_str!("toString"),
                jni_sig!(() -> java.lang.String),
                &[],
            )?
            .l()?;
        Ok(Some(java_string(env, &string_obj)?))
    });
    if result.is_none() {
        log::warn!("could not read Android clipboard");
    }
    result.flatten()
}

/// Open a URL in another Android app via `Intent.ACTION_VIEW`.
pub fn open_url(url: &str) {
    let Some(app) = APP.read().ok().and_then(|guard| guard.clone()) else {
        log::warn!("could not open URL {url}: Activity unavailable");
        return;
    };
    let url = url.to_string();
    app.run_on_java_main_thread(Box::new(move || {
        let result = with_activity_checked(|env, activity| {
            let action = env.new_string("android.intent.action.VIEW")?;
            let intent_class = env.find_class(jni_str!("android/content/Intent"))?;
            let intent = env.new_object(
                &intent_class,
                jni_sig!((java.lang.String) -> void),
                &[JValue::Object(action.as_ref())],
            )?;
            let uri_class = env.find_class(jni_str!("android/net/Uri"))?;
            let url_obj = env.new_string(&url)?;
            let uri = env
                .call_static_method(
                    &uri_class,
                    jni_str!("parse"),
                    jni_sig!((java.lang.String) -> android.net.Uri),
                    &[JValue::Object(url_obj.as_ref())],
                )?
                .l()?;
            env.call_method(
                &intent,
                jni_str!("setData"),
                jni_sig!((android.net.Uri) -> android.content.Intent),
                &[JValue::Object(uri.as_ref())],
            )?;
            let mut flags = 0x1000_0000;
            if url.to_ascii_lowercase().starts_with("content://") {
                flags |= 0x1;
            }
            env.call_method(
                &intent,
                jni_str!("addFlags"),
                jni_sig!((jint) -> android.content.Intent),
                &[JValue::Int(flags)],
            )?;
            env.call_method(
                activity,
                jni_str!("startActivity"),
                jni_sig!((android.content.Intent) -> void),
                &[JValue::Object(intent.as_ref())],
            )?;
            Ok(())
        });
        match result {
            Some(Ok(())) => {}
            Some(Err(err)) => log::warn!("could not open URL {url}: {err:?}"),
            None => log::warn!("could not open URL {url}: Activity unavailable"),
        }
    }));
}

/// Current Android content rectangle (screen coordinates minus system bars/IME).
pub fn content_rect() -> Option<(i32, i32, i32, i32)> {
    let guard = APP.read().ok()?;
    let app = guard.as_ref()?;
    let rect = app.content_rect();
    Some((rect.left, rect.top, rect.right, rect.bottom))
}

/// Space occupied by system bars around the full-screen surface, in physical
/// pixels, as (left, top, right, bottom).
pub fn content_insets(width: u32, height: u32) -> Option<(f32, f32, f32, f32)> {
    let (left, top, right, bottom) = content_rect()?;
    let left = left.clamp(0, width as i32) as f32;
    let top = top.clamp(0, height as i32) as f32;
    let right = (width as i32 - right).clamp(0, width as i32) as f32;
    let bottom = (height as i32 - bottom).clamp(0, height as i32) as f32;
    Some((left, top, right, bottom))
}

fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

fn write_launch_wrapper(paths: &AndroidGuestPaths) -> Result<(), String> {
    let script = format!(
        "#!/system/bin/sh\nREADY={}\nFAIL={}\nwhile [ ! -f \"$READY\" ]; do\n  if [ -f \"$FAIL\" ]; then\n    printf 'Darky Android guest setup failed:\\n' >&2\n    cat \"$FAIL\" >&2\n    exit 1\n  fi\n  sleep 1\ndone\nexport PROOT_NO_SECCOMP=1\nexec \"$@\"\n",
        shell_quote(&paths.ready_marker),
        shell_quote(&paths.fail_marker),
    );
    fs::write(&paths.launch_wrapper, script)
        .map_err(|err| format!("could not write Android guest launcher: {err}"))?;
    fs::set_permissions(&paths.launch_wrapper, fs::Permissions::from_mode(0o700))
        .map_err(|err| format!("could not chmod Android guest launcher: {err}"))?;
    Ok(())
}

fn prepare_environment(app: &AndroidApp) -> AndroidGuestPaths {
    let base = app
        .internal_data_path()
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp/darky"));
    let data = base
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp"));
    let host_home = base.join("home");
    let host_config = base.join("config");
    let host_tmp = base.join("tmp");
    let host_shm = host_tmp.join("shm");
    let host_runtime = base.join("runtime");
    let host_apps = base.join("apps");
    let host_cache = data.join("cache");
    let rootfs = base.join("rootfs");
    let rootfs_staging = base.join("rootfs-staging");
    let runtime_staging = base.join("runtime-staging");
    let launch_wrapper = base.join(".darky-android-launch");
    let ready_marker = base.join(".android-guest-ready");
    let fail_marker = base.join(".android-guest-fail");
    let version_marker = rootfs.join("etc/darky/rootfs-version");
    let helper_socket = host_apps.join(HELPER_SOCKET_DIR).join(HELPER_SOCKET_FILE);

    for dir in [
        &base,
        &host_home,
        &host_config,
        &host_tmp,
        &host_shm,
        &host_apps,
        &host_cache,
        &host_tmp.join(PICKED_DIR_NAME),
        &host_cache.join(SHARE_DIR_NAME),
    ] {
        let _ = fs::create_dir_all(dir);
    }
    let _ = fs::set_permissions(&host_home, fs::Permissions::from_mode(0o700));
    let _ = fs::set_permissions(&host_tmp, fs::Permissions::from_mode(0o700));
    let _ = fs::set_permissions(&host_shm, fs::Permissions::from_mode(0o700));
    let _ = fs::set_permissions(&host_tmp.join(PICKED_DIR_NAME), fs::Permissions::from_mode(0o700));
    let _ = fs::set_permissions(&base, fs::Permissions::from_mode(0o700));

    let paths = AndroidGuestPaths {
        base: base.clone(),
        host_runtime: host_runtime.clone(),
        host_home: host_home.clone(),
        host_cache: host_cache.clone(),
        rootfs: rootfs.clone(),
        rootfs_staging,
        runtime_staging,
        launch_wrapper: launch_wrapper.clone(),
        ready_marker,
        fail_marker,
        version_marker,
        helper_socket,
    };
    if let Err(err) = write_launch_wrapper(&paths) {
        log::error!("{err}");
    }
    let _ = fs::remove_file(&paths.ready_marker);
    let _ = fs::remove_file(&paths.fail_marker);

    let sdk_int = android_sdk_int();
    if let Some(zone) = android_timezone()
        .and_then(|value| darky_core::pty::normalize_timezone_id(&value))
    {
        std::env::set_var("DARKY_ANDROID_TIMEZONE", zone);
    }
    let locale = android_locale().unwrap_or_else(|| "en_US".to_string());
    let lang = if locale.contains('.') {
        locale
    } else {
        format!("{}.UTF-8", locale.replace('-', "_"))
    };

    let set = |key: &str, value: std::ffi::OsString| {
        // Called once on the Android main thread before any threads start.
        std::env::set_var(key, value);
    };
    set("HOME", host_home.clone().into_os_string());
    set("XDG_CONFIG_HOME", host_config.clone().into_os_string());
    set("TMPDIR", host_tmp.clone().into_os_string());
    set("SHELL", "/system/bin/sh".into());
    set(
        "PATH",
        "/system/bin:/system/xbin:/product/bin:/apex/com.android.runtime/bin".into(),
    );
    set("TERM", "xterm-256color".into());
    set("LANG", lang.into());
    set("DARKY_ANDROID", "1".into());
    set("DARKY_ANDROID_GUEST", "debian".into());
    set(
        "DARKY_ANDROID_GUEST_PREFIX",
        host_runtime.clone().into_os_string(),
    );
    if let Some(dir) = android_native_library_dir() {
        set("DARKY_ANDROID_NATIVE_LIB_DIR", dir.into_os_string());
    } else {
        log::warn!("could not determine Android native library directory");
    }
    set(
        "DARKY_ANDROID_GUEST_HOME",
        host_home.clone().into_os_string(),
    );
    set("DARKY_ANDROID_GUEST_FILES", base.clone().into_os_string());
    set(
        "DARKY_ANDROID_GUEST_APPS",
        host_apps.clone().into_os_string(),
    );
    set(
        "DARKY_ANDROID_GUEST_CACHE",
        host_cache.clone().into_os_string(),
    );
    set("DARKY_ANDROID_DATA", data.clone().into_os_string());
    set(
        "DARKY_ANDROID_GUEST_ROOTFS",
        rootfs.clone().into_os_string(),
    );
    set("DARKY_ANDROID_GUEST_TMP", host_tmp.clone().into_os_string());
    set(
        "DARKY_ANDROID_GUEST_LAUNCH",
        launch_wrapper.clone().into_os_string(),
    );
    set("DARKY_ANDROID_SOCKET", "/run/darky/am.sock".into());
    set("DARKY_ANDROID_SDK_INT", sdk_int.to_string().into());

    if let Ok(mut slot) = ANDROID_GUEST_PATHS.write() {
        *slot = Some(paths.clone());
    }
    if let Err(err) = setup_android_storage_links(&paths) {
        log::warn!("could not prepare ~/storage links: {err}");
    }
    paths
}

fn open_asset_bytes(
    manager: &ndk::asset::AssetManager,
    name: &str,
    dest: &Path,
) -> Result<(), String> {
    let cname = CString::new(name).map_err(|_| format!("invalid asset name: {name}"))?;
    let mut asset = manager
        .open(&cname)
        .ok_or_else(|| format!("missing APK asset: {name}"))?;
    let mut file =
        File::create(dest).map_err(|err| format!("could not create {}: {err}", dest.display()))?;
    std::io::copy(&mut asset, &mut file)
        .map_err(|err| format!("could not copy asset {name}: {err}"))?;
    file.flush()
        .map_err(|err| format!("could not flush {}: {err}", dest.display()))?;
    Ok(())
}

fn read_asset_string(manager: &ndk::asset::AssetManager, name: &str) -> Result<String, String> {
    let cname = CString::new(name).map_err(|_| format!("invalid asset name: {name}"))?;
    let mut asset = manager
        .open(&cname)
        .ok_or_else(|| format!("missing APK asset: {name}"))?;
    let mut text = String::new();
    asset
        .read_to_string(&mut text)
        .map_err(|err| format!("could not read asset {name}: {err}"))?;
    Ok(text)
}

fn encode_mode(mode: u32) -> fs::Permissions {
    let executable = mode & 0o111 != 0;
    fs::Permissions::from_mode(if executable { 0o700 } else { 0o600 })
}

fn safe_relative(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for component in Path::new(name).components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::RootDir | Component::ParentDir | Component::Prefix(_) => return None,
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

fn ensure_zip_parent(dest: &Path, relative: &Path) -> Result<(), String> {
    let mut current = dest.to_path_buf();
    let Some(parent) = relative.parent() else {
        return Ok(());
    };
    for component in parent.components() {
        let Component::Normal(part) = component else {
            return Err(format!(
                "unsafe path component while extracting {}: {}",
                relative.display(),
                component.as_os_str().to_string_lossy()
            ));
        };
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(format!(
                        "refusing to extract through symlink: {}",
                        current.display()
                    ));
                }
                if !meta.is_dir() {
                    return Err(format!(
                        "expected a directory while extracting: {}",
                        current.display()
                    ));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current).map_err(|err| {
                    format!("could not create directory {}: {err}", current.display())
                })?;
                let _ = fs::set_permissions(&current, fs::Permissions::from_mode(0o700));
            }
            Err(err) => {
                return Err(format!(
                    "could not inspect extraction path {}: {err}",
                    current.display()
                ))
            }
        }
    }
    Ok(())
}

fn safe_zip_symlink_target(relative: &Path, target: &Path) -> bool {
    if target.as_os_str().is_empty() {
        return false;
    }
    if target.is_absolute() {
        // Guest-absolute symlinks (for example `/etc/alternatives/awk`) are
        // valid Debian layout; never let them use `..` above the guest root.
        return !target
            .components()
            .any(|component| matches!(component, Component::ParentDir))
            && !target.to_string_lossy().starts_with("//");
    }
    let mut depth = relative
        .parent()
        .map(|parent| {
            parent
                .components()
                .filter(|component| matches!(component, Component::Normal(_)))
                .count() as isize
        })
        .unwrap_or(0);
    for component in target.components() {
        match component {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

fn extract_zip(archive_path: &Path, dest: &Path) -> Result<(), String> {
    let file = File::open(archive_path)
        .map_err(|err| format!("could not open {}: {err}", archive_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|err| format!("invalid zip {}: {err}", archive_path.display()))?;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|err| format!("corrupt zip entry in {}: {err}", archive_path.display()))?;
        let raw_name = entry
            .name()
            .map_err(|err| format!("invalid zip entry name: {err}"))?
            .into_owned();
        let clean_name = raw_name.trim_start_matches("./").to_string();
        let Some(relative) = safe_relative(&clean_name) else {
            return Err(format!(
                "unsafe path in {}: {raw_name}",
                archive_path.display()
            ));
        };
        let mode = entry.unix_mode().unwrap_or(0o100644);
        let kind = mode & 0o170000;
        let is_dir = entry.is_dir() || kind == 0o040000;
        if !matches!(kind, 0 | 0o040000 | 0o100000 | 0o120000) && !entry.is_dir() {
            return Err(format!(
                "unsafe entry type {mode:#o} in {}: {raw_name}",
                archive_path.display()
            ));
        }
        let target = dest.join(&relative);
        if is_dir {
            ensure_zip_parent(dest, &relative)?;
            match fs::symlink_metadata(&target) {
                Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
                    return Err(format!(
                        "refusing to replace non-directory with directory: {}",
                        target.display()
                    ));
                }
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    fs::create_dir(&target).map_err(|err| {
                        format!("could not create directory {}: {err}", target.display())
                    })?;
                }
                Err(err) => {
                    return Err(format!(
                        "could not inspect directory {}: {err}",
                        target.display()
                    ))
                }
            }
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o700));
            continue;
        }
        ensure_zip_parent(dest, &relative)?;
        if let Ok(meta) = fs::symlink_metadata(&target) {
            if meta.is_dir() {
                return Err(format!(
                    "refusing to replace directory with file: {}",
                    target.display()
                ));
            }
            fs::remove_file(&target)
                .map_err(|err| format!("could not replace {}: {err}", target.display()))?;
        }
        if kind == 0o120000 {
            let mut link_target = Vec::new();
            entry
                .read_to_end(&mut link_target)
                .map_err(|err| format!("could not read symlink {}: {err}", target.display()))?;
            let link_target = std::ffi::OsString::from_vec(link_target);
            if !safe_zip_symlink_target(&relative, Path::new(&link_target)) {
                return Err(format!(
                    "unsafe symlink target for {}: {}",
                    target.display(),
                    link_target.to_string_lossy()
                ));
            }
            symlink(&link_target, &target)
                .map_err(|err| format!("could not create symlink {}: {err}", target.display()))?;
            continue;
        }
        let mut out = File::create(&target)
            .map_err(|err| format!("could not create {}: {err}", target.display()))?;
        std::io::copy(&mut entry, &mut out)
            .map_err(|err| format!("could not extract {}: {err}", target.display()))?;
        let executable = mode & 0o111 != 0
            || clean_name.starts_with("bin/")
            || clean_name.starts_with("libexec/")
            || clean_name.starts_with("lib/apt/apt-helper")
            || clean_name.starts_with("lib/apt/methods");
        let permissions = if executable {
            fs::Permissions::from_mode(0o700)
        } else {
            encode_mode(mode)
        };
        fs::set_permissions(&target, permissions)
            .map_err(|err| format!("could not chmod {}: {err}", target.display()))?;
    }
    Ok(())
}

const APT_SOURCES: &str = "Types: deb\nURIs: http://deb.debian.org/debian\nSuites: trixie trixie-updates\nComponents: main\nSigned-By: /usr/share/keyrings/debian-archive-keyring.pgp\n\nTypes: deb\nURIs: http://deb.debian.org/debian-security\nSuites: trixie-security\nComponents: main\nSigned-By: /usr/share/keyrings/debian-archive-keyring.pgp\n";
const APT_CONF: &str = "APT::Sandbox::User \"root\";\nAcquire::Retries \"3\";\nDPkg::Options { \"--force-confdef\"; \"--force-confold\"; };\n";
const POLICY_RC_D: &str = "#!/bin/sh\nexit 101\n";
const OSC7_SH: &str = r#"# Darky: report CWD (OSC 7) and OSC 133 shell integration markers.
__darky_precmd() {
  local __darky_status=$?
  printf '\033]133;D;%s\033\\' "$__darky_status"
  printf '\033]7;file://%s\033\\' "$PWD"
  printf '\033]133;A\033\\\033]133;B\033\\'
  __darky_need_c=1
}
__darky_preexec() {
  if [ "${__darky_need_c-0}" = 1 ]; then
    __darky_need_c=0
    printf '\033]133;C\033\\'
  fi
}
if [ -n "${BASH_VERSION-}" ]; then
  case ";${PROMPT_COMMAND-};" in
    *";__darky_precmd;"*) ;;
    *) PROMPT_COMMAND="__darky_precmd${PROMPT_COMMAND:+;$PROMPT_COMMAND}" ;;
  esac
  trap '__darky_preexec' DEBUG
fi
"#;

fn write_guest_file(path: &Path, content: &str, mode: u32) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
    }
    fs::write(path, content).map_err(|err| format!("could not write {}: {err}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|err| format!("could not chmod {}: {err}", path.display()))
}

fn apply_runtime_overrides(staging: &Path, version: &str) -> Result<(), String> {
    for rel in [
        "dev",
        "proc",
        "sys",
        "system",
        "apex",
        "vendor",
        "product",
        "system_ext",
        "odm",
        "storage",
        "sdcard",
        "mnt",
        "tmp",
        "dev/shm",
        "root",
        "run/darky",
        "var/cache/darky",
        "data/data/dev.darky.darky",
        "data/user/0/dev.darky.darky",
        "usr/local/bin",
        "usr/local/sbin",
        "etc/darky",
        "etc/profile.d",
        "etc/apt/apt.conf.d",
        "etc/apt/sources.list.d",
    ] {
        fs::create_dir_all(staging.join(rel))
            .map_err(|err| format!("could not create rootfs directory {rel}: {err}"))?;
    }
    let _ = fs::set_permissions(staging.join("tmp"), fs::Permissions::from_mode(0o1777));

    write_guest_file(
        &staging.join("etc/apt/sources.list.d/debian.sources"),
        APT_SOURCES,
        0o644,
    )?;
    write_guest_file(
        &staging.join("etc/apt/apt.conf.d/99-darky"),
        APT_CONF,
        0o644,
    )?;
    write_guest_file(&staging.join("usr/sbin/policy-rc.d"), POLICY_RC_D, 0o755)?;
    let _ = fs::remove_file(staging.join("usr/local/sbin/darky-dpkg-hook"));
    let _ = fs::remove_file(staging.join("etc/zsh/zshrc.d/00-darky-osc7.zsh"));
    let _ = fs::remove_file(staging.join("etc/fish/conf.d/darky-osc7.fish"));
    write_guest_file(
        &staging.join("etc/resolv.conf"),
        "# Written by Darky at runtime.\nnameserver 1.1.1.1\nnameserver 8.8.8.8\n",
        0o644,
    )?;
    write_guest_file(&staging.join("etc/hostname"), "darky\n", 0o644)?;
    write_guest_file(
        &staging.join("etc/hosts"),
        "127.0.0.1 localhost\n::1 localhost\n",
        0o644,
    )?;

    // The guest reports its working directory through OSC 7 because proot
    // keeps the traced shell's kernel cwd at the launch directory.
    write_guest_file(
        &staging.join("etc/profile.d/00-darky-osc7.sh"),
        OSC7_SH,
        0o644,
    )?;

    let helper = staging.join("usr/local/bin/darky");
    if !helper.is_file() {
        return Err("Android guest rootfs is missing /usr/local/bin/darky".to_string());
    }
    let _ = fs::set_permissions(&helper, fs::Permissions::from_mode(0o755));
    for name in HELPER_SYMLINKS {
        let link = staging.join("usr/local/bin").join(name);
        let _ = fs::remove_file(&link);
        symlink("darky", &link)
            .map_err(|err| format!("could not create /usr/local/bin/{name}: {err}"))?;
    }

    write_guest_file(
        &staging.join("etc/darky/rootfs-version"),
        &format!("{version}\n"),
        0o600,
    )?;
    Ok(())
}

fn mark_fail(paths: &AndroidGuestPaths, message: &str) {
    let _ = fs::write(&paths.fail_marker, format!("{message}\n"));
    log::error!("Android guest setup failed: {message}");
}

fn swap_guest_tree(paths: &AndroidGuestPaths) -> Result<(), String> {
    let old_rootfs = paths.base.join("rootfs-old");
    let old_runtime = paths.base.join("runtime-old");
    let _ = fs::remove_dir_all(&old_rootfs);
    let _ = fs::remove_dir_all(&old_runtime);
    if paths.rootfs.exists() {
        fs::rename(&paths.rootfs, &old_rootfs)
            .map_err(|err| format!("could not move old rootfs aside: {err}"))?;
    }
    if paths.host_runtime.exists() {
        if let Err(err) = fs::rename(&paths.host_runtime, &old_runtime) {
            let _ = fs::rename(&old_rootfs, &paths.rootfs);
            return Err(format!("could not move old runtime aside: {err}"));
        }
    }
    if let Err(err) = fs::rename(&paths.rootfs_staging, &paths.rootfs) {
        if old_runtime.exists() && !paths.host_runtime.exists() {
            let _ = fs::rename(&old_runtime, &paths.host_runtime);
        }
        if old_rootfs.exists() && !paths.rootfs.exists() {
            let _ = fs::rename(&old_rootfs, &paths.rootfs);
        }
        return Err(format!("could not install extracted rootfs: {err}"));
    }
    if let Err(err) = fs::rename(&paths.runtime_staging, &paths.host_runtime) {
        let _ = fs::remove_dir_all(&paths.rootfs);
        if old_rootfs.exists() {
            let _ = fs::rename(&old_rootfs, &paths.rootfs);
        }
        if old_runtime.exists() && !paths.host_runtime.exists() {
            let _ = fs::rename(&old_runtime, &paths.host_runtime);
        }
        return Err(format!("could not install extracted runtime: {err}"));
    }
    let _ = fs::remove_dir_all(&old_rootfs);
    let _ = fs::remove_dir_all(&old_runtime);
    Ok(())
}

fn seed_guest_home(paths: &AndroidGuestPaths) {
    for name in [".profile", ".bashrc"] {
        let source = paths.rootfs.join("root").join(name);
        let dest = paths.host_home.join(name);
        if dest.exists() || !source.is_file() {
            continue;
        }
        if let Ok(contents) = fs::read(&source) {
            if fs::write(&dest, contents).is_ok() {
                let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o644));
            }
        }
    }
}

fn cleanup_legacy_guest_data(paths: &AndroidGuestPaths) {
    let legacy_agent = legacy_agent_name();
    let legacy_home = paths.host_home.join(format!(".{legacy_agent}"));
    let legacy_shell = legacy_home.join("shell");
    let new_link = paths.host_home.join(".config/darky/shell");
    if new_link.symlink_metadata().is_err() {
        if let Ok(target) = fs::read_link(&legacy_shell) {
            if let Some(name) = target.file_name().and_then(|name| name.to_str()) {
                if ["bash", "sh"].contains(&name) {
                    let usr = format!("/usr/bin/{name}");
                    let bin = format!("/bin/{name}");
                    let guest = if darky_core::pty::guest_to_host(&usr).is_file() {
                        usr
                    } else if darky_core::pty::guest_to_host(&bin).is_file() {
                        bin
                    } else {
                        usr
                    };
                    if let Some(parent) = new_link.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let _ = fs::remove_file(&new_link);
                    let _ = symlink(guest, &new_link);
                }
            }
        }
    }
    let _ = fs::remove_dir_all(&legacy_home);
    let _ = fs::remove_dir_all(paths.base.join("apps").join(format!("com.{legacy_agent}")));

    let _ = fs::remove_dir_all(paths.base.join("usr"));
    let _ = fs::remove_dir_all(paths.base.join("usr-old"));
    let _ = fs::remove_dir_all(paths.base.join("usr-staging"));
    if let Some(data) = paths.host_cache.parent() {
        let _ = fs::remove_dir_all(data.join(format!("{legacy_agent}-rootfs")));
    }
    for name in [
        format!(".{legacy_agent}-ready"),
        format!(".{legacy_agent}-fail"),
        format!(".darky-{legacy_agent}-launch"),
        ".darky-bootstrap.zip".to_string(),
        ".darky-runtime.zip".to_string(),
    ] {
        let _ = fs::remove_file(paths.base.join(name));
    }
}

fn asset_version_rootfs_digest(version: &str) -> Option<&str> {
    version
        .split('+')
        .find_map(|part| part.strip_prefix("rootfs."))
}

fn swap_runtime_tree(paths: &AndroidGuestPaths) -> Result<(), String> {
    let old_runtime = paths.base.join("runtime-old");
    let _ = fs::remove_dir_all(&old_runtime);
    if paths.host_runtime.exists() {
        fs::rename(&paths.host_runtime, &old_runtime)
            .map_err(|err| format!("could not move old runtime aside: {err}"))?;
    }
    if let Err(err) = fs::rename(&paths.runtime_staging, &paths.host_runtime) {
        if old_runtime.exists() && !paths.host_runtime.exists() {
            let _ = fs::rename(&old_runtime, &paths.host_runtime);
        }
        return Err(format!("could not install extracted runtime: {err}"));
    }
    let _ = fs::remove_dir_all(&old_runtime);
    Ok(())
}

fn configure_guest_fastfetch() {
    match crate::integrations::ensure_fastfetch_config() {
        Ok(true) => log::info!("configured fastfetch for a phone-size terminal"),
        Ok(false) => {}
        Err(err) => log::warn!("could not configure fastfetch: {err}"),
    }
}

fn extract_android_assets(
    manager: &ndk::asset::AssetManager,
    paths: &AndroidGuestPaths,
) -> Result<(), String> {
    let abi = android_abi();
    if abi == "unsupported" {
        return Err("this Android ABI is not supported by the bundled Debian guest".to_string());
    }
    let version = read_asset_string(manager, &format!("android/{abi}/version"))?;
    let version = version.trim().to_string();
    let current = fs::read_to_string(&paths.version_marker)
        .ok()
        .map(|value| value.trim().to_string());
    let rootfs_ready = paths.rootfs.join("etc/debian_version").is_file()
        && paths.rootfs.join("usr/local/bin/darky").is_file();
    let complete = rootfs_ready
        && paths.host_runtime.join("bin/proot").is_file()
        && current.as_deref() == Some(version.as_str());
    if complete {
        cleanup_legacy_guest_data(paths);
        seed_guest_home(paths);
        let _ = write_guest_network_config(paths);
        configure_guest_fastfetch();
        let _ = fs::write(&paths.ready_marker, "ready\n");
        return Ok(());
    }

    // When only the host runtime changed (for example a proot fix) keep the
    // user's existing Debian rootfs and installed packages instead of
    // replacing the whole guest tree.
    let runtime_only = rootfs_ready
        && current.as_deref().is_some_and(|old| {
            match (
                asset_version_rootfs_digest(old),
                asset_version_rootfs_digest(&version),
            ) {
                (Some(old_rootfs), Some(new_rootfs)) => old_rootfs == new_rootfs,
                _ => false,
            }
        });
    if runtime_only {
        log::info!("updating Debian guest runtime for {abi}");
        let runtime_tmp = paths.base.join(".darky-guest-runtime.zip");
        let result = (|| -> Result<(), String> {
            let _ = fs::remove_dir_all(&paths.runtime_staging);
            fs::create_dir_all(&paths.runtime_staging).map_err(|err| {
                format!("could not create runtime staging directory: {err}")
            })?;
            open_asset_bytes(manager, &format!("android/{abi}/runtime.zip"), &runtime_tmp)?;
            extract_zip(&runtime_tmp, &paths.runtime_staging)?;
            swap_runtime_tree(paths)?;
            apply_runtime_overrides(&paths.rootfs, &version)?;
            Ok(())
        })();
        let _ = fs::remove_file(&runtime_tmp);
        let _ = fs::remove_dir_all(&paths.runtime_staging);
        result?;
        cleanup_legacy_guest_data(paths);
        seed_guest_home(paths);
        let _ = write_guest_network_config(paths);
        configure_guest_fastfetch();
        fs::write(&paths.ready_marker, "ready\n")
            .map_err(|err| format!("could not write ready marker: {err}"))?;
        spawn_guest_package_repair();
        return Ok(());
    }

    log::info!("extracting Debian guest userland for {abi}");
    let _ = fs::remove_dir_all(&paths.rootfs_staging);
    let _ = fs::remove_dir_all(&paths.runtime_staging);
    fs::create_dir_all(&paths.rootfs_staging)
        .map_err(|err| format!("could not create rootfs staging directory: {err}"))?;
    fs::create_dir_all(&paths.runtime_staging)
        .map_err(|err| format!("could not create runtime staging directory: {err}"))?;
    let rootfs_tmp = paths.base.join(".darky-guest-rootfs.zip");
    let runtime_tmp = paths.base.join(".darky-guest-runtime.zip");
    let cleanup = |paths: &AndroidGuestPaths, rootfs: &Path, runtime: &Path| {
        let _ = fs::remove_file(rootfs);
        let _ = fs::remove_file(runtime);
        let _ = fs::remove_dir_all(&paths.rootfs_staging);
        let _ = fs::remove_dir_all(&paths.runtime_staging);
    };
    let result = (|| -> Result<(), String> {
        open_asset_bytes(manager, &format!("android/{abi}/rootfs.zip"), &rootfs_tmp)?;
        extract_zip(&rootfs_tmp, &paths.rootfs_staging)?;
        open_asset_bytes(manager, &format!("android/{abi}/runtime.zip"), &runtime_tmp)?;
        extract_zip(&runtime_tmp, &paths.runtime_staging)?;
        apply_runtime_overrides(&paths.rootfs_staging, &version)?;
        swap_guest_tree(paths)?;
        cleanup_legacy_guest_data(paths);
        seed_guest_home(paths);
        Ok(())
    })();
    cleanup(paths, &rootfs_tmp, &runtime_tmp);
    result?;
    let _ = write_guest_network_config(paths);
    configure_guest_fastfetch();
    fs::write(&paths.ready_marker, "ready\n")
        .map_err(|err| format!("could not write ready marker: {err}"))?;
    Ok(())
}

/// After a runtime update, finish any dpkg transaction that was left
/// half-configured by an older proot hard-link bug. Runs in the background
/// once the guest is ready so it never delays app startup.
fn run_guest_package_command(args: &[&str]) -> Result<std::process::Output, String> {
    let mut argv = vec![
        "/usr/bin/env".to_string(),
        "DEBIAN_FRONTEND=noninteractive".to_string(),
    ];
    argv.extend(args.iter().map(|arg| (*arg).to_string()));
    darky_core::pty::run_android_guest(&argv)
}

fn spawn_guest_package_repair() {
    let spawn = thread::Builder::new()
        .name("darky-guest-repair".into())
        .spawn(|| {
            let dpkg = darky_core::pty::guest_to_host("/usr/bin/dpkg");
            if !dpkg.is_file() {
                return;
            }
            match run_guest_package_command(&["/usr/bin/dpkg", "--audit"]) {
                Ok(output) if output.status.success() && output.stdout.is_empty() => return,
                Ok(output) if !output.status.success() => {
                    log::warn!("guest package audit failed with status {}", output.status);
                    return;
                }
                Ok(_) => {}
                Err(err) => {
                    log::warn!("guest package audit failed: {err}");
                    return;
                }
            }
            let need_apt = match run_guest_package_command(&["/usr/bin/dpkg", "--configure", "-a"]) {
                Ok(output) if output.status.success() => false,
                Ok(output) => {
                    log::warn!("guest dpkg configure failed with status {}", output.status);
                    true
                }
                Err(err) => {
                    log::warn!("guest package repair failed: {err}");
                    true
                }
            };
            if need_apt {
                match run_guest_package_command(&[
                    "/usr/bin/apt-get",
                    "--fix-broken",
                    "--yes",
                    "install",
                ]) {
                    Ok(output) if output.status.success() => {}
                    Ok(output) => log::warn!(
                        "guest apt package repair failed with status {}",
                        output.status
                    ),
                    Err(err) => log::warn!("guest apt package repair failed: {err}"),
                }
            }
        });
    if let Err(err) = spawn {
        log::warn!("could not start guest package repair thread: {err}");
    }
}

fn start_android_guest_setup(app: &AndroidApp, paths: AndroidGuestPaths) {
    let manager = app.asset_manager();
    let fail_paths = paths.clone();
    let spawn = thread::Builder::new()
        .name("darky-android-guest".into())
        .spawn(move || {
            if let Err(err) = extract_android_assets(&manager, &paths) {
                mark_fail(&paths, &err);
            }
        });
    if let Err(err) = spawn {
        mark_fail(
            &fail_paths,
            &format!("could not start Android guest setup thread: {err}"),
        );
    }
}

fn valid_dns_server(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 64 || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let base = trimmed.split('%').next().unwrap_or(trimmed);
    base.parse::<std::net::IpAddr>().is_ok()
}

fn android_dns_servers() -> Option<Vec<String>> {
    let servers = with_activity(|env, activity| -> jni::errors::Result<Vec<String>> {
        let service = env.new_string("connectivity")?;
        let manager = env
            .call_method(
                activity,
                jni_str!("getSystemService"),
                jni_sig!((java.lang.String) -> java.lang.Object),
                &[JValue::Object(service.as_ref())],
            )?
            .l()?;
        if manager.is_null() {
            return Ok(Vec::new());
        }
        let network = env
            .call_method(
                &manager,
                jni_str!("getActiveNetwork"),
                jni_sig!("()Landroid/net/Network;"),
                &[],
            )?
            .l()?;
        if network.is_null() {
            return Ok(Vec::new());
        }
        let properties = env
            .call_method(
                &manager,
                jni_str!("getLinkProperties"),
                jni_sig!("(Landroid/net/Network;)Landroid/net/LinkProperties;"),
                &[JValue::Object(network.as_ref())],
            )?
            .l()?;
        if properties.is_null() {
            return Ok(Vec::new());
        }
        let list = env
            .call_method(
                &properties,
                jni_str!("getDnsServers"),
                jni_sig!("()Ljava/util/List;"),
                &[],
            )?
            .l()?;
        if list.is_null() {
            return Ok(Vec::new());
        }
        let count = env
            .call_method(&list, jni_str!("size"), jni_sig!("()I"), &[])?
            .i()?;
        let mut out = Vec::new();
        for index in 0..count.clamp(0, 8) {
            let address = env
                .call_method(
                    &list,
                    jni_str!("get"),
                    jni_sig!("(I)Ljava/lang/Object;"),
                    &[JValue::Int(index)],
                )?
                .l()?;
            if address.is_null() {
                continue;
            }
            let text = env
                .call_method(
                    &address,
                    jni_str!("getHostAddress"),
                    jni_sig!("()Ljava/lang/String;"),
                    &[],
                )?
                .l()?;
            if text.is_null() {
                continue;
            }
            out.push(java_string(env, &text)?);
        }
        Ok(out)
    })?;
    Some(servers)
}

fn write_atomic_file(path: &Path, content: &str, mode: u32) -> Result<(), String> {
    if let Ok(existing) = fs::read(path) {
        if existing == content.as_bytes() {
            return Ok(());
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
    }
    let sequence = ATOMIC_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("tmp");
    let tmp = path.with_file_name(format!(
        ".{name}.{}.{nanos}.{sequence}.tmp",
        std::process::id()
    ));
    let result = (|| -> Result<(), String> {
        fs::write(&tmp, content)
            .map_err(|err| format!("could not write {}: {err}", tmp.display()))?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))
            .map_err(|err| format!("could not chmod {}: {err}", tmp.display()))?;
        fs::rename(&tmp, path).map_err(|err| format!("could not replace {}: {err}", path.display()))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn write_guest_network_config(paths: &AndroidGuestPaths) -> Result<(), String> {
    let rootfs = &paths.rootfs;
    if !rootfs.join("etc/debian_version").is_file() {
        return Ok(());
    }
    let mut dns = android_dns_servers().unwrap_or_default();
    dns.retain(|server| valid_dns_server(server));
    let mut normalized: Vec<String> = Vec::new();
    for server in dns {
        let base = server
            .trim()
            .split('%')
            .next()
            .unwrap_or(server.trim())
            .to_string();
        if !normalized.contains(&base) {
            normalized.push(base);
        }
    }
    if normalized.is_empty() {
        normalized = DEFAULT_DNS
            .iter()
            .map(|server| (*server).to_string())
            .collect();
    }
    let mut resolv = String::from("# Written by Darky.\n");
    for server in normalized {
        resolv.push_str(&format!("nameserver {server}\n"));
    }
    write_atomic_file(&rootfs.join("etc/resolv.conf"), &resolv, 0o644)?;
    write_atomic_file(
        &rootfs.join("etc/hosts"),
        "127.0.0.1 localhost\n::1 localhost\n",
        0o644,
    )?;
    Ok(())
}

fn start_guest_network_watcher(paths: AndroidGuestPaths) {
    let spawn = thread::Builder::new()
        .name("darky-guest-network".into())
        .spawn(move || loop {
            thread::sleep(Duration::from_secs(5));
            if paths.rootfs.join("etc/debian_version").is_file() {
                if let Err(err) = write_guest_network_config(&paths) {
                    log::warn!("could not refresh Android guest DNS: {err}");
                }
                // A package installed with apt after launch (for example
                // fastfetch) gets its config as soon as this watcher sees it.
                configure_guest_fastfetch();
            }
        });
    if let Err(err) = spawn {
        log::warn!("could not start Android guest network watcher: {err}");
    }
}

fn java_file_path(
    env: &mut jni::Env<'_>,
    file: &JObject<'_>,
) -> jni::errors::Result<Option<PathBuf>> {
    if file.is_null() {
        return Ok(None);
    }
    let path = env
        .call_method(
            file,
            jni_str!("getAbsolutePath"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    if path.is_null() {
        return Ok(None);
    }
    let text = java_string(env, &path)?;
    let text = text.trim();
    if text.is_empty() {
        Ok(None)
    } else {
        Ok(Some(PathBuf::from(text)))
    }
}

fn android_external_storage_root() -> Option<PathBuf> {
    let result = with_activity(|env, _| {
        let env_class = env.find_class(jni_str!("android/os/Environment"))?;
        let file = env
            .call_static_method(
                &env_class,
                jni_str!("getExternalStorageDirectory"),
                jni_sig!("()Ljava/io/File;"),
                &[],
            )?
            .l()?;
        java_file_path(env, &file)
    });
    result.flatten()
}

fn android_external_files_dir() -> Option<PathBuf> {
    let result = with_activity(|env, activity| {
        let null = JObject::null();
        let file = env
            .call_method(
                activity,
                jni_str!("getExternalFilesDir"),
                jni_sig!("(Ljava/lang/String;)Ljava/io/File;"),
                &[JValue::Object(&null)],
            )?
            .l()?;
        java_file_path(env, &file)
    });
    result.flatten()
}

fn request_runtime_storage_permission() {
    let app = APP.read().ok().and_then(|guard| guard.clone());
    let Some(app) = app else {
        return;
    };
    app.run_on_java_main_thread(Box::new(move || {
        let result = with_activity_checked(|env, activity| {
            let mut missing = Vec::new();
            for name in [
                "android.permission.READ_EXTERNAL_STORAGE",
                "android.permission.WRITE_EXTERNAL_STORAGE",
            ] {
                let permission = env.new_string(name)?;
                let granted = env
                    .call_method(
                        activity,
                        jni_str!("checkSelfPermission"),
                        jni_sig!((java.lang.String) -> jint),
                        &[JValue::Object(permission.as_ref())],
                    )?
                    .i()?;
                if granted != 0 {
                    missing.push(permission);
                }
            }
            if missing.is_empty() {
                return Ok(());
            }
            let string_class = env.find_class(jni_str!("java/lang/String"))?;
            let empty = env.new_string("")?;
            let array = env.new_object_array(missing.len() as i32, &string_class, &empty)?;
            for (index, permission) in missing.iter().enumerate() {
                let _ = array.set_element(env, index, permission);
            }
            env.call_method(
                activity,
                jni_str!("requestPermissions"),
                jni_sig!(([java.lang.String], jint) -> void),
                &[JValue::Object(array.as_ref()), JValue::Int(7)],
            )?;
            Ok(())
        });
        if let Some(Err(err)) = result {
            log::warn!("could not request storage permission: {err:?}");
        }
    }));
}

/// Ask once per process for shared-storage access so Android's own files
/// (for example `/sdcard/Download`) are usable like on a desktop shell.
pub fn ensure_storage_access() {
    if STORAGE_ACCESS_REQUESTED.swap(true, Ordering::SeqCst) {
        return;
    }
    request_runtime_storage_permission();
}

fn request_storage_permission() {
    let app = APP.read().ok().and_then(|guard| guard.clone());
    let Some(app) = app else {
        return;
    };
    let sdk = android_sdk_int();
    if sdk < 30 {
        request_runtime_storage_permission();
        return;
    }
    app.run_on_java_main_thread(Box::new(move || {
        let result = with_activity_checked(|env, activity| {
            let env_class = env.find_class(jni_str!("android/os/Environment"))?;
            let manager = env
                .call_static_method(
                    &env_class,
                    jni_str!("isExternalStorageManager"),
                    jni_sig!("()Z"),
                    &[],
                )?
                .z()?;
            if manager {
                return Ok(());
            }
            let uri_class = env.find_class(jni_str!("android/net/Uri"))?;
            let package = env.new_string("package:dev.darky.darky")?;
            let uri = env
                .call_static_method(
                    &uri_class,
                    jni_str!("parse"),
                    jni_sig!((java.lang.String) -> android.net.Uri),
                    &[JValue::Object(package.as_ref())],
                )?
                .l()?;
            let action =
                env.new_string("android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION")?;
            let intent_class = env.find_class(jni_str!("android/content/Intent"))?;
            let intent = env.new_object(
                &intent_class,
                jni_sig!((java.lang.String) -> void),
                &[JValue::Object(action.as_ref())],
            )?;
            env.call_method(
                &intent,
                jni_str!("setData"),
                jni_sig!((android.net.Uri) -> android.content.Intent),
                &[JValue::Object(uri.as_ref())],
            )?;
            env.call_method(
                activity,
                jni_str!("startActivity"),
                jni_sig!((android.content.Intent) -> void),
                &[JValue::Object(intent.as_ref())],
            )?;
            Ok(())
        });
        if let Some(Err(err)) = result {
            log::warn!("could not request storage permission: {err:?}");
        }
    }));
}

/// Start the foreground service that keeps the guest alive in the background.
pub fn start_session_service() {
    let result = with_activity_checked(|env, activity| {
        env.call_method(
            activity,
            jni_str!("startSessionService"),
            jni_sig!("()V"),
            &[],
        )?;
        Ok(())
    });
    if let Some(Err(err)) = result {
        log::warn!("could not start Android session service: {err:?}");
    }
}

pub fn stop_session_service() {
    let result = with_activity_checked(|env, activity| {
        env.call_method(
            activity,
            jni_str!("stopSessionService"),
            jni_sig!("()V"),
            &[],
        )?;
        Ok(())
    });
    if let Some(Err(err)) = result {
        log::warn!("could not stop Android session service: {err:?}");
    }
}

/// Ask for POST_NOTIFICATIONS on Android 13+ (the Java side checks the SDK).
pub fn request_notification_permission() {
    let app = APP.read().ok().and_then(|guard| guard.clone());
    let Some(app) = app else {
        return;
    };
    app.run_on_java_main_thread(Box::new(|| {
        let result = with_activity_checked(|env, activity| {
            env.call_method(
                activity,
                jni_str!("requestNotificationPermission"),
                jni_sig!("()V"),
                &[],
            )?;
            Ok(())
        });
        if let Some(Err(err)) = result {
            log::warn!("could not request notification permission: {err:?}");
        }
    }));
}

/// Open Android's app-details screen so the user can set battery usage to
/// Unrestricted and allow background activity.
pub fn open_app_settings() {
    open_android_settings(
        "android.settings.APPLICATION_DETAILS_SETTINGS",
        Some("package:dev.darky.darky"),
    );
}

/// Open Developer options, where Android 12+ exposes the Phantom Process
/// Killer toggle ("Disable child process restrictions").
pub fn open_developer_settings() {
    open_android_settings("android.settings.APPLICATION_DEVELOPMENT_SETTINGS", None);
}

fn open_android_settings(action_name: &str, data_uri: Option<&str>) {
    let Some(app) = APP.read().ok().and_then(|guard| guard.clone()) else {
        log::warn!("could not open Android settings: Activity unavailable");
        return;
    };
    let action_name = action_name.to_string();
    let data_uri = data_uri.map(|uri| uri.to_string());
    app.run_on_java_main_thread(Box::new(move || {
        let result = with_activity_checked(|env, activity| {
            let action = env.new_string(&action_name)?;
            let intent_class = env.find_class(jni_str!("android/content/Intent"))?;
            let intent = env.new_object(
                &intent_class,
                jni_sig!((java.lang.String) -> void),
                &[JValue::Object(action.as_ref())],
            )?;
            if let Some(uri_text) = data_uri.as_deref() {
                let uri_class = env.find_class(jni_str!("android/net/Uri"))?;
                let text = env.new_string(uri_text)?;
                let uri = env
                    .call_static_method(
                        &uri_class,
                        jni_str!("parse"),
                        jni_sig!((java.lang.String) -> android.net.Uri),
                        &[JValue::Object(text.as_ref())],
                    )?
                    .l()?;
                env.call_method(
                    &intent,
                    jni_str!("setData"),
                    jni_sig!((android.net.Uri) -> android.content.Intent),
                    &[JValue::Object(uri.as_ref())],
                )?;
            }
            env.call_method(
                activity,
                jni_str!("startActivity"),
                jni_sig!((android.content.Intent) -> void),
                &[JValue::Object(intent.as_ref())],
            )?;
            Ok(())
        });
        match result {
            Some(Ok(())) => {}
            Some(Err(err)) => log::warn!("could not open Android settings {action_name}: {err:?}"),
            None => log::warn!("could not open Android settings {action_name}: Activity unavailable"),
        }
    }));
}

/// Register the event-loop proxy used to deliver notification clicks.
pub fn set_event_proxy(proxy: winit::event_loop::EventLoopProxy) {
    let pending = NOTIFICATION_CLICKS
        .lock()
        .map(|queue| !queue.is_empty())
        .unwrap_or(false);
    if let Ok(mut slot) = NOTIFICATION_PROXY.write() {
        *slot = Some(proxy.clone());
    }
    if pending {
        proxy.wake_up();
    }
}

/// Wake the winit event loop from a helper worker thread.
pub fn wake_event_loop() {
    if let Ok(slot) = NOTIFICATION_PROXY.read() {
        if let Some(proxy) = slot.as_ref() {
            proxy.wake_up();
        }
    }
}

/// Drain notification ids clicked while the Java UI was active.
pub fn take_notification_clicks() -> Vec<String> {
    NOTIFICATION_CLICKS
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

fn queue_notification_click(id: String) {
    if id.is_empty() {
        return;
    }
    if let Ok(mut queue) = NOTIFICATION_CLICKS.lock() {
        if queue.len() >= 16 {
            queue.remove(0);
        }
        queue.push(id);
    }
    if let Ok(slot) = NOTIFICATION_PROXY.read() {
        if let Some(proxy) = slot.as_ref() {
            proxy.wake_up();
        }
    }
}

/// JNI entry point called by `DarkyActivity.nativeOnNotificationClicked`.
///
/// The notification id is queued for the winit event loop; the callback may
/// arrive before the event loop proxy has been registered (cold start).
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnNotificationClicked<'local>(
    mut unowned_env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    id: JString<'local>,
) {
    let _ = unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            let text = java_string(env, &id)?;
            queue_notification_click(text);
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>();
}

/// JNI entry point called by `DarkyActivity.nativeOnFilePicked`. A null or
/// empty name means the picker was cancelled or failed.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnFilePicked<'local>(
    mut unowned_env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    name: JString<'local>,
) {
    let _ = unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            let raw = name.as_raw();
            let result = if raw.is_null() {
                None
            } else {
                let text = java_string(env, &name)?;
                if text.is_empty() {
                    None
                } else {
                    Some(text)
                }
            };
            deliver_pick_result(result);
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>();
}

/// JNI entry point called by `DarkyActivity.nativeOnRcIntent` after the
/// Activity validated the opt-in flag and token.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnRcIntent<'local>(
    mut unowned_env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    command: JString<'local>,
) {
    let _ = unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            let raw = command.as_raw();
            if raw.is_null() {
                return Ok(());
            }
            let text = java_string(env, &command)?;
            let trimmed = text.trim();
            let parsed = if trimmed.starts_with('{') {
                crate::rc::parse_command_json(trimmed)
            } else {
                parse_shell_words(trimmed)
                    .and_then(|words| crate::rc::command_from_args(&words))
            };
            match parsed {
                Ok(cmd) => crate::rc::submit_command_async(cmd),
                Err(err) => log::warn!("ignoring invalid RUN_COMMAND intent: {err}"),
            }
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>();
}

/// Vibrate for `ms` milliseconds (remote-control `vibrate` command).
pub fn vibrate(ms: u64) {
    let result = with_activity_checked(|env, activity| {
        env.call_method(
            activity,
            jni_str!("vibrate"),
            jni_sig!("(J)V"),
            &[JValue::Long(ms.clamp(1, 5000) as i64)],
        )?;
        Ok(())
    });
    if let Some(Err(err)) = result {
        log::warn!("could not trigger Android vibration: {err:?}");
    }
}

/// Ring the terminal bell on Android: haptic short vibration or beep tone.
pub fn trigger_bell(mode: darky_core::profiles::BellMode) {
    let code: i32 = match mode {
        darky_core::profiles::BellMode::Haptic => 1,
        darky_core::profiles::BellMode::Audible => 2,
        _ => return,
    };
    let result = with_activity_checked(|env, activity| {
        env.call_method(
            activity,
            jni_str!("triggerBell"),
            jni_sig!("(I)V"),
            &[JValue::Int(code)],
        )?;
        Ok(())
    });
    if let Some(Err(err)) = result {
        log::warn!("could not trigger Android bell: {err:?}");
    }
}

/// Post a notification from OSC 9 / 99 / 777 through NotificationManager.
#[allow(dead_code)]
pub fn post_notification(title: &str, body: &str) {
    post_notification_rich(title, body, None, 1);
}

/// Post a Kitty OSC 99 notification with id and urgency metadata.
pub fn post_notification_rich(title: &str, body: &str, id: Option<&str>, urgency: u8) {
    let result = with_activity_checked(|env, activity| {
        let title = env.new_string(title)?;
        let body = env.new_string(body)?;
        let id_obj = match id {
            Some(id) => Some(env.new_string(id)?),
            None => None,
        };
        let null = JObject::null();
        let id_arg = match &id_obj {
            Some(id) => JValue::Object(id.as_ref()),
            None => JValue::Object(null.as_ref()),
        };
        let urgency = i32::from(urgency.min(2));
        env.call_method(
            activity,
            jni_str!("postSessionNotificationRich"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;I)V"),
            &[
                JValue::Object(title.as_ref()),
                JValue::Object(body.as_ref()),
                id_arg,
                JValue::Int(urgency),
            ],
        )?;
        Ok(())
    });
    if let Some(Err(err)) = result {
        log::warn!("could not post Android notification: {err:?}");
    }
}

fn set_wake_lock(enable: bool) {
    let result = with_activity_checked(|env, activity| {
        env.call_method(
            activity,
            jni_str!("setSessionWakeLock"),
            jni_sig!("(Z)V"),
            &[JValue::Bool(enable)],
        )?;
        Ok(())
    });
    if let Some(Err(err)) = result {
        log::warn!("could not update wake lock: {err:?}");
    }
}

fn setup_android_storage_links(paths: &AndroidGuestPaths) -> Result<(), String> {
    let storage = paths.host_home.join("storage");
    // Preserve user files and custom links inside ~/storage: only create the
    // directory when missing and refresh the standard symlinks below.
    if storage.exists() {
        // Follow a user-supplied symlink to a directory so a custom location
        // for ~/storage keeps working, but never delete non-directories.
        if !storage.is_dir() {
            return Err(format!(
                "{} exists but is not a directory",
                storage.display()
            ));
        }
    } else {
        fs::create_dir_all(&storage)
            .map_err(|err| format!("could not create {}: {err}", storage.display()))?;
    }
    let root =
        android_external_storage_root().unwrap_or_else(|| PathBuf::from("/storage/emulated/0"));
    let root = root.to_string_lossy().trim_end_matches('/').to_string();
    let target = |rel: &str| {
        if rel.is_empty() {
            root.clone()
        } else {
            format!("{root}/{rel}")
        }
    };
    let app_files = android_external_files_dir()
        .map(|path| path.to_string_lossy().trim_end_matches('/').to_string())
        .unwrap_or_else(|| target("Android/data/dev.darky.darky/files"));
    let media = target("Android/media/dev.darky.darky");
    let shared = root.clone();
    let links = [
        ("shared", shared),
        ("documents", target("Documents")),
        ("downloads", target("Download")),
        ("dcim", target("DCIM")),
        ("pictures", target("Pictures")),
        ("music", target("Music")),
        ("movies", target("Movies")),
        ("podcasts", target("Podcasts")),
        ("audiobooks", target("Audiobooks")),
        ("external-0", app_files),
        ("media-0", media),
    ];
    for (name, target) in links {
        let link = storage.join(name);
        match link.symlink_metadata() {
            Ok(meta) if meta.file_type().is_symlink() => {
                if fs::read_link(&link).ok().as_deref() == Some(Path::new(&target)) {
                    continue;
                }
                fs::remove_file(&link)
                    .map_err(|err| format!("could not replace storage link {name}: {err}"))?;
            }
            Ok(_) => {
                // Leave a user-created file or directory with a standard name
                // alone rather than destroying it.
                log::warn!(
                    "keeping non-symlink path while preparing storage link {}",
                    link.display()
                );
                continue;
            }
            Err(_) => {}
        }
        symlink(&target, &link)
            .map_err(|err| format!("could not create storage link {name}: {err}"))?;
    }
    Ok(())
}

fn setup_android_storage_links_current() -> Result<(), String> {
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.clone())
    else {
        return Err("Android guest paths are not initialized".to_string());
    };
    setup_android_storage_links(&paths)
}

fn url_allowed(url: &str) -> bool {
    if url.is_empty() || url.chars().any(|c| c.is_control()) {
        return false;
    }
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || lower.starts_with("tel:")
        || lower.starts_with("sms:")
        || lower.starts_with("geo:")
    {
        return true;
    }
    if let Some(rest) = lower.strip_prefix("content://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        return authority == "dev.darky.darky" || authority.starts_with("dev.darky.darky.");
    }
    false
}

fn dispatch_android_helper(args: &[String]) -> (i32, String, String) {
    let Some(command) = args.first().map(String::as_str) else {
        return (0, String::new(), String::new());
    };
    match command {
        "open-url" => {
            let url = args[1..].join(" ");
            if url.is_empty() {
                return (
                    1,
                    String::new(),
                    "Darky helper: open-url needs a URL\n".to_string(),
                );
            }
            if !url_allowed(&url) {
                return (
                    1,
                    String::new(),
                    format!("Darky helper: unsupported URL: {url}\n"),
                );
            }
            open_url(&url);
            (0, String::new(), String::new())
        }
        "clipboard-get" => match clipboard_load() {
            Some(text) => (0, text, String::new()),
            None => (0, String::new(), String::new()),
        },
        "clipboard-set" => {
            let text = args[1..].join(" ");
            if clipboard_store(&text) {
                (0, String::new(), String::new())
            } else {
                (
                    1,
                    String::new(),
                    "Darky helper: could not write the Android clipboard\n".to_string(),
                )
            }
        }
        "setup-storage" => {
            if let Err(err) = setup_android_storage_links_current() {
                return (1, String::new(), format!("Darky helper: {err}\n"));
            }
            request_storage_permission();
            (0, String::new(), String::new())
        }
        "wake-lock" => {
            set_wake_lock(true);
            (0, String::new(), String::new())
        }
        "wake-unlock" => {
            set_wake_lock(false);
            (0, String::new(), String::new())
        }
        "rc" => match crate::rc::command_from_args(&args[1..]) {
            Ok(command) => {
                let reply = crate::rc::submit_command(command, Duration::from_secs(10));
                let body = serde_json::to_string(&reply)
                    .map(|json| format!("{json}\n"))
                    .unwrap_or_else(|_| "{}\n".to_string());
                if reply.ok {
                    (0, body, String::new())
                } else {
                    let message = reply.error.unwrap_or_else(|| "remote command failed".to_string());
                    (1, body, format!("Darky helper: {message}\n"))
                }
            }
            Err(err) => (
                1,
                String::new(),
                format!("Darky helper: invalid rc command: {err}\n"),
            ),
        },
        "share" => {
            let raw = args[1..].join(" ");
            let guest = raw.trim();
            if guest.is_empty() {
                return (
                    1,
                    String::new(),
                    "Darky helper: share needs a file path\n".to_string(),
                );
            }
            let expanded = expand_guest_path(guest);
            let host = darky_core::pty::guest_to_host(&expanded);
            if !host.is_file() {
                return (
                    1,
                    String::new(),
                    format!("Darky helper: file not found: {guest}\n"),
                );
            }
            if share_file(&host) {
                (0, String::new(), String::new())
            } else {
                (
                    1,
                    String::new(),
                    format!("Darky helper: could not share {guest}\n"),
                )
            }
        }
        "pick-file" => match pick_file() {
            Some(path) => (0, format!("{path}\n"), String::new()),
            None => (
                1,
                String::new(),
                "Darky helper: no file picked\n".to_string(),
            ),
        },
        "rc-intent-enable" => {
            let token = args.get(1).map(String::as_str).unwrap_or("").trim();
            if token.is_empty() {
                return (
                    1,
                    String::new(),
                    "Darky helper: rc-intent-enable needs a token\n".to_string(),
                );
            }
            if configure_rc_intent(true, Some(token)) {
                (0, String::new(), String::new())
            } else {
                (
                    1,
                    String::new(),
                    "Darky helper: could not enable rc intent bridge\n".to_string(),
                )
            }
        }
        "rc-intent-disable" => {
            if configure_rc_intent(false, None) {
                (0, String::new(), String::new())
            } else {
                (
                    1,
                    String::new(),
                    "Darky helper: could not disable rc intent bridge\n".to_string(),
                )
            }
        }
        "version" => (0, format!("{}\n", env!("CARGO_PKG_VERSION")), String::new()),
        "help" | "--help" | "-h" => (
            0,
            "Darky helper commands: open-url <url>, clipboard-get, clipboard-set <text>, setup-storage, wake-lock, wake-unlock, rc <subcommand>, share <file>, pick-file, rc-intent-enable <token>, rc-intent-disable, version, help\n"
                .to_string(),
            String::new(),
        ),
        other => (
            1,
            String::new(),
            format!("Darky helper: unsupported command: {other}\n"),
        ),
    }
}

fn read_helper_command(stream: &mut UnixStream) -> Result<(String, bool), (bool, String)> {
    let mut prefix = [0u8; 4];
    let mut filled = 0;
    while filled < prefix.len() {
        match stream.read(&mut prefix[filled..]) {
            Ok(0) if filled == 0 => return Ok((String::new(), false)),
            Ok(0) => {
                let end = prefix[..filled]
                    .iter()
                    .position(|byte| *byte == 0)
                    .unwrap_or(filled);
                return Ok((
                    String::from_utf8_lossy(&prefix[..end]).into_owned(),
                    false,
                ));
            }
            Ok(n) => {
                filled += n;
                // A legacy short command ending in NUL (e.g. "ls\0") fits
                // inside the prefix; don't block waiting for more bytes.
                if let Some(end) = prefix[..filled].iter().position(|byte| *byte == 0) {
                    return Ok((
                        String::from_utf8_lossy(&prefix[..end]).into_owned(),
                        false,
                    ));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err((false, format!("read error: {err}"))),
        }
    }
    if &prefix == helper_proto::HELPER_MAGIC {
        let mut len_bytes = [0u8; 4];
        if let Err(err) = stream.read_exact(&mut len_bytes) {
            return Err((true, format!("read error: {err}")));
        }
        let len = u32::from_be_bytes(len_bytes) as usize;
        if len > helper_proto::HELPER_MAX_FRAME {
            return Err((true, "helper command too large".to_string()));
        }
        let mut frame = Vec::with_capacity(8 + len);
        frame.extend_from_slice(&prefix);
        frame.extend_from_slice(&len_bytes);
        let mut payload = vec![0u8; len];
        if let Err(err) = stream.read_exact(&mut payload) {
            return Err((true, format!("read error: {err}")));
        }
        frame.extend_from_slice(&payload);
        return match helper_proto::decode_request(&frame) {
            Ok(Some((command, _))) => Ok((command, true)),
            Ok(None) => Err((true, "incomplete helper command".to_string())),
            Err(err) => Err((true, err)),
        };
    }
    // Legacy NUL-terminated command from an older guest helper.
    let mut buffer = Vec::new();
    if let Some(pos) = prefix.iter().position(|byte| *byte == 0) {
        buffer.extend_from_slice(&prefix[..pos]);
        return Ok((String::from_utf8_lossy(&buffer).into_owned(), false));
    }
    buffer.extend_from_slice(&prefix);
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if let Some(pos) = chunk[..n].iter().position(|byte| *byte == 0) {
                    buffer.extend_from_slice(&chunk[..pos]);
                    break;
                }
                buffer.extend_from_slice(&chunk[..n]);
                if buffer.len() > helper_proto::HELPER_MAX_FRAME {
                    return Err((false, "helper command too large".to_string()));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err((false, format!("read error: {err}"))),
        }
    }
    Ok((String::from_utf8_lossy(&buffer).into_owned(), false))
}

fn write_helper_response(
    stream: &mut UnixStream,
    framed: bool,
    code: i32,
    stdout: &str,
    stderr: &str,
) {
    if framed {
        let payload = helper_proto::encode_response(code, stdout, stderr);
        let _ = stream.write_all(&payload);
    } else {
        let payload = format!("{code}\0{stdout}\0{stderr}");
        let _ = stream.write_all(payload.as_bytes());
    }
    let _ = stream.flush();
}

fn handle_helper_client(mut stream: UnixStream) {
    let _ = stream.set_read_timeout(Some(HELPER_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HELPER_IO_TIMEOUT));
    match read_helper_command(&mut stream) {
        Ok((command, framed)) => {
            let (code, stdout, stderr) = match parse_shell_words(&command) {
                Ok(args) => dispatch_android_helper(&args),
                Err(err) => (
                    1,
                    String::new(),
                    format!("Darky helper parse error: {err}\n"),
                ),
            };
            write_helper_response(&mut stream, framed, code, &stdout, &stderr);
        }
        Err((framed, err)) => {
            write_helper_response(&mut stream, framed, 1, "", &format!("{err}\n"));
        }
    }
}

fn start_android_helper_server(paths: &AndroidGuestPaths) {
    if let Some(parent) = paths.helper_socket.parent() {
        let _ = fs::create_dir_all(parent);
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }
    let _ = fs::remove_file(&paths.helper_socket);
    let listener = match UnixListener::bind(&paths.helper_socket) {
        Ok(listener) => listener,
        Err(err) => {
            log::warn!(
                "could not bind Darky helper socket {}: {err}",
                paths.helper_socket.display()
            );
            return;
        }
    };
    let _ = fs::set_permissions(&paths.helper_socket, fs::Permissions::from_mode(0o600));
    // The guest sees base/apps at /run/darky, so expose the socket there as
    // /run/darky/am.sock through a relative alias while the canonical server
    // path stays base/apps/run/am.sock on the host.
    if let Some(apps) = paths
        .helper_socket
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
    {
        let alias = apps.join(HELPER_SOCKET_FILE);
        let _ = fs::remove_file(&alias);
        if let Err(err) = symlink(format!("{HELPER_SOCKET_DIR}/{HELPER_SOCKET_FILE}"), &alias) {
            log::warn!(
                "could not create helper socket alias {}: {err}",
                alias.display()
            );
        }
    }
    let (tx, rx) = mpsc::sync_channel::<UnixStream>(HELPER_QUEUE);
    let rx = Arc::new(Mutex::new(rx));
    for worker in 0..HELPER_WORKERS {
        let rx = Arc::clone(&rx);
        let _ = thread::Builder::new()
            .name(format!("darky-helper-{worker}"))
            .spawn(move || loop {
                let stream = {
                    let Ok(queue) = rx.lock() else { break };
                    match queue.recv() {
                        Ok(stream) => stream,
                        Err(_) => break,
                    }
                };
                handle_helper_client(stream);
            });
    }
    let _ = thread::Builder::new()
        .name("darky-helper-server".into())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => match tx.try_send(stream) {
                        Ok(()) => {}
                        Err(TrySendError::Full(stream)) => {
                            log::warn!("Darky helper queue is full; dropping connection");
                            drop(stream);
                        }
                        Err(TrySendError::Disconnected(_)) => break,
                    },
                    Err(err) => log::warn!("Darky helper socket accept failed: {err}"),
                }
            }
        });
}

fn android_native_library_dir() -> Option<PathBuf> {
    let result = with_activity(|env, activity| -> jni::errors::Result<Option<PathBuf>> {
        let info = env
            .call_method(
                activity,
                jni_str!("getApplicationInfo"),
                jni_sig!("()Landroid/content/pm/ApplicationInfo;"),
                &[],
            )?
            .l()?;
        if info.is_null() {
            return Ok(None);
        }
        let dir = env
            .get_field(
                &info,
                jni_str!("nativeLibraryDir"),
                jni_sig!("Ljava/lang/String;"),
            )?
            .l()?;
        if dir.is_null() {
            return Ok(None);
        }
        let text = java_string(env, &dir)?;
        Ok(Some(PathBuf::from(text)))
    });
    result.flatten()
}

/// Called by `android-activity` on the native main loop thread.
///
/// May be invoked again if the Activity is destroyed and recreated.
#[no_mangle]
pub fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("darky"),
    );
    if let Ok(mut slot) = APP.write() {
        *slot = Some(app.clone());
    }
    start_session_service();
    let paths = prepare_environment(&app);
    start_android_helper_server(&paths);
    start_android_guest_setup(&app, paths.clone());
    start_guest_network_watcher(paths);

    let event_loop = match EventLoop::builder().with_android_app(app).build() {
        Ok(event_loop) => event_loop,
        Err(err) => {
            log::error!("could not start Android event loop: {err}");
            // The process is being reused after the Activity was destroyed;
            // winit cannot create a second EventLoop in the same process.
            std::process::exit(0);
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    let app = App::new(proxy);
    if let Err(err) = event_loop.run_app(Box::new(app)) {
        log::error!("Android event loop error: {err}");
    }
    stop_session_service();
    if let Ok(mut slot) = APP.write() {
        *slot = None;
    }
}
