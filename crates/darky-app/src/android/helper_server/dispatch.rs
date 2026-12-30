use super::*;

pub(crate) fn dispatch_android_helper(
    args: &[String],
    client: Option<&UnixStream>,
) -> (i32, String, String) {
    let Some(command) = args.first().map(String::as_str) else {
        return (0, String::new(), String::new());
    };
    if helper_proto::helper_requires_foreground(command) && !helper_foreground() {
        return (
            1,
            String::new(),
            format!("Darky helper: {command} requires Darky to be in the foreground\n"),
        );
    }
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
        "clipboard-get" => {
            let policy = helper_clipboard_policy();
            let foreground = helper_foreground();
            if !helper_proto::helper_clipboard_read_allowed(policy, foreground) {
                log::info!(
                    "clipboard-get denied: policy={policy} foreground={foreground}"
                );
                return (
                    1,
                    String::new(),
                    "Darky helper: clipboard-get requires osc52ReadPolicy=on and Darky in the foreground\n"
                        .to_string(),
                );
            }
            match clipboard_load() {
                Some(text) => (0, text, String::new()),
                None => (0, String::new(), String::new()),
            }
        }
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
            let rest = &args[1..];
            if rest.is_empty() {
                return (
                    1,
                    String::new(),
                    "Darky helper: share needs a file path or --text <text>\n".to_string(),
                );
            }
            if rest[0] == "--text" || rest[0] == "-t" {
                let text = rest[1..].join(" ");
                if text.is_empty() {
                    return (
                        1,
                        String::new(),
                        "Darky helper: share --text needs text to share\n".to_string(),
                    );
                }
                if share_text(&text) {
                    return (0, String::new(), String::new());
                }
                return (
                    1,
                    String::new(),
                    "Darky helper: could not share text\n".to_string(),
                );
            }
            let guest = rest.join(" ");
            let guest = guest.trim();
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
            let Some(host) = canonical_allowed_share_path(&host) else {
                return (
                    1,
                    String::new(),
                    format!("Darky helper: file is outside shared storage: {guest}\n"),
                );
            };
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
        "toast" => {
            let text = args[1..].join(" ");
            if text.trim().is_empty() {
                return (
                    1,
                    String::new(),
                    "Darky helper: toast needs a message\n".to_string(),
                );
            }
            if !rate_limit_allows(&LAST_TOAST_MS, TOAST_MIN_INTERVAL_MS) {
                return (
                    1,
                    String::new(),
                    "Darky helper: toast rate limited\n".to_string(),
                );
            }
            if show_toast_message(&text) {
                (0, String::new(), String::new())
            } else {
                (
                    1,
                    String::new(),
                    "Darky helper: could not show toast\n".to_string(),
                )
            }
        }
        "notification" => match parse_notification_args(&args[1..]) {
            Ok(parsed) => {
                if !rate_limit_allows(&LAST_NOTIFICATION_MS, NOTIFICATION_MIN_INTERVAL_MS) {
                    return (
                        1,
                        String::new(),
                        "Darky helper: notification rate limited\n".to_string(),
                    );
                }
                if post_notification_rich(
                    &parsed.title,
                    &parsed.body,
                    parsed.id.as_deref(),
                    parsed.urgency,
                ) {
                    (0, String::new(), String::new())
                } else {
                    (
                        1,
                        String::new(),
                        "Darky helper: could not post notification\n".to_string(),
                    )
                }
            }
            Err(err) => (
                1,
                String::new(),
                format!(
                    "Darky helper: notification: {err}\nusage: darky-notification [--id ID] [--urgency low|default|high] <title> [body...]\n"
                ),
            ),
        },
        "notification-cancel" => {
            let id = args.get(1).map(|value| value.trim()).unwrap_or("");
            if id.is_empty() {
                return (
                    1,
                    String::new(),
                    "Darky helper: notification-cancel needs an id\n".to_string(),
                );
            }
            if cancel_android_notification(id) {
                (0, String::new(), String::new())
            } else {
                (
                    1,
                    String::new(),
                    format!("Darky helper: could not cancel notification: {id}\n"),
                )
            }
        }
        "battery-status" => match battery_status() {
            Some(json) if !json.trim().is_empty() => (0, format!("{json}\n"), String::new()),
            _ => (
                1,
                String::new(),
                "Darky helper: battery status unavailable\n".to_string(),
            ),
        },
        "network-info" => match network_info() {
            Some(json) if !json.trim().is_empty() => (0, format!("{json}\n"), String::new()),
            _ => (
                1,
                String::new(),
                "Darky helper: network info unavailable\n".to_string(),
            ),
        },
        "media-scan" => {
            let path = args[1..].join(" ");
            let path = path.trim();
            if path.is_empty() {
                return (
                    1,
                    String::new(),
                    "Darky helper: media-scan needs a path\n".to_string(),
                );
            }
            let Some(host_path) = resolve_media_scan_path(path) else {
                return (
                    1,
                    String::new(),
                    format!("Darky helper: media-scan path is missing or outside shared storage: {path}\n"),
                );
            };
            if media_scan(&host_path) {
                (0, String::new(), String::new())
            } else {
                (
                    1,
                    String::new(),
                    format!("Darky helper: could not scan {path}\n"),
                )
            }
        }
        "dialog" => match parse_dialog_args(&args[1..]) {
            Ok(parsed) => {
                if show_dialog(&parsed.title, &parsed.message) {
                    (0, String::new(), String::new())
                } else {
                    (
                        1,
                        String::new(),
                        "Darky helper: could not show dialog\n".to_string(),
                    )
                }
            }
            Err(err) => (
                1,
                String::new(),
                format!(
                    "Darky helper: dialog: {err}\nusage: darky-dialog [--title TITLE] <message...>\n"
                ),
            ),
        },
        "vibrate" => {
            let ms = match args.get(1) {
                Some(value) => match value.trim().parse::<u64>() {
                    Ok(ms) => ms,
                    Err(_) => {
                        return (
                            1,
                            String::new(),
                            format!("Darky helper: invalid vibration duration: {value}\n"),
                        )
                    }
                },
                None => 200,
            };
            if !rate_limit_allows(&LAST_VIBRATE_MS, VIBRATE_MIN_INTERVAL_MS) {
                return (
                    1,
                    String::new(),
                    "Darky helper: vibrate rate limited\n".to_string(),
                );
            }
            if vibrate(ms) {
                (0, String::new(), String::new())
            } else {
                (
                    1,
                    String::new(),
                    "Darky helper: could not vibrate\n".to_string(),
                )
            }
        }
        "reload-settings" => {
            let wired = request_settings_reload();
            log::info!("settings reload requested (wired={wired})");
            if wired {
                (0, String::new(), String::new())
            } else {
                (
                    1,
                    String::new(),
                    "Darky helper: event loop is not ready for settings reload\n".to_string(),
                )
            }
        }
        "pick-file" | "storage-get" => match pick_file() {
            Some(path) => (0, format!("{path}\n"), String::new()),
            None => (
                1,
                String::new(),
                "Darky helper: no file picked\n".to_string(),
            ),
        },
        "rc-intent-enable" => {
            if args.len() > 1 {
                return (
                    1,
                    String::new(),
                    "Darky helper: rc-intent-enable generates its token internally; run it without arguments and copy the printed token\n".to_string(),
                );
            }
            match enable_rc_intent(true) {
                Some(token) => (0, format!("{token}\n"), String::new()),
                None => (
                    1,
                    String::new(),
                    "Darky helper: could not enable rc intent bridge\n".to_string(),
                ),
            }
        }
        "rc-intent-disable" => {
            if disable_rc_intent() {
                (0, String::new(), String::new())
            } else {
                (
                    1,
                    String::new(),
                    "Darky helper: could not disable rc intent bridge\n".to_string(),
                )
            }
        }
        "install-pack" => match args.get(1).map(String::as_str) {
            Some(pack) if args.len() == 2 => match helper_proto::pack_packages(pack) {
                Some(packages) => dispatch_install_pack(pack, &packages, client),
                None => (
                    1,
                    String::new(),
                    format!(
                        "Darky helper: unknown pack: {pack} (available: dev, agents, gui)\n"
                    ),
                ),
            },
            _ => (
                1,
                String::new(),
                "Darky helper: usage: darky install-pack <dev|agents|gui>\n".to_string(),
            ),
        },
        "display" => match (args.get(1).map(String::as_str), args.len()) {
            (Some("start"), 2) => match crate::display::start_default() {
                Ok(runtime) => (
                    0,
                    format!("display: started ({})\n", runtime.handle().socket_path().display()),
                    String::new(),
                ),
                Err(err) => (1, String::new(), format!("Darky helper: {err}\n")),
            },
            (Some("stop"), 2) => {
                crate::display::stop();
                (0, "display: stopped\n".to_string(), String::new())
            }
            (Some("status"), 2) => (
                0,
                format!("{}\n", crate::display::status()),
                String::new(),
            ),
            _ => (
                1,
                String::new(),
                "Darky helper: usage: darky display <start|stop|status>\n".to_string(),
            ),
        },
        "xwayland" => match (args.get(1).map(String::as_str), args.len()) {
            (Some("start"), 2) => match crate::display::start_xwayland() {
                Ok(message) => (0, format!("{message}\n"), String::new()),
                Err(err) => (1, String::new(), format!("Darky helper: {err}\n")),
            },
            (Some("stop"), 2) => {
                crate::display::stop_xwayland();
                (0, "xwayland: stopped\n".to_string(), String::new())
            }
            _ => (
                1,
                String::new(),
                "Darky helper: usage: darky xwayland <start|stop>\n".to_string(),
            ),
        },
        "version" => (0, format!("{}\n", env!("CARGO_PKG_VERSION")), String::new()),
        "help" | "--help" | "-h" => (
            0,
            "Darky helper commands: open-url <url>, clipboard-get, clipboard-set <text>, setup-storage, wake-lock, wake-unlock, rc <subcommand>, share <file>|--text <text>, pick-file, storage-get, toast <message>, notification [--id ID] [--urgency low|default|high] <title> [body], notification-cancel <id>, battery-status, network-info, media-scan <path>, dialog [--title TITLE] <message>, vibrate [ms], install-pack <dev|agents|gui>, display <start|stop|status>, xwayland <start|stop>, reload-settings, rc-intent-enable, rc-intent-disable, version, help\n"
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

pub(super) fn guest_package_command_args(args: &[&str]) -> Vec<String> {
    let mut argv = vec![
        "/usr/bin/env".to_string(),
        "DEBIAN_FRONTEND=noninteractive".to_string(),
    ];
    argv.extend(args.iter().map(|arg| (*arg).to_string()));
    argv
}

/// Resolve a guest media-scan path to a canonical host file inside allowed
/// shared storage. Missing files and paths outside shared roots are rejected.
pub(super) fn resolve_media_scan_path(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty() {
        return None;
    }
    let expanded = expand_guest_path(path);
    let host = darky_core::pty::guest_to_host(&expanded);
    canonical_allowed_share_path(&host).map(|path| path.to_string_lossy().into_owned())
}

fn abort_guest_package_command(child: &mut std::process::Child) {
    darky_core::pty::terminate_android_guest_background(child);
}

fn wait_after_termination(
    child: &mut std::process::Child,
) -> Result<std::process::ExitStatus, String> {
    let deadline = std::time::Instant::now() + Duration::from_millis(250);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if std::time::Instant::now() >= deadline => {
                return Err("package command did not exit after termination".to_string());
            }
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(err) => {
                return Err(format!("could not reap install command: {err}"));
            }
        }
    }
}

