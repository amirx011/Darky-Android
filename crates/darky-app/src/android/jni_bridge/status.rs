use super::*;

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

pub(crate) fn deliver_pick_result(request_id: u64, result: Option<String>) {
    let mut delivered = false;
    let sender = PICK_RESULT
        .lock()
        .ok()
        .and_then(|mut slot| {
            let matches = matches!(
                slot.as_ref(),
                Some((pending, _)) if request_id == 0 || *pending == request_id
            );
            if matches {
                delivered = true;
                slot.take().map(|(_, sender)| sender)
            } else {
                None
            }
        });
    if delivered || request_id == 0 {
        PICK_ACTIVE.store(false, Ordering::SeqCst);
    }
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
    let request_id = NEXT_PICK_REQUEST_ID.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = mpsc::channel();
    match PICK_RESULT.lock() {
        Ok(mut slot) if slot.is_none() => *slot = Some((request_id, tx)),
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
            jni_sig!("(Ljava/lang/String;J)V"),
            &[
                JValue::Object(dir.as_ref()),
                JValue::Long(request_id as i64),
            ],
        )?;
        Ok(())
    });
    match result {
        Some(Ok(())) => {}
        Some(Err(err)) => {
            log::warn!("could not start Android file picker: {err:?}");
            deliver_pick_result(request_id, None);
            return None;
        }
        None => {
            log::warn!("could not start Android file picker: Activity unavailable");
            deliver_pick_result(request_id, None);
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
                if matches!(slot.as_ref(), Some((pending, _)) if *pending == request_id) {
                    *slot = None;
                    PICK_ACTIVE.store(false, Ordering::SeqCst);
                }
            }
            let cancel = with_activity_checked(|env, activity| {
                env.call_method(
                    activity,
                    jni_str!("cancelPick"),
                    jni_sig!("(J)V"),
                    &[JValue::Long(request_id as i64)],
                )?;
                Ok(())
            });
            if !matches!(cancel, Some(Ok(()))) {
                log::warn!("could not cancel timed-out Android file picker");
            }
            log::warn!("timed out waiting for Android file picker");
            None
        }
    }
}

/// Format a 128-bit token as lowercase hexadecimal.
pub fn format_rc_token_hex(bytes: &[u8; 16]) -> String {
    let mut token = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut token, "{byte:02x}");
    }
    token
}

/// Generate a random 128-bit token from the OS CSPRNG, failing closed.
pub fn try_generate_rc_token() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|err| format!("could not read /dev/urandom: {err}"))?;
    Ok(format_rc_token_hex(&bytes))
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
        match try_generate_rc_token() {
            Ok(token) => token,
            Err(err) => {
                log::warn!("could not generate remote-control token: {err}");
                return None;
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_pick_result_cannot_clear_newer_pending_request() {
        let (tx, rx) = mpsc::channel();
        *PICK_RESULT.lock().unwrap() = Some((42, tx));
        PICK_ACTIVE.store(true, Ordering::SeqCst);
        deliver_pick_result(41, Some("stale".to_string()));
        assert!(PICK_ACTIVE.load(Ordering::SeqCst));
        assert!(rx.try_recv().is_err());
        assert_eq!(
            PICK_RESULT.lock().unwrap().as_ref().map(|(id, _)| *id),
            Some(42)
        );
        deliver_pick_result(42, Some("fresh".to_string()));
        assert!(!PICK_ACTIVE.load(Ordering::SeqCst));
        assert!(PICK_RESULT.lock().unwrap().is_none());
        assert_eq!(rx.try_recv().unwrap(), Some("fresh".to_string()));
    }

    #[test]
    fn rc_token_uses_os_randomness_and_lowercase_hex() {
        let formatted = format_rc_token_hex(&[
            0x00, 0x0f, 0x10, 0x7f, 0x80, 0xff, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10,
        ]);
        assert_eq!(formatted, "000f107f80ff0102030405060708090a");
        let first = try_generate_rc_token().expect("urandom token");
        let second = try_generate_rc_token().expect("urandom token");
        for token in [&first, &second] {
            assert_eq!(token.len(), 32);
            assert!(token
                .chars()
                .all(|ch| ch.is_ascii_digit() || ('a'..='f').contains(&ch)));
        }
        assert_ne!(first, second);
    }
}
