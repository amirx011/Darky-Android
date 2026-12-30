use super::*;

pub(crate) use dispatch::dispatch_android_helper;

mod dispatch;

static HELPER_SHUTDOWN: AtomicBool = AtomicBool::new(false);

pub(crate) fn helper_shutdown_requested() -> bool {
    HELPER_SHUTDOWN.load(Ordering::SeqCst)
}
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
    deliver_pick_result(0, None);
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