fn client_disconnect_mask() -> i16 {
    libc::POLLHUP | libc::POLLERR | libc::POLLNVAL
}

pub(super) fn client_disconnected(stream: &UnixStream) -> bool {
    use std::os::fd::AsRawFd;
    let mut pollfd = libc::pollfd {
        fd: stream.as_raw_fd(),
        events: libc::POLLIN | libc::POLLHUP | libc::POLLERR,
        revents: 0,
    };
    // SAFETY: `pollfd` is a valid one-element pollfd array for the duration of
    // the call and refers to the live descriptor owned by `stream`.
    let result = unsafe { libc::poll(&mut pollfd, 1, 0) };
    if result < 0 {
        let err = std::io::Error::last_os_error();
        return !matches!(
            err.kind(),
            std::io::ErrorKind::WouldBlock
                | std::io::ErrorKind::TimedOut
                | std::io::ErrorKind::Interrupted
        );
    }
    result > 0 && (pollfd.revents & client_disconnect_mask()) != 0
}

pub(super) fn run_guest_package_command_interruptible(
    args: &[&str],
    client: Option<&UnixStream>,
) -> Result<std::process::Output, String> {
    let Some(stream) = client else {
        return run_guest_package_command(args);
    };
    let argv = guest_package_command_args(args);
    let mut child = darky_core::pty::spawn_android_guest_command_grouped(&argv)?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let (stdout_tx, stdout_rx) = mpsc::channel();
    let (stderr_tx, stderr_rx) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stdout_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        let _ = stdout_tx.send(buf);
    });
    thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        let _ = stderr_tx.send(buf);
    });
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let mut interrupted = false;
    let status = loop {
        if HELPER_SHUTDOWN.load(Ordering::SeqCst) || client_disconnected(stream) {
            interrupted = true;
            abort_guest_package_command(&mut child);
            break wait_after_termination(&mut child);
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(err) => {
                abort_guest_package_command(&mut child);
                break Err(format!("could not wait for install command: {err}"));
            }
        }
    };
    let _ = stream.set_read_timeout(Some(HELPER_IO_TIMEOUT));
    let drain_timeout = if interrupted {
        Duration::from_millis(200)
    } else {
        Duration::from_secs(2)
    };
    let stdout = stdout_rx.recv_timeout(drain_timeout).unwrap_or_default();
    let mut stderr = stderr_rx.recv_timeout(drain_timeout).unwrap_or_default();
    let status = status?;
    if interrupted && !String::from_utf8_lossy(&stderr).contains("interrupted") {
        if !stderr.is_empty() && !stderr.ends_with(b"\n") {
            stderr.push(b'\n');
        }
        stderr.extend_from_slice(b"Darky helper: package installation interrupted\n");
    }
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

