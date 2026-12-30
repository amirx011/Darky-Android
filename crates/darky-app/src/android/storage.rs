use super::*;

pub(crate) fn java_file_path(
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

pub(crate) fn android_external_storage_root() -> Option<PathBuf> {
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

pub(crate) fn android_external_files_dir() -> Option<PathBuf> {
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

pub(crate) fn request_runtime_storage_permission() {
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

/// Whether Darky can read and write shared Android storage. API 30+ uses
/// `MANAGE_EXTERNAL_STORAGE` (`Environment.isExternalStorageManager`); older
/// releases use the legacy READ/WRITE runtime permissions.
pub fn has_all_files_access() -> bool {
    let sdk = android_sdk_int();
    let result = with_activity(|env, activity| -> jni::errors::Result<bool> {
        if sdk >= 30 {
            let env_class = env.find_class(jni_str!("android/os/Environment"))?;
            env.call_static_method(
                &env_class,
                jni_str!("isExternalStorageManager"),
                jni_sig!("()Z"),
                &[],
            )?
            .z()
        } else {
            let permission = env.new_string("android.permission.WRITE_EXTERNAL_STORAGE")?;
            let granted = env
                .call_method(
                    activity,
                    jni_str!("checkSelfPermission"),
                    jni_sig!((java.lang.String) -> jint),
                    &[JValue::Object(permission.as_ref())],
                )?
                .i()?;
            Ok(granted == 0)
        }
    });
    result.unwrap_or(false)
}

/// Keep the guest cwd policy (`/sdcard` only when accessible, else `/root`)
/// in sync with the current Android permission state.
pub fn refresh_storage_access_state() {
    darky_core::pty::set_android_storage_access(has_all_files_access());
}

/// Refresh shared-storage access at startup. The event loop shows a prompt on
/// Android 11+ when All files access is missing; older releases still get the
/// legacy runtime permission dialog once per process.
pub fn ensure_storage_access() {
    refresh_storage_access_state();
    if android_sdk_int() >= 30 {
        return;
    }
    if STORAGE_ACCESS_REQUESTED.swap(true, Ordering::SeqCst) {
        return;
    }
    request_runtime_storage_permission();
}

/// Whether the last permission refresh reported shared-storage access.
pub(crate) fn storage_access_granted() -> bool {
    darky_core::pty::android_storage_access()
}

/// API 30+ uses a custom startup prompt instead of a system runtime dialog.
pub(crate) fn storage_prompt_required() -> bool {
    android_sdk_int() >= 30 && !storage_access_granted()
}

/// Create the root-level shared-storage aliases (`/Download`,
/// `/Documents`, ...) in the live guest rootfs while access is available.
pub(crate) fn ensure_android_storage_aliases_current() {
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.clone())
    else {
        return;
    };
    if let Err(err) =
        crate::rootfs_util::ensure_root_storage_aliases(&paths.rootfs, Path::new("/sdcard"))
    {
        log::warn!("could not prepare root storage aliases: {err}");
    }
}

/// Open Android's All files access page (or legacy permission prompt).
pub fn request_storage_access_settings() {
    request_storage_permission();
}

fn start_settings_intent(
    env: &mut jni::Env<'_>,
    activity: &JObject<'_>,
    action_name: &str,
    package_uri: Option<&str>,
) -> jni::errors::Result<()> {
    let action = env.new_string(action_name)?;
    let intent_class = env.find_class(jni_str!("android/content/Intent"))?;
    let intent = env.new_object(
        &intent_class,
        jni_sig!((java.lang.String) -> void),
        &[JValue::Object(action.as_ref())],
    )?;
    if let Some(uri_text) = package_uri {
        let uri_class = env.find_class(jni_str!("android/net/Uri"))?;
        let package = env.new_string(uri_text)?;
        let uri = env
            .call_static_method(
                &uri_class,
                jni_str!("parse"),
                jni_sig!((java.lang.String) -> android.net.Uri),
                &[JValue::Object(package.as_ref())],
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
}

pub(crate) fn request_storage_permission() {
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
            // OEM ROMs vary in which settings screen exists. Try the
            // app-scoped all-files page first, then the global page, then
            // app details. Clear any pending JNI exception between attempts.
            let package_uri = android_package_uri();
            let attempts = [
                (
                    "android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION",
                    Some(package_uri.as_str()),
                ),
                ("android.settings.MANAGE_ALL_FILES_ACCESS_PERMISSION", None),
                (
                    "android.settings.APPLICATION_DETAILS_SETTINGS",
                    Some(package_uri.as_str()),
                ),
            ];
            let mut last_err = None;
            for (action, data) in attempts {
                match start_settings_intent(env, activity, action, data) {
                    Ok(()) => return Ok(()),
                    Err(err) => {
                        if env.exception_check() {
                            env.exception_clear();
                        }
                        env.exception_clear();
                        last_err = Some(err);
                    }
                }
            }
            if let Some(err) = last_err {
                Err(err)
            } else {
                Ok(())
            }
        });
        if let Some(Err(err)) = result {
            log::warn!("could not request storage permission: {err:?}");
        }
    }));
}

pub(crate) fn setup_android_storage_links(paths: &AndroidGuestPaths) -> Result<(), String> {
    let storage = paths.host_home.join("storage");
    // Preserve user files and custom links inside ~/storage: only create the
    // directory when missing and refresh the standard symlinks below.
    if storage.symlink_metadata().is_ok() {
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

pub(crate) fn setup_android_storage_links_current() -> Result<(), String> {
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.clone())
    else {
        return Err("Android guest paths are not initialized".to_string());
    };
    setup_android_storage_links(&paths)
}
