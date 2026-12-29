use super::*;

/// Run `f` on an attached JNI thread with the current Activity object.
pub(crate) fn with_activity<R>(
    f: impl FnOnce(&mut jni::Env<'_>, &JObject<'_>) -> jni::errors::Result<R>,
) -> Option<R> {
    with_activity_checked(f).and_then(Result::ok)
}

pub(crate) fn with_activity_checked<R>(
    f: impl FnOnce(&mut jni::Env<'_>, &JObject<'_>) -> jni::errors::Result<R>,
) -> Option<jni::errors::Result<R>> {
    let guard = APP.read().ok()?;
    let app = guard.as_ref()?;
    with_activity_ref_checked(app, f)
}

/// Like [`with_activity_checked`], but targets the Activity owned by `app`
/// instead of the globally registered one. Used during recreation, when the
/// global slot may not hold the freshly created Activity yet.
pub(crate) fn with_activity_ref_checked<R>(
    app: &AndroidApp,
    f: impl FnOnce(&mut jni::Env<'_>, &JObject<'_>) -> jni::errors::Result<R>,
) -> Option<jni::errors::Result<R>> {
    let vm_ptr = app.vm_as_ptr();
    if vm_ptr.is_null() {
        return None;
    }
    let activity_ptr = app.activity_as_ptr() as jni::sys::jobject;
    if activity_ptr.is_null() {
        return None;
    }
    // SAFETY: `app` is owned by the Android event loop and its `JavaVM` pointer
    // is non-null and valid for the lifetime of `AndroidApp`; `from_raw` does
    // not take ownership of the VM and only wraps the pointer for attaching
    // the current thread.
    let vm = unsafe { JavaVM::from_raw(vm_ptr.cast()) };
    let result = vm.attach_current_thread(|env| -> jni::errors::Result<R> {
        // SAFETY: android-activity guarantees the non-null Activity reference
        // is valid for the lifetime of the AndroidApp and until
        // MainEvent::Destroy; the local reference is not deleted while the
        // `Cast` is alive (it is scoped to this closure).
        let activity = unsafe { env.as_cast_raw::<JObject>(&activity_ptr)? };
        f(env, activity.as_ref())
    });
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jni_entry_points_fail_closed_without_a_registered_activity() {
        // Null/missing Activity handles must never reach JNI raw-pointer casts.
        assert!(with_activity(|_, _| Ok(())).is_none());
        assert!(with_activity_checked(|_, _| Ok(())).is_none());
    }
}

pub(crate) fn java_string(
    env: &mut jni::Env<'_>,
    object: &JObject<'_>,
) -> jni::errors::Result<String> {
    let raw = object.as_raw();
    if raw.is_null() {
        return Err(jni::errors::Error::NullPtr("JString raw handle"));
    }
    // SAFETY: `object` is a live reference supplied by the caller and its raw
    // handle was checked for null; the returned `JString` borrows the local
    // reference only for this call. `as_cast_raw` also runtime-checks that the
    // object is a java.lang.String.
    let jstr = unsafe { env.as_cast_raw::<JString>(&raw)? };
    jstr.try_to_string(env)
}

