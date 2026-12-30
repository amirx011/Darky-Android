use super::*;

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

/// Register the channel used to deliver event-driven UI-mode changes.
pub fn set_system_light_sender(tx: mpsc::Sender<Option<bool>>) {
    if let Ok(mut slot) = SYSTEM_LIGHT_TX.lock() {
        *slot = Some(tx);
    }
}

/// Apply a network change reported by Android's NetworkCallback.
pub fn handle_network_change() {
    if !NETWORK_CHANGED.swap(false, Ordering::SeqCst) {
        return;
    }
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().cloned())
    else {
        return;
    };
    if paths.rootfs.join("etc/debian_version").is_file() {
        if let Err(err) = write_guest_network_config(&paths) {
            log::warn!("could not refresh Android guest DNS: {err}");
        }
    }
}

/// Ask the event loop to reload `config.json` from disk on its next wake-up.
pub fn request_settings_reload() -> bool {
    RELOAD_SETTINGS.store(true, Ordering::SeqCst);
    let wired = NOTIFICATION_PROXY
        .read()
        .ok()
        .map(|slot| slot.is_some())
        .unwrap_or(false);
    wake_event_loop();
    wired
}

/// Whether a helper requested a settings reload since the last check.
pub fn take_settings_reload() -> bool {
    RELOAD_SETTINGS.swap(false, Ordering::SeqCst)
}

/// Take the latest locale tag reported by an Android configuration change.
pub fn take_locale_change() -> Option<String> {
    PENDING_LOCALE.lock().ok().and_then(|mut slot| slot.take())
}

/// Whether Java asked the event loop to shut down cleanly.
pub fn take_exit_requested() -> bool {
    EXIT_REQUESTED.swap(false, Ordering::SeqCst)
}

/// Non-destructive check used before starting services or helper processes.
pub fn exit_requested() -> bool {
    EXIT_REQUESTED.load(Ordering::SeqCst)
}

