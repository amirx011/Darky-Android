use super::*;

static HELPER_SHUTDOWN: AtomicBool = AtomicBool::new(false);
static HELPER_RUNNING: AtomicBool = AtomicBool::new(false);
static HELPER_THREADS: Mutex<Vec<thread::JoinHandle<()>>> = Mutex::new(Vec::new());
static HELPER_SERVER_THREAD: Mutex<Option<thread::JoinHandle<()>>> = Mutex::new(None);
static HELPER_SOCKET_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
static PACK_INSTALL_ACTIVE: AtomicBool = AtomicBool::new(false);
static LAST_TOAST_MS: AtomicU64 = AtomicU64::new(u64::MAX);
static LAST_NOTIFICATION_MS: AtomicU64 = AtomicU64::new(u64::MAX);
static LAST_VIBRATE_MS: AtomicU64 = AtomicU64::new(u64::MAX);

const TOAST_MIN_INTERVAL_MS: u64 = 500;
const NOTIFICATION_MIN_INTERVAL_MS: u64 = 500;
const VIBRATE_MIN_INTERVAL_MS: u64 = 250;

fn monotonic_ms() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

fn rate_limit_allows(slot: &AtomicU64, min_interval_ms: u64) -> bool {
    let now = monotonic_ms();
    let previous = slot.load(Ordering::Acquire);
    let last = (previous != u64::MAX).then_some(previous);
    let Some(next) = helper_proto::rate_limit_next(last, now, min_interval_ms) else {
        return false;
    };
    slot.compare_exchange(previous, next, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

fn canonical_allowed_share_path(path: &Path) -> Option<PathBuf> {
    crate::rootfs_util::canonical_allowed_share_path(path)
}

pub(crate) fn url_allowed(url: &str) -> bool {
    crate::url_allowed(url)
}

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
            if media_scan(path) {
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
                        "Darky helper: unknown pack: {pack} (available: dev)\n"
                    ),
                ),
            },
            _ => (
                1,
                String::new(),
                "Darky helper: usage: darky install-pack <dev>\n".to_string(),
            ),
        },
        "version" => (0, format!("{}\n", env!("CARGO_PKG_VERSION")), String::new()),
        "help" | "--help" | "-h" => (
            0,
            "Darky helper commands: open-url <url>, clipboard-get, clipboard-set <text>, setup-storage, wake-lock, wake-unlock, rc <subcommand>, share <file>|--text <text>, pick-file, storage-get, toast <message>, notification [--id ID] [--urgency low|default|high] <title> [body], notification-cancel <id>, battery-status, network-info, media-scan <path>, dialog [--title TITLE] <message>, vibrate [ms], install-pack <dev>, reload-settings, rc-intent-enable, rc-intent-disable, version, help\n"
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

fn guest_package_command_args(args: &[&str]) -> Vec<String> {
    let mut argv = vec![
        "/usr/bin/env".to_string(),
        "DEBIAN_FRONTEND=noninteractive".to_string(),
    ];
    argv.extend(args.iter().map(|arg| (*arg).to_string()));
    argv
}

fn client_disconnected(stream: &UnixStream) -> bool {
    use std::os::fd::AsRawFd;
    let mut byte = 0u8;
    // SAFETY: the stream owns a valid fd for the duration of this call and
    // `byte` is a writable one-byte buffer. MSG_PEEK does not consume input.
    let result = unsafe {
        libc::recv(
            stream.as_raw_fd(),
            (&mut byte as *mut u8).cast(),
            1,
            libc::MSG_PEEK | libc::MSG_DONTWAIT,
        )
    };
    if result == 0 {
        return true;
    }
    if result < 0 {
        let err = std::io::Error::last_os_error();
        return !matches!(
            err.kind(),
            std::io::ErrorKind::WouldBlock
                | std::io::ErrorKind::TimedOut
                | std::io::ErrorKind::Interrupted
        );
    }
    false
}

fn run_guest_package_command_interruptible(
    args: &[&str],
    client: Option<&UnixStream>,
) -> Result<std::process::Output, String> {
    let Some(stream) = client else {
        return run_guest_package_command(args);
    };
    let argv = guest_package_command_args(args);
    let mut child = darky_core::pty::spawn_android_guest_command(&argv)?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stdout_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let stderr_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let mut interrupted = false;
    let status = loop {
        if HELPER_SHUTDOWN.load(Ordering::SeqCst) || client_disconnected(stream) {
            interrupted = true;
            let _ = child.kill();
            break child
                .wait()
                .map_err(|err| format!("could not reap install command: {err}"));
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!("could not wait for install command: {err}"));
            }
        }
    };
    let _ = stream.set_read_timeout(Some(HELPER_IO_TIMEOUT));
    let stdout = stdout_thread.join().unwrap_or_default();
    let mut stderr = stderr_thread.join().unwrap_or_default();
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