pub(crate) fn android_sdk_int() -> i32 {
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

pub(crate) fn android_locale() -> Option<String> {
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

pub(crate) fn android_timezone() -> Option<String> {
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

/// Show the soft keyboard using the custom IME input view in `DarkyActivity`,
/// falling back to winit's Android input method when JNI is unavailable.
pub fn show_soft_keyboard() {
    let java_result = with_activity_checked(|env, activity| {
        env.call_method(activity, jni_str!("showIme"), jni_sig!("()V"), &[])?;
        Ok(())
    });
    match java_result {
        Some(Ok(())) => return,
        Some(Err(err)) => log::warn!("DarkyActivity.showIme() failed: {err:?}"),
        None => {}
    }
    if let Ok(guard) = APP.read() {
        if let Some(app) = guard.as_ref() {
            app.show_soft_input(true);
        }
    }
}

pub fn hide_soft_keyboard() {
    let java_result = with_activity_checked(|env, activity| {
        env.call_method(activity, jni_str!("hideIme"), jni_sig!("()V"), &[])?;
        Ok(())
    });
    if matches!(java_result, Some(Ok(()))) {
        return;
    }
    if let Some(Err(err)) = java_result {
        log::warn!("DarkyActivity.hideIme() failed: {err:?}");
    }
    if let Ok(guard) = APP.read() {
        if let Some(app) = guard.as_ref() {
            app.hide_soft_input(false);
        }
    }
}

/// Discard any active IME composing buffer in `DarkyActivity` without
/// committing it to the terminal. Used when tab or keybar actions change the
/// terminal input context.
pub fn reset_ime_input() {
    let result = with_activity_checked(|env, activity| {
        env.call_method(activity, jni_str!("resetImeInput"), jni_sig!("()V"), &[])?;
        Ok(())
    });
    if let Some(Err(err)) = result {
        log::warn!("DarkyActivity.resetImeInput() failed: {err:?}");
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

/// Toggle light/dark system-bar icon appearance to match the resolved theme.
pub fn set_system_bars_light(light: bool) {
    let result = with_activity_checked(|env, activity| {
        env.call_method(
            activity,
            jni_str!("setSystemBarsLight"),
            jni_sig!("(Z)V"),
            &[JValue::Bool(light)],
        )?;
        Ok(())
    });
    if let Some(Err(err)) = result {
        log::debug!("DarkyActivity.setSystemBarsLight() failed: {err:?}");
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

pub(crate) fn safe_share_name(path: &Path) -> String {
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
        log::warn!(
            "could not share {}: Android cache directory unavailable",
            path.display()
        );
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

/// Show a short Android toast notification.
pub fn show_toast_message(text: &str) -> bool {
    if text.trim().is_empty() {
        return false;
    }
    let result = with_activity_checked(|env, activity| {
        let value = env.new_string(text)?;
        env.call_method(
            activity,
            jni_str!("showToast"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(value.as_ref())],
        )?;
        Ok(())
    });
    matches!(result, Some(Ok(())))
}

/// Cancel a notification posted with an explicit id.
pub fn cancel_android_notification(id: &str) -> bool {
    if id.trim().is_empty() {
        return false;
    }
    let result = with_activity_checked(|env, activity| {
        let value = env.new_string(id)?;
        env.call_method(
            activity,
            jni_str!("cancelNotification"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(value.as_ref())],
        )?;
        Ok(())
    });
    matches!(result, Some(Ok(())))
}

/// Battery level/status as a compact JSON object from Android's sticky
/// battery broadcast.
pub fn battery_status() -> Option<String> {
    let result = with_activity_checked(|env, activity| {
        let value = env
            .call_method(
                activity,
                jni_str!("batteryStatus"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        Ok(Some(java_string(env, &value)?))
    });
    match result {
        Some(Ok(value)) => value,
        Some(Err(err)) => {
            log::warn!("could not read Android battery status: {err:?}");
            None
        }
        None => None,
    }
}

/// Active network capabilities as a compact JSON object.
pub fn network_info() -> Option<String> {
    let result = with_activity_checked(|env, activity| {
        let value = env
            .call_method(
                activity,
                jni_str!("networkInfo"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        Ok(Some(java_string(env, &value)?))
    });
    match result {
        Some(Ok(value)) => value,
        Some(Err(err)) => {
            log::warn!("could not read Android network info: {err:?}");
            None
        }
        None => None,
    }
}

/// Ask Android's media scanner to index a file (for gallery/file managers).
pub fn media_scan(path: &str) -> bool {
    if path.trim().is_empty() {
        return false;
    }
    let result = with_activity_checked(|env, activity| {
        let value = env.new_string(path)?;
        let scanned = env
            .call_method(
                activity,
                jni_str!("mediaScan"),
                jni_sig!("(Ljava/lang/String;)Z"),
                &[JValue::Object(value.as_ref())],
            )?
            .z()?;
        Ok(scanned)
    });
    matches!(result, Some(Ok(true)))
}

/// Show a simple Android alert dialog with an OK button.
pub fn show_dialog(title: &str, message: &str) -> bool {
    let result = with_activity_checked(|env, activity| {
        let title = env.new_string(title)?;
        let message = env.new_string(message)?;
        env.call_method(
            activity,
            jni_str!("showDialog"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
            &[
                JValue::Object(title.as_ref()),
                JValue::Object(message.as_ref()),
            ],
        )?;
        Ok(())
    });
    matches!(result, Some(Ok(())))
}

pub(crate) fn deliver_pick_result(result: Option<String>) {
    let sender = PICK_RESULT.lock().ok().and_then(|mut slot| slot.take());
    PICK_ACTIVE.store(false, Ordering::SeqCst);
    if let Some(sender) = sender {
        let _ = sender.send(result);
    }
}

/// Prompt the user to pick a file with `ACTION_OPEN_DOCUMENT`. The Java side
/// copies the chosen stream into `$HOST_TMP/picked/` and replies through the
/// `nativeOnFilePicked` callback with the sanitized file name. Returns the
/// guest-visible path (`/tmp/picked/<name>`).
pub fn pick_file() -> Option<String> {
    if PICK_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        log::warn!("Android file picker is already active");
        return None;
    }
    let host_tmp = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().map(|paths| paths.base.join("tmp")));
    let Some(host_tmp) = host_tmp else {
        log::warn!("could not pick a file: Android paths unavailable");
        PICK_ACTIVE.store(false, Ordering::SeqCst);
        return None;
    };
    let picked = host_tmp.join(PICKED_DIR_NAME);
    if let Err(err) = fs::create_dir_all(&picked) {
        log::warn!("could not create picked directory: {err}");
        PICK_ACTIVE.store(false, Ordering::SeqCst);
        return None;
    }
    let (tx, rx) = mpsc::channel();
    match PICK_RESULT.lock() {
        Ok(mut slot) if slot.is_none() => *slot = Some(tx),
        _ => {
            PICK_ACTIVE.store(false, Ordering::SeqCst);
            return None;
        }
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
            PICK_ACTIVE.store(false, Ordering::SeqCst);
            log::warn!("timed out waiting for Android file picker");
            None
        }
    }
}

/// Generate a random 128-bit token for the remote-control Intent bridge.
/// Hex-encoded so it is easy to copy from the Settings screen.
pub fn generate_rc_token() -> String {
    let mut bytes = [0u8; 16];
    let filled = File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .is_ok();
    if !filled {
        let mut state = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0)
            ^ ((std::process::id() as u64) << 32)
            ^ ATOMIC_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        for chunk in bytes.chunks_mut(8) {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let raw = state.to_le_bytes();
            chunk.copy_from_slice(&raw[..chunk.len()]);
        }
    }
    let mut token = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut token, "{byte:02x}");
    }
    token
}

/// Read the persisted remote-control bridge state from the Activity.
pub fn rc_intent_state() -> (bool, String) {
    let result = with_activity(|env, activity| -> jni::errors::Result<(bool, String)> {
        let enabled = env
            .call_method(
                activity,
                jni_str!("isRcIntentEnabled"),
                jni_sig!("()Z"),
                &[],
            )?
            .z()?;
        let token = env
            .call_method(
                activity,
                jni_str!("getRcIntentToken"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let token = if token.is_null() {
            String::new()
        } else {
            java_string(env, &token)?
        };
        Ok((enabled, token))
    });
    result.unwrap_or((false, String::new()))
}

/// Enable the Intent bridge, generating a fresh token when none exists or
/// when `regenerate` is true. Returns the active token.
pub fn enable_rc_intent(regenerate: bool) -> Option<String> {
    let (enabled, current) = rc_intent_state();
    let token = if !regenerate && enabled && !current.trim().is_empty() {
        current
    } else {
        generate_rc_token()
    };
    if configure_rc_intent(true, Some(&token)) {
        Some(token)
    } else {
        None
    }
}

/// Disable the Intent bridge and discard its token.
pub fn disable_rc_intent() -> bool {
    configure_rc_intent(false, None)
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

/// Ask Android to cancel the session notification, stop the service, remove
/// the task and terminate the process after native teardown completes.
pub fn request_exit_session() -> bool {
    let result = with_activity_checked(|env, activity| {
        env.call_method(
            activity,
            jni_str!("requestExitSession"),
            jni_sig!("()V"),
            &[],
        )?;
        Ok(())
    });
    match result {
        Some(Ok(())) => true,
        Some(Err(err)) => {
            log::warn!("could not request Android session exit: {err:?}");
            false
        }
        None => {
            log::warn!("could not request Android session exit: Activity unavailable");
            false
        }
    }
}

pub fn clipboard_store(text: &str) -> bool {
    let result = with_activity_checked(|env, activity| {
        let value = env.new_string(text)?;
        env.call_method(
            activity,
            jni_str!("clipboardStoreText"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(value.as_ref())],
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
    let result = with_activity_checked(|env, activity| {
        let value = env
            .call_method(
                activity,
                jni_str!("clipboardLoadText"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        Ok(Some(java_string(env, &value)?))
    });
    match result {
        Some(Ok(text)) => text,
        Some(Err(err)) => {
            log::warn!("could not read Android clipboard: {err:?}");
            None
        }
        None => {
            log::warn!("could not read Android clipboard: Activity unavailable");
            None
        }
    }
}

/// Open a URL in another Android app via `Intent.ACTION_VIEW`.
pub fn open_url(url: &str) {
    if !url_allowed(url) {
        log::warn!("refusing unsupported Android URL: {url}");
        return;
    }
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

/// Space occupied by system bars and the soft keyboard around the
/// full-screen surface, in physical pixels, as (left, top, right, bottom).
pub fn content_insets(width: u32, height: u32) -> Option<(f32, f32, f32, f32)> {
    let rect = content_rect();
    let reported = ime_insets_reported();
    if rect.is_none() && !reported {
        return None;
    }
    let base = match rect {
        Some((left, top, right, bottom)) => (
            left.clamp(0, width as i32) as f32,
            top.clamp(0, height as i32) as f32,
            (width as i32 - right).clamp(0, width as i32) as f32,
            (height as i32 - bottom).clamp(0, height as i32) as f32,
        ),
        None => (0.0, 0.0, 0.0, 0.0),
    };
    let reported = reported.then(|| {
        let (left, top, right, bottom, screen_height, use_insets) = ime_inset_values();
        crate::ReportedSurfaceInsets {
            left,
            top,
            right,
            bottom,
            screen_height,
            use_insets,
        }
    });
    Some(crate::combine_surface_insets(width, height, base, reported))
}

/// Run the Java-side background survival diagnostics (SDK, battery
/// optimization, power save, Phantom Process Killer and recent exits).
pub fn diagnostics_report() -> Option<String> {
    let result = with_activity_checked(|env, activity| {
        let value = env
            .call_method(
                activity,
                jni_str!("diagnosticsReport"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        if value.is_null() {
            return Ok(String::new());
        }
        java_string(env, &value)
    });
    match result {
        Some(Ok(text)) if !text.trim().is_empty() => Some(text),
        Some(Ok(_)) => None,
        Some(Err(err)) => {
            log::warn!("could not run Android background diagnostics: {err:?}");
            None
        }
        None => None,
    }
}

/// Whether Darky is allowed to start after Android boot completes.
pub fn boot_enabled() -> bool {
    let result = with_activity_checked(|env, activity| {
        let enabled = env
            .call_method(activity, jni_str!("isBootEnabled"), jni_sig!("()Z"), &[])?
            .z()?;
        Ok(enabled)
    });
    matches!(result, Some(Ok(true)))
}

/// Enable or disable Darky's optional `BOOT_COMPLETED` auto-start.
pub fn set_boot_enabled(enabled: bool) -> bool {
    let result = with_activity_checked(|env, activity| {
        env.call_method(
            activity,
            jni_str!("setBootEnabled"),
            jni_sig!("(Z)V"),
            &[JValue::Bool(enabled)],
        )?;
        Ok(())
    });
    match result {
        Some(Ok(())) => true,
        Some(Err(err)) => {
            log::warn!("could not update Android boot preference: {err:?}");
            false
        }
        None => false,
    }
}

/// Open Android's battery optimization screen for Darky.
pub fn open_battery_settings() {
    let result = with_activity_checked(|env, activity| {
        env.call_method(
            activity,
            jni_str!("openBatteryOptimizationSettings"),
            jni_sig!("()V"),
            &[],
        )?;
        Ok(())
    });
    if let Some(Err(err)) = result {
        log::warn!("could not open Android battery optimization settings: {err:?}");
    }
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

pub(crate) fn open_android_settings(action_name: &str, data_uri: Option<&str>) {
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
            None => {
                log::warn!("could not open Android settings {action_name}: Activity unavailable")
            }
        }
    }));
}