/// Register the event-loop proxy used to deliver notification clicks.
pub fn set_event_proxy(proxy: winit::event_loop::EventLoopProxy) {
    if let Ok(mut slot) = NOTIFICATION_PROXY.write() {
        *slot = Some(proxy.clone());
    }
    let pending = NOTIFICATION_CLICKS
        .lock()
        .map(|queue| !queue.is_empty())
        .unwrap_or(false)
        || SHARED_FILES
            .lock()
            .map(|queue| !queue.is_empty())
            .unwrap_or(false)
        || IME_EVENTS
            .lock()
            .map(|queue| !queue.is_empty())
            .unwrap_or(false)
        || crate::rc::has_pending_requests()
        || NETWORK_CHANGED.load(Ordering::SeqCst)
        || STORAGE_STATE_CHANGED.load(Ordering::SeqCst)
        || RELOAD_SETTINGS.load(Ordering::SeqCst)
        || PENDING_LOCALE
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(false)
        || EXIT_REQUESTED.load(Ordering::SeqCst);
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

/// Queue one IME edit/key event delivered by the custom InputConnection.
pub(crate) fn queue_ime_event(event: ImeEvent) {
    if let Ok(mut queue) = IME_EVENTS.lock() {
        if queue.len() >= 256 {
            queue.remove(0);
        }
        queue.push(event);
    }
    wake_event_loop();
}

/// Drain queued IME events in arrival order for the winit event loop.
pub fn take_ime_events() -> Vec<ImeEvent> {
    IME_EVENTS
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

/// Store the latest IME/system-bar inset report from `DarkyActivity`.
pub(crate) fn update_ime_insets(
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    visible: bool,
    use_insets: bool,
    screen_height: i32,
) {
    IME_INSET_LEFT.store(left, Ordering::Relaxed);
    IME_INSET_TOP.store(top, Ordering::Relaxed);
    IME_INSET_RIGHT.store(right, Ordering::Relaxed);
    IME_INSET_BOTTOM.store(bottom, Ordering::Relaxed);
    IME_SCREEN_HEIGHT.store(screen_height, Ordering::Relaxed);
    IME_VISIBLE.store(visible, Ordering::Relaxed);
    IME_USE_INSETS.store(use_insets, Ordering::Relaxed);
    IME_STATE_REPORTED.store(true, Ordering::Release);
    wake_event_loop();
}

pub(crate) fn ime_insets_reported() -> bool {
    IME_STATE_REPORTED.load(Ordering::Acquire)
}

pub(crate) fn ime_inset_values() -> (f32, f32, f32, f32, f32, bool) {
    (
        IME_INSET_LEFT.load(Ordering::Relaxed) as f32,
        IME_INSET_TOP.load(Ordering::Relaxed) as f32,
        IME_INSET_RIGHT.load(Ordering::Relaxed) as f32,
        IME_INSET_BOTTOM.load(Ordering::Relaxed) as f32,
        IME_SCREEN_HEIGHT.load(Ordering::Relaxed) as f32,
        IME_USE_INSETS.load(Ordering::Relaxed),
    )
}

pub fn ime_visible_reported() -> Option<bool> {
    ime_insets_reported().then(|| IME_VISIBLE.load(Ordering::Relaxed))
}

pub(crate) fn queue_notification_click(id: String) {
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

/// Queue an inbound shared file path reported by the Java activity.
pub(crate) fn queue_shared_file(path: String) {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Ok(mut queue) = SHARED_FILES.lock() {
        if queue.len() >= 16 {
            queue.remove(0);
        }
        queue.push(trimmed.to_string());
    }
    wake_event_loop();
}

/// Drain settled inbound shared files so the event loop can notify the user.
pub fn take_shared_files() -> Vec<String> {
    SHARED_FILES
        .lock()
        .map(|mut queue| std::mem::take(&mut *queue))
        .unwrap_or_default()
}

/// JNI entry point called by `DarkyActivity.nativeOnSharedFile` after an
/// inbound `ACTION_SEND` payload was written into `/root/Downloads`.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnSharedFile<'local>(
    mut unowned_env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    guest_path: JString<'local>,
) {
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            let raw = guest_path.as_raw();
            if raw.is_null() {
                return Ok(());
            }
            let text = java_string(env, &guest_path)?;
            queue_shared_file(text);
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>();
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
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            let text = java_string(env, &id)?;
            queue_notification_click(text);
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>();
}

/// JNI entry point called by `DarkyActivity` when resumed/focus state changes.
/// Helper threads read this to gate foreground-only commands and clipboard
/// reads.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnForegroundChanged<'local>(
    _env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    foreground: jni::sys::jboolean,
) {
    set_helper_foreground(foreground);
}

/// JNI entry point called by `DarkyActivity.nativeOnStorageStateChanged` when
/// the Activity resumes or a runtime permission result arrives.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnStorageStateChanged<'local>(
    _env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
) {
    refresh_storage_access_state();
    STORAGE_STATE_CHANGED.store(true, Ordering::SeqCst);
    wake_event_loop();
}

/// Whether shared-storage permission changed since the last event-loop check.
pub(crate) fn take_storage_state_changed() -> bool {
    STORAGE_STATE_CHANGED.swap(false, Ordering::SeqCst)
}

/// JNI entry point called by `DarkyActivity.nativeOnNetworkChanged`.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnNetworkChanged<'local>(
    _env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
) {
    NETWORK_CHANGED.store(true, Ordering::SeqCst);
    wake_event_loop();
}

/// JNI entry point called by `DarkyActivity.nativeOnUiModeChanged`.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnUiModeChanged<'local>(
    _env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    ui_mode: jni::sys::jint,
) {
    let light = match ui_mode & 0x30 {
        0x20 => Some(false), // UI_MODE_NIGHT_YES
        0x10 => Some(true),  // UI_MODE_NIGHT_NO
        _ => None,
    };
    let sent = SYSTEM_LIGHT_TX
        .lock()
        .ok()
        .and_then(|mut slot| slot.as_mut().map(|tx| tx.send(light).is_ok()))
        .unwrap_or(false);
    if !sent {
        // The app may not have created its appearance receiver yet.
        log::debug!("system UI mode changed before appearance receiver was ready");
    }
    wake_event_loop();
}