fn dispatch_install_pack(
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

pub(crate) fn read_helper_command(
    stream: &mut UnixStream,
) -> Result<(String, bool), (bool, String)> {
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
                return Ok((String::from_utf8_lossy(&prefix[..end]).into_owned(), false));
            }
            Ok(n) => {
                filled += n;
                // A legacy short command ending in NUL (e.g. "ls\0") fits
                // inside the prefix; don't block waiting for more bytes.
                if let Some(end) = prefix[..filled].iter().position(|byte| *byte == 0) {
                    return Ok((String::from_utf8_lossy(&prefix[..end]).into_owned(), false));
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

pub(crate) fn write_helper_response(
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

pub(crate) fn handle_helper_client(mut stream: UnixStream) {
    let _ = stream.set_read_timeout(Some(HELPER_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HELPER_IO_TIMEOUT));
    match read_helper_command(&mut stream) {
        Ok((command, framed)) => {
            let (code, stdout, stderr) = match parse_shell_words(&command) {
                Ok(args) => dispatch_android_helper(&args, Some(&stream)),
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

pub(crate) fn start_android_helper_server(paths: &AndroidGuestPaths) {
    if HELPER_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    HELPER_SHUTDOWN.store(false, Ordering::SeqCst);
    if let Some(parent) = paths.helper_socket.parent() {
        let _ = fs::create_dir_all(parent);
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }
    let _ = fs::remove_file(&paths.helper_socket);
    let listener = match UnixListener::bind(&paths.helper_socket) {
        Ok(listener) => listener,
        Err(err) => {
            HELPER_RUNNING.store(false, Ordering::SeqCst);
            log::warn!(
                "could not bind Darky helper socket {}: {err}",
                paths.helper_socket.display()
            );
            return;
        }
    };
    if let Ok(mut slot) = HELPER_SOCKET_PATH.lock() {
        *slot = Some(paths.helper_socket.clone());
    }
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
    let mut handles = Vec::with_capacity(HELPER_WORKERS + 1);
    for worker in 0..HELPER_WORKERS {
        let rx = Arc::clone(&rx);
        match thread::Builder::new()
            .name(format!("darky-helper-{worker}"))
            .spawn(move || loop {
                let stream = {
                    let Ok(queue) = rx.lock() else { break };
                    match queue.recv() {
                        Ok(stream) => stream,
                        Err(_) => break,
                    }
                };
                if HELPER_SHUTDOWN.load(Ordering::SeqCst) {
                    break;
                }
                handle_helper_client(stream);
            }) {
            Ok(handle) => handles.push(handle),
            Err(err) => log::warn!("could not start helper worker: {err}"),
        }
    }
    if let Ok(handle) = thread::Builder::new()
        .name("darky-helper-server".into())
        .spawn(move || {
            for incoming in listener.incoming() {
                if HELPER_SHUTDOWN.load(Ordering::SeqCst) {
                    break;
                }
                match incoming {
                    Ok(stream) => match tx.try_send(stream) {
                        Ok(()) => {}
                        Err(TrySendError::Full(stream)) => {
                            log::warn!("Darky helper queue is full; dropping connection");
                            drop(stream);
                        }
                        Err(TrySendError::Disconnected(_)) => break,
                    },
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(err) => {
                        if HELPER_SHUTDOWN.load(Ordering::SeqCst) {
                            break;
                        }
                        log::warn!("Darky helper socket accept failed: {err}");
                        thread::sleep(Duration::from_millis(50));
                    }
                }
            }
            drop(tx);
            drop(listener);
            HELPER_RUNNING.store(false, Ordering::SeqCst);
        })
    {
        if let Ok(mut slot) = HELPER_SERVER_THREAD.lock() {
            *slot = Some(handle);
        }
    } else {
        HELPER_RUNNING.store(false, Ordering::SeqCst);
        log::warn!("could not start helper server thread");
    }
    if let Ok(mut slot) = HELPER_THREADS.lock() {
        *slot = handles;
    }
}

/// Stop the helper listener and workers. Called when the native loop ends so
/// an Activity recreation does not leak threads or hold the old socket.
pub(crate) fn stop_android_helper_server() {
    if !HELPER_RUNNING.load(Ordering::SeqCst)
        && HELPER_THREADS.lock().map(|h| h.is_empty()).unwrap_or(true)
    {
        return;
    }
    HELPER_SHUTDOWN.store(true, Ordering::SeqCst);
    // Unblock any worker waiting on the file picker.
    deliver_pick_result(None);
    if let Some(path) = HELPER_SOCKET_PATH
        .lock()
        .ok()
        .and_then(|mut slot| slot.take())
    {
        let _ = UnixStream::connect(&path);
    }
    if let Some(handle) = HELPER_SERVER_THREAD
        .lock()
        .ok()
        .and_then(|mut slot| slot.take())
    {
        let _ = handle.join();
    }
    // Worker threads may be blocked in pick-file or apt/proot child
    // processes; the picker was unblocked above and install-pack kills its
    // child on shutdown/disconnect, so do not join indefinitely here.
    let _workers = HELPER_THREADS
        .lock()
        .map(|mut slot| std::mem::take(&mut *slot))
        .unwrap_or_default();
    HELPER_RUNNING.store(false, Ordering::SeqCst);
}

pub(crate) fn android_native_library_dir() -> Option<PathBuf> {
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
