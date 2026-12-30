use super::*;

pub(crate) fn android_dns_servers() -> Option<Vec<String>> {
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

pub(crate) fn write_atomic_file(path: &Path, content: &str, mode: u32) -> Result<(), String> {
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

pub(crate) fn write_guest_ssh_config(rootfs: &Path) -> Result<(), String> {
    if !rootfs.join("etc/debian_version").is_file() {
        return Ok(());
    }
    let dir = rootfs.join("etc/ssh/ssh_config.d");
    fs::create_dir_all(&dir)
        .map_err(|err| format!("could not create /etc/ssh/ssh_config.d: {err}"))?;
    write_atomic_file(
        &dir.join("10-darky.conf"),
        darky_core::snippets::DARKY_SSH_CONFIG,
        0o644,
    )
}

/// Normalize DNS servers for `/etc/resolv.conf`: skip invalid entries and
/// IPv6 link-local addresses (whose `%iface` scope is stripped), deduplicate,
/// and fall back to `DEFAULT_DNS` when nothing usable remains.
pub(crate) fn normalize_dns_servers(servers: &[String]) -> Vec<String> {
    let mut normalized: Vec<String> = Vec::new();
    for server in servers {
        let trimmed = server.trim();
        if !valid_dns_server(trimmed) {
            continue;
        }
        let base = trimmed.split('%').next().unwrap_or(trimmed);
        let Ok(address) = base.parse::<std::net::IpAddr>() else {
            continue;
        };
        if let std::net::IpAddr::V6(ipv6) = address {
            if ipv6.is_unicast_link_local() {
                continue;
            }
        }
        let value = address.to_string();
        if !normalized.contains(&value) {
            normalized.push(value);
        }
    }
    if normalized.is_empty() {
        normalized = DEFAULT_DNS
            .iter()
            .map(|server| (*server).to_string())
            .collect();
    }
    normalized
}

pub(crate) fn write_guest_network_config(paths: &AndroidGuestPaths) -> Result<(), String> {
    let rootfs = &paths.rootfs;
    if !rootfs.join("etc/debian_version").is_file() {
        return Ok(());
    }
    let normalized = normalize_dns_servers(&android_dns_servers().unwrap_or_default());
    let mut resolv = String::from("# Written by Darky.\n");
    for server in normalized {
        resolv.push_str(&format!("nameserver {server}\n"));
    }
    write_atomic_file(&rootfs.join("etc/resolv.conf"), &resolv, 0o644)?;
    let hosts_path = rootfs.join("etc/hosts");
    if fs::symlink_metadata(&hosts_path).is_err() {
        write_atomic_file(&hosts_path, "127.0.0.1 localhost\n::1 localhost\n", 0o644)?;
    }
    Ok(())
}

/// Schedule a full Debian guest reinstall on the next launch. The existing
/// rootfs is removed in `prepare_environment` before extraction starts.
pub fn request_guest_reset() -> bool {
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().cloned())
    else {
        return false;
    };
    match write_atomic_file(&paths.base.join(".darky-reset-requested"), "reset\n", 0o600) {
        Ok(()) => true,
        Err(err) => {
            log::warn!("could not schedule Android guest reset: {err}");
            false
        }
    }
}

/// Start an explicit rootfs restore on the next setup/launch. The restore
/// itself runs on the background guest-setup thread before extraction.
pub fn request_guest_restore() -> bool {
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().cloned())
    else {
        return false;
    };
    if !rootfs_backup_exists(&paths) {
        return false;
    }
    write_atomic_file(
        &paths.base.join(".darky-restore-requested"),
        "restore\n",
        0o600,
    )
    .is_ok()
}

pub(crate) fn finish_rootfs_task(outcome: RootfsTaskOutcome) {
    let is_backup = matches!(outcome, RootfsTaskOutcome::Backup(_));
    if let Ok(mut queue) = ROOTFS_TASK_RESULT.lock() {
        queue.push_back(outcome);
    }
    if is_backup {
        ROOTFS_BACKUP_ACTIVE.store(false, Ordering::SeqCst);
    } else {
        ROOTFS_USAGE_ACTIVE.store(false, Ordering::SeqCst);
    }
    wake_event_loop();
}

/// Archive the guest rootfs on a worker thread for the Settings UI.
pub fn start_rootfs_backup() -> bool {
    if ROOTFS_BACKUP_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return false;
    }
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().cloned())
    else {
        ROOTFS_BACKUP_ACTIVE.store(false, Ordering::SeqCst);
        return false;
    };
    let spawn = thread::Builder::new()
        .name("darky-rootfs-backup".into())
        .spawn(move || {
            let outcome = backup_guest_rootfs(&paths);
            finish_rootfs_task(RootfsTaskOutcome::Backup(outcome));
        });
    if spawn.is_err() {
        ROOTFS_BACKUP_ACTIVE.store(false, Ordering::SeqCst);
        return false;
    }
    true
}

/// Measure rootfs disk usage without following symlinks on a worker thread.
pub fn start_rootfs_usage() -> bool {
    if ROOTFS_USAGE_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return false;
    }
    let Some(paths) = ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().cloned())
    else {
        ROOTFS_USAGE_ACTIVE.store(false, Ordering::SeqCst);
        return false;
    };
    let spawn = thread::Builder::new()
        .name("darky-rootfs-usage".into())
        .spawn(move || {
            let outcome = rootfs_disk_usage(&paths.rootfs);
            finish_rootfs_task(RootfsTaskOutcome::Usage(outcome));
        });
    if spawn.is_err() {
        ROOTFS_USAGE_ACTIVE.store(false, Ordering::SeqCst);
        return false;
    }
    true
}

pub fn poll_rootfs_task() -> Option<RootfsTaskOutcome> {
    ROOTFS_TASK_RESULT
        .lock()
        .ok()
        .and_then(|mut queue| queue.pop_front())
}

pub fn rootfs_backup_running() -> bool {
    ROOTFS_BACKUP_ACTIVE.load(Ordering::SeqCst)
}

pub fn rootfs_backup_available() -> bool {
    ANDROID_GUEST_PATHS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().map(rootfs_backup_exists))
        .unwrap_or(false)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns_normalization_filters_link_local_and_falls_back() {
        let servers = vec![
            "fe80::1%wlan0".to_string(),
            "1.1.1.1".to_string(),
            "2606:4700:4700::1111".to_string(),
            "1.1.1.1".to_string(),
            "not-an-ip".to_string(),
        ];
        assert_eq!(
            normalize_dns_servers(&servers),
            vec!["1.1.1.1".to_string(), "2606:4700:4700::1111".to_string()]
        );
        let only_link_local = vec!["fe80::1%wlan0".to_string(), "fe80::2".to_string()];
        let expected: Vec<String> = DEFAULT_DNS.iter().map(|s| (*s).to_string()).collect();
        assert_eq!(normalize_dns_servers(&only_link_local), expected);
    }
}