/// JNI entry point called by `DarkyActivity.nativeOnLocaleChanged`.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnLocaleChanged<'local>(
    mut unowned_env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    locale: JString<'local>,
) {
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            if locale.as_raw().is_null() {
                return Ok(());
            }
            let value = java_string(env, &locale)?;
            if value.trim().is_empty() {
                return Ok(());
            }
            if let Ok(mut slot) = PENDING_LOCALE.lock() {
                *slot = Some(value);
            }
            wake_event_loop();
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>();
}

/// JNI entry point called by `DarkyActivity.nativeOnImeCommit`.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnImeCommit<'local>(
    mut unowned_env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    text: JString<'local>,
) {
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            if text.as_raw().is_null() {
                return Ok(());
            }
            let value = java_string(env, &text)?;
            queue_ime_event(ImeEvent::Commit(value));
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>();
}

/// JNI entry point called by `DarkyActivity.nativeOnImePreedit`.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnImePreedit<'local>(
    mut unowned_env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    text: JString<'local>,
) {
    unowned_env
        .with_env(|env| -> jni::errors::Result<()> {
            if text.as_raw().is_null() {
                return Ok(());
            }
            let value = java_string(env, &text)?;
            queue_ime_event(ImeEvent::Preedit(value));
            Ok(())
        })
        .resolve::<jni::errors::LogErrorAndDefault>();
}

/// JNI entry point called by `DarkyActivity.nativeOnImeDelete`.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnImeDelete<'local>(
    _env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    before_length: jni::sys::jint,
    after_length: jni::sys::jint,
) {
    queue_ime_event(ImeEvent::Delete {
        before: before_length,
        after: after_length,
    });
}

/// JNI entry point called by `DarkyActivity.nativeOnImeKey`.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnImeKey<'local>(
    _env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    key_code: jni::sys::jint,
    meta_state: jni::sys::jint,
) {
    queue_ime_event(ImeEvent::Key {
        key_code,
        meta_state,
    });
}

/// Latest sanitized modifier bits from Android hardware `KeyEvent`s.
pub(crate) fn hardware_meta_state() -> i32 {
    HARDWARE_META_STATE.load(Ordering::Acquire)
}

/// JNI entry point called by `DarkyActivity.nativeOnHardwareMods`.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnHardwareMods<'local>(
    _env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    meta_state: jni::sys::jint,
) {
    HARDWARE_META_STATE.store(meta_state, Ordering::Release);
}

/// JNI entry point called by `DarkyActivity.nativeOnImeAction`.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnImeAction<'local>(
    _env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    action_id: jni::sys::jint,
) {
    queue_ime_event(ImeEvent::Action(action_id));
}

/// JNI entry point called by `DarkyActivity.nativeOnImeState`.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnImeState<'local>(
    _env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    left: jni::sys::jint,
    top: jni::sys::jint,
    right: jni::sys::jint,
    bottom: jni::sys::jint,
    visible: jni::sys::jboolean,
    use_insets: jni::sys::jboolean,
    screen_height: jni::sys::jint,
) {
    update_ime_insets(left, top, right, bottom, visible, use_insets, screen_height);
}

/// JNI entry point called by `DarkyActivity.nativeOnExitRequested`.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnExitRequested<'local>(
    _env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
) {
    EXIT_REQUESTED.store(true, Ordering::SeqCst);
    wake_event_loop();
}

/// JNI entry point called by `DarkyActivity.onDestroy` before the native
/// Activity is torn down. winit does not forward `MainEvent::Destroy` to the
/// application, so without this the old event loop would keep running and the
/// Activity teardown would block forever waiting for `android_main` to return.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnActivityDestroyed<'local>(
    _env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
) {
    EXIT_REQUESTED.store(true, Ordering::SeqCst);
    wake_event_loop();
}