pub(super) fn dispatch_install_pack(
    pack: &str,
    packages: &[&str],
    client: Option<&UnixStream>,
) -> (i32, String, String) {
    if PACK_INSTALL_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return (
            1,
            String::new(),
            "Darky helper: another package pack installation is already running\n".to_string(),
        );
    }
    struct PackInstallGuard;
    impl Drop for PackInstallGuard {
        fn drop(&mut self) {
            PACK_INSTALL_ACTIVE.store(false, Ordering::SeqCst);
        }
    }
    let _guard = PackInstallGuard;
    with_guest_package_lock(|| {
        let fmt_output = |output: std::process::Output| -> (i32, String, String) {
            (
                output.status.code().unwrap_or(1),
                String::from_utf8_lossy(&output.stdout).into_owned(),
                String::from_utf8_lossy(&output.stderr).into_owned(),
            )
        };
        match run_guest_package_command_interruptible(&["/usr/bin/apt-get", "update"], client) {
            Ok(output) if output.status.success() => {}
            Ok(output) => return fmt_output(output),
            Err(err) => {
                return (
                    1,
                    String::new(),
                    format!("Darky helper: could not update apt lists for pack {pack}: {err}\n"),
                );
            }
        }
        let mut command: Vec<&str> = vec![
            "/usr/bin/apt-get",
            "install",
            "--yes",
            "--no-install-recommends",
        ];
        command.extend(packages.iter().copied());
        match run_guest_package_command_interruptible(&command, client) {
            Ok(output) => {
                let (code, stdout, stderr) = fmt_output(output);
                if code == 0 {
                    configure_guest_fastfetch();
                }
                (code, stdout, stderr)
            }
            Err(err) => (
                1,
                String::new(),
                format!("Darky helper: could not install pack {pack}: {err}\n"),
            ),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn disconnect_mask_includes_pollnval() {
        assert_ne!(client_disconnect_mask() & libc::POLLNVAL, 0);
        assert_ne!(client_disconnect_mask() & libc::POLLHUP, 0);
        assert_ne!(client_disconnect_mask() & libc::POLLERR, 0);
    }

    #[test]
    fn half_closed_client_is_not_treated_as_disconnected() {
        let (server, peer) = UnixStream::pair().expect("socket pair");
        assert!(!client_disconnected(&server));
        peer.shutdown(std::net::Shutdown::Write)
            .expect("shutdown write half");
        assert!(
            !client_disconnected(&server),
            "shutdown(SHUT_WR) must not cancel a package install"
        );
        drop(peer);
        let deadline = Instant::now() + Duration::from_secs(1);
        while !client_disconnected(&server) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            client_disconnected(&server),
            "dropping the peer must report disconnect"
        );
    }

    #[test]
    fn media_scan_rejects_empty_missing_and_outside_paths() {
        assert!(resolve_media_scan_path("").is_none());
        assert!(resolve_media_scan_path("   ").is_none());
        assert!(resolve_media_scan_path("/etc/passwd").is_none());
        assert!(resolve_media_scan_path("/sdcard/darky-missing-media-scan-test")
            .is_none());
        let code = dispatch_android_helper(&["media-scan".to_string()], None).0;
        assert_eq!(code, 1);
    }

    #[cfg(unix)]
    #[test]
    fn interrupted_package_command_terminates_whole_group() {
        use std::os::unix::process::CommandExt;
        use std::process::Command;
        let pid_file = std::env::temp_dir().join(format!(
            "darky-dispatch-group-{}.pid",
            std::process::id()
        ));
        let _ = fs::remove_file(&pid_file);
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("sleep 30 & echo $! > {}; wait", pid_file.display()))
            .process_group(0)
            .spawn()
            .expect("spawn grouped child");
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut sleep_pid = None;
        while Instant::now() < deadline && sleep_pid.is_none() {
            sleep_pid = fs::read_to_string(&pid_file)
                .ok()
                .and_then(|raw| raw.trim().parse::<u32>().ok());
            if sleep_pid.is_none() {
                thread::sleep(Duration::from_millis(10));
            }
        }
        let sleep_pid = sleep_pid.expect("descendant pid");
        abort_guest_package_command(&mut child);
        assert!(child.try_wait().expect("try_wait").is_some());
        let deadline = Instant::now() + Duration::from_secs(1);
        let alive = || std::path::Path::new(&format!("/proc/{sleep_pid}")).exists();
        while Instant::now() < deadline && alive() {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!alive(), "descendant {sleep_pid} survived interruption");
        let _ = fs::remove_file(&pid_file);
    }
}