/// JNI entry point called by `DarkyActivity.nativeOnFilePicked`. A null or
/// empty name means the picker was cancelled or failed.
#[no_mangle]
pub extern "system" fn Java_dev_darky_darky_DarkyActivity_nativeOnFilePicked<'local>(
    mut unowned_env: jni::EnvUnowned<'local>,
    _this: JObject<'local>,
    request_id: jni::sys::jlong,
    name: JString<'local>,
) {
    unowned_env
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
            deliver_pick_result(request_id as u64, result);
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
    unowned_env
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
                parse_shell_words(trimmed).and_then(|words| crate::rc::command_from_args(&words))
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
pub fn vibrate(ms: u64) -> bool {
    let result = with_activity_checked(|env, activity| {
        env.call_method(
            activity,
            jni_str!("vibrate"),
            jni_sig!("(J)V"),
            &[JValue::Long(ms.clamp(1, 5000) as i64)],
        )?;
        Ok(())
    });
    match result {
        Some(Ok(())) => true,
        Some(Err(err)) => {
            log::warn!("could not trigger Android vibration: {err:?}");
            false
        }
        None => false,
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
pub fn post_notification_rich(title: &str, body: &str, id: Option<&str>, urgency: u8) -> bool {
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
    match result {
        Some(Ok(())) => true,
        Some(Err(err)) => {
            log::warn!("could not post Android notification: {err:?}");
            false
        }
        None => false,
    }
}

pub(crate) fn set_wake_lock(enable: bool) {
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

/// Tell the Activity that the event loop has flushed state, closed PTYs and
/// finished its native teardown, so it may safely terminate the process.
fn notify_teardown_complete() {
    let result = with_activity_checked(|env, activity| {
        env.call_method(
            activity,
            jni_str!("onNativeTeardownComplete"),
            jni_sig!("()V"),
            &[],
        )?;
        Ok(())
    });
    if let Some(Err(err)) = result {
        log::warn!("could not notify Android teardown completion: {err:?}");
    }
}

/// Ask the current Activity to finish itself and launch a fresh-process copy.
fn relaunch_fresh_process(app: &AndroidApp) {
    let result = with_activity_ref_checked(app, |env, activity| {
        env.call_method(
            activity,
            jni_str!("relaunchFreshProcess"),
            jni_sig!("()V"),
            &[],
        )?;
        Ok(())
    });
    match result {
        Some(Ok(())) => {}
        Some(Err(err)) => log::error!("could not relaunch Android Activity: {err:?}"),
        None => log::error!("could not relaunch Android Activity: JNI unavailable"),
    }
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
    // winit only allows one EventLoop per process. If a new Activity arrives
    // while the previous loop is still active, ask that loop to save and exit,
    // then relaunch in a fresh process instead of leaving the new Activity
    // attached to a stale/destroyed jobject.
    if EVENT_LOOP_ACTIVE.load(Ordering::SeqCst) {
        log::warn!(
            "Android Activity recreated while the previous event loop is active; restarting in a fresh process"
        );
        EXIT_REQUESTED.store(true, Ordering::SeqCst);
        wake_event_loop();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while EVENT_LOOP_ACTIVE.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        relaunch_fresh_process(&app);
        return;
    }
    if let Ok(mut slot) = APP.write() {
        *slot = Some(app.clone());
    }
    let paths = prepare_environment(&app);
    let event_loop = match EventLoop::builder().with_android_app(app.clone()).build() {
        Ok(event_loop) => event_loop,
        Err(winit::error::EventLoopError::RecreationAttempt) => {
            log::warn!(
                "Android event loop cannot be recreated in this process; restarting in a fresh process"
            );
            if let Ok(mut slot) = APP.write() {
                *slot = None;
            }
            relaunch_fresh_process(&app);
            return;
        }
        Err(err) => {
            log::error!("could not start Android event loop: {err}");
            stop_session_service();
            notify_teardown_complete();
            if let Ok(mut slot) = APP.write() {
                *slot = None;
            }
            return;
        }
    };
    EVENT_LOOP_ACTIVE.store(true, Ordering::SeqCst);
    let already_exiting = exit_requested();
    if !already_exiting {
        start_session_service();
        start_android_helper_server(&paths);
        start_android_guest_setup(&app, paths.clone());
    }
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    let app = App::new(proxy);
    if let Err(err) = event_loop.run_app(Box::new(app)) {
        log::error!("Android event loop error: {err}");
    }
    EVENT_LOOP_ACTIVE.store(false, Ordering::SeqCst);
    stop_android_helper_server();
    cancel_guest_setup();
    stop_session_service();
    if let Ok(mut slot) = NOTIFICATION_PROXY.write() {
        *slot = None;
    }
    notify_teardown_complete();
    if let Ok(mut slot) = APP.write() {
        *slot = None;
    }
}
