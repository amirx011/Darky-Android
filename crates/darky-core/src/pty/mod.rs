use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use android_guest::*;
use reap::*;

pub(crate) fn default_guest_cwd(storage_access: bool, sdcard_present: bool) -> &'static str {
    if storage_access && sdcard_present {
        GUEST_STORAGE
    } else {
        GUEST_HOME
    }
}


/// Events sent from a PTY session to the UI.
#[derive(Clone, Debug)]
pub enum PtyEvent {
    Data { data: Vec<u8> },
    Exit { code: Option<i32> },
    Error { message: String },
}

/// Maximum number of queued input chunks per PTY writer thread.
const WRITER_QUEUE_CHUNKS: usize = 256;
/// Maximum queued (+ in-flight) input bytes per PTY writer thread before
/// backpressure kicks in so a paused/hung terminal cannot grow RAM unbounded.
const WRITER_QUEUE_MAX_BYTES: usize = 8 * 1024 * 1024;
/// Deadline for the reader thread to reap a child after PTY EOF before it
/// reports an unknown exit code and exits (so stuck `proot` children do not
/// leak reader threads forever).
const READER_EXIT_DEADLINE: Duration = Duration::from_secs(2);

struct WriteBudgetState {
    queued_bytes: usize,
    closed: bool,
}

/// Byte budget shared between a PTY writer thread and its queued senders.
struct WriteBudget {
    state: Mutex<WriteBudgetState>,
    space: Condvar,
}

impl WriteBudget {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(WriteBudgetState {
                queued_bytes: 0,
                closed: false,
            }),
            space: Condvar::new(),
        })
    }

    fn try_reserve(&self, bytes: usize) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if state.closed || state.queued_bytes.saturating_add(bytes) > WRITER_QUEUE_MAX_BYTES {
            return false;
        }
        state.queued_bytes += bytes;
        true
    }

    fn reserve_blocking(&self, bytes: usize) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        loop {
            if state.closed {
                return false;
            }
            // An oversized single write is allowed through once the queue is
            // empty so protocol streams larger than the cap still make progress.
            if state.queued_bytes == 0
                || state.queued_bytes.saturating_add(bytes) <= WRITER_QUEUE_MAX_BYTES
            {
                state.queued_bytes = state.queued_bytes.saturating_add(bytes);
                return true;
            }
            state = match self.space.wait(state) {
                Ok(state) => state,
                Err(_) => return false,
            };
        }
    }

    fn release(&self, bytes: usize) {
        if let Ok(mut state) = self.state.lock() {
            state.queued_bytes = state.queued_bytes.saturating_sub(bytes);
            self.space.notify_all();
        }
    }

    fn close(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.closed = true;
            self.space.notify_all();
        }
    }
}

#[derive(Clone)]
struct WriteQueue {
    sender: SyncSender<Vec<u8>>,
    budget: Arc<WriteBudget>,
}

impl WriteQueue {
    fn try_write(&self, data: &[u8]) -> Result<(), String> {
        if data.is_empty() {
            return Ok(());
        }
        let len = data.len();
        if !self.budget.try_reserve(len) {
            return Err("terminal input queue is full".to_string());
        }
        match self.sender.try_send(data.to_vec()) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                self.budget.release(len);
                Err("terminal input queue is full".to_string())
            }
            Err(TrySendError::Disconnected(_)) => {
                self.budget.release(len);
                Err("terminal writer is closed".to_string())
            }
        }
    }

    fn write_blocking(&self, data: &[u8]) -> Result<(), String> {
        if data.is_empty() {
            return Ok(());
        }
        let len = data.len();
        if !self.budget.reserve_blocking(len) {
            return Err("terminal writer is closed".to_string());
        }
        match self.sender.send(data.to_vec()) {
            Ok(()) => Ok(()),
            Err(_) => {
                self.budget.release(len);
                Err("terminal writer is closed".to_string())
            }
        }
    }

    fn close(&self) {
        self.budget.close();
    }
}

struct PtySession {
    master: Box<dyn MasterPty + Send>,
    writer: WriteQueue,
    child: Arc<Mutex<Box<dyn Child + Send + Sync>>>,
    pid: Option<u32>,
    reaped: bool,
    last_cwd: PathBuf,
    /// Unique environment marker inherited by every process spawned in this
    /// session, including detached `setsid` jobs that leave the process tree.
    tag: String,
}

/// Owns every live PTY session in the app.
pub struct PtyManager {
    instance: u64,
    next_id: AtomicU32,
    sessions: Mutex<HashMap<u32, PtySession>>,
}

impl Default for PtyManager {
    fn default() -> Self {
        Self::new()
    }
}

impl PtyManager {
    pub fn new() -> Self {
        Self {
            instance: NEXT_MANAGER_INSTANCE.fetch_add(1, Ordering::Relaxed) + 1,
            next_id: AtomicU32::new(0),
            sessions: Mutex::new(HashMap::new()),
        }
    }

    /// Resolve the shell command the same way for spawning and for diagnostics.
    pub fn resolve_shell(shell: Option<&str>) -> String {
        if android_guest_active() {
            if let Some(value) = shell.map(str::trim).filter(|value| !value.is_empty()) {
                if let Some(path) = guest_shell_path(value) {
                    return path;
                }
            }
            if let Some(path) = android_guest_shell_from_link() {
                return path;
            }
            for fallback in ["/bin/bash", "/bin/sh"] {
                if guest_shell_exists(fallback) {
                    return fallback.to_string();
                }
            }
            return "/bin/bash".to_string();
        }
        shell
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                std::env::var("SHELL")
                    .ok()
                    .filter(|value| !value.is_empty())
            })
            .unwrap_or_else(|| {
                if cfg!(target_os = "android") {
                    "/system/bin/sh".to_string()
                } else {
                    "/bin/bash".to_string()
                }
            })
    }

    pub fn resolve_cwd(cwd: Option<&str>) -> PathBuf {
        if android_guest_active() {
            if let Some(path) = guest_path_for_cwd(cwd) {
                return PathBuf::from(path);
            }
            return PathBuf::from(android_guest_default_cwd());
        }
        cwd.map(str::trim)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_dir())
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
                    .filter(|path| path.is_dir())
            })
            .unwrap_or_else(|| {
                if cfg!(target_os = "android") {
                    PathBuf::from("/system/bin")
                } else {
                    PathBuf::from("/")
                }
            })
    }

    pub fn initial_cwd(cwd: Option<&str>) -> String {
        Self::resolve_cwd(cwd).to_string_lossy().into_owned()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn<F>(
        &self,
        shell: Option<String>,
        cwd: Option<String>,
        command: Option<Vec<String>>,
        env: Vec<(String, String)>,
        cols: u16,
        rows: u16,
        pixel_width: u16,
        pixel_height: u16,
        light_theme: bool,
        on_event: F,
    ) -> Result<u32, String>
    where
        F: Fn(PtyEvent) + Send + 'static,
    {
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: rows.max(2),
                cols: cols.max(2),
                pixel_width,
                pixel_height,
            })
            .map_err(|err| format!("could not open PTY: {err}"))?;

        // Make the line discipline treat input as UTF-8 so erase (`^?`)
        // removes a whole code point instead of one byte (for example Persian
        // or emoji input through the IME).
        #[cfg(any(target_os = "linux", target_os = "android"))]
        if let Some(fd) = pair.master.as_raw_fd() {
            // SAFETY: `fd` is borrowed from the live `PtyPair` master for this
            // block. `termios` is zero-initialized (valid for libc::termios),
            // `tcgetattr` either fills it or fails (checked before mutation),
            // and `tcsetattr` reads the initialized struct with a valid fd.
            unsafe {
                let mut termios: libc::termios = std::mem::zeroed();
                if libc::tcgetattr(fd, &mut termios) == 0 {
                    termios.c_iflag |= libc::IUTF8 as libc::tcflag_t;
                    let _ = libc::tcsetattr(fd, libc::TCSANOW, &termios);
                }
            }
        }

        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let tag = format!("{}-{}-{id}", std::process::id(), self.instance);
        let shell_option = shell.clone();
        let shell = Self::resolve_shell(shell.as_deref());
        let colorfgbg = if light_theme { "0;15" } else { "15;0" };
        let resolved_cwd = Self::resolve_cwd(cwd.as_deref());
        let profile_command: Option<Vec<String>> = command
            .map(|cmd| {
                cmd.into_iter()
                    .filter(|a| !a.contains('\0'))
                    .collect::<Vec<_>>()
            })
            .filter(|cmd| !cmd.is_empty());
        let extra_env = env
            .into_iter()
            .filter(|(k, v)| !k.is_empty() && !k.contains('=') && !v.contains('\0'))
            .collect::<Vec<_>>();
        let cmd = if android_guest_active() {
            if shell_option
                .as_deref()
                .map(str::trim)
                .is_some_and(|value| !value.is_empty())
            {
                set_android_guest_shell(Some(&shell));
            }
            let guest_argv = profile_command
                .clone()
                .unwrap_or_else(|| vec![shell.clone(), "-l".to_string()]);
            let (argv, env, host_cwd) = android_guest_launch_parts_env(
                Some(&resolved_cwd.to_string_lossy()),
                "darky-256color",
                colorfgbg,
                &shell,
                &guest_argv,
                &extra_env,
            )?;
            let mut builder = CommandBuilder::from_argv(argv);
            builder.env_clear();
            for (key, value) in env {
                builder.env(key, value);
            }
            builder.env("DARKY_PTY_TAG", &tag);
            builder.cwd(host_cwd);
            builder
        } else {
            let mut cmd = match &profile_command {
                Some(argv) => {
                    let mut builder = CommandBuilder::new(&argv[0]);
                    for arg in &argv[1..] {
                        builder.arg(arg);
                    }
                    builder
                }
                None => CommandBuilder::new(&shell),
            };
            cmd.env("TERM", "darky-256color");
            cmd.env("COLORTERM", "truecolor");
            cmd.env("TERM_PROGRAM", "darky");
            cmd.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
            cmd.env("COLORFGBG", colorfgbg);
            for (key, value) in &extra_env {
                cmd.env(key, value);
            }
            cmd.env("DARKY_PTY_TAG", &tag);
            cmd.cwd(&resolved_cwd);
            cmd
        };

        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|err| format!("could not start shell: {err}"))?;
        drop(pair.slave);

        let mut reader = match pair.master.try_clone_reader() {
            Ok(reader) => reader,
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("could not read from PTY: {err}"));
            }
        };
        let mut writer = match pair.master.take_writer() {
            Ok(writer) => writer,
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("could not write to PTY: {err}"));
            }
        };
        let pid = child.process_id();
        let child = Arc::new(Mutex::new(child));

        // Bounded queue (chunk count + byte budget): blocking protocol writes
        // wait for room, while UI-thread writes use try_send and report
        // backpressure instead of letting a paused PTY grow memory unbounded.
        let (writer_tx, writer_rx) =
            std::sync::mpsc::sync_channel::<Vec<u8>>(WRITER_QUEUE_CHUNKS);
        let budget = WriteBudget::new();
        let thread_budget = Arc::clone(&budget);
        let write_queue = WriteQueue {
            sender: writer_tx,
            budget,
        };
        if let Err(err) = thread::Builder::new()
            .name(format!("darky-pty-writer-{id}"))
            .spawn(move || {
                while let Ok(data) = writer_rx.recv() {
                    let outcome = writer.write_all(&data).and_then(|_| writer.flush());
                    thread_budget.release(data.len());
                    if outcome.is_err() {
                        break;
                    }
                }
                thread_budget.close();
            })
        {
            if let Ok(mut child) = child.lock() {
                let _ = child.kill();
                let _ = child.wait();
            }
            return Err(format!("could not start PTY writer: {err}"));
        }
        let reader_child = Arc::clone(&child);
        if let Err(err) = thread::Builder::new()
            .name(format!("darky-pty-{id}"))
            .spawn(move || {
                let mut buf = [0u8; 8192];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            on_event(PtyEvent::Data {
                                data: buf[..n].to_vec(),
                            });
                        }
                        Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                        Err(err) => {
                            #[cfg(unix)]
                            let is_pty_eof = err.raw_os_error() == Some(libc::EIO);
                            #[cfg(not(unix))]
                            let is_pty_eof = false;
                            if err.kind() != ErrorKind::UnexpectedEof && !is_pty_eof {
                                on_event(PtyEvent::Error {
                                    message: err.to_string(),
                                });
                            }
                            break;
                        }
                    }
                }
                // The PTY closes when the tracee shell exits, which can be
                // before proot itself has finished. Wait for the child we
                // spawned so the reported exit status is proot's real code,
                // bounded by a deadline so a stuck proot cannot keep this
                // reader thread alive forever.
                // Never hold the child mutex across a blocking wait: the UI
                // thread needs it to reap or signal the session in close_all()/
                // reap_session()/exit_code(). Poll try_wait() in a short lock
                // scope instead.
                let deadline = Instant::now() + READER_EXIT_DEADLINE;
                let code = loop {
                    match reader_child.lock() {
                        Ok(mut child) => match child.try_wait() {
                            Ok(Some(status)) => break Some(status.exit_code() as i32),
                            Ok(None) => {}
                            Err(_) => break None,
                        },
                        Err(_) => break None,
                    }
                    if Instant::now() >= deadline {
                        break None;
                    }
                    thread::sleep(Duration::from_millis(15));
                };
                on_event(PtyEvent::Exit { code });
            })
        {
            if let Ok(mut child) = child.lock() {
                let _ = child.kill();
                let _ = child.wait();
            }
            return Err(format!("could not start PTY reader: {err}"));
        }

        let mut sessions = self.sessions.lock().map_err(|_| "PTY lock poisoned")?;
        sessions.insert(
            id,
            PtySession {
                master: pair.master,
                writer: write_queue,
                child,
                pid,
                reaped: false,
                last_cwd: resolved_cwd,
                tag,
            },
        );
        Ok(id)
    }

    /// Current working directory of the shell process (Linux `/proc`, with a
    /// cached fallback for exited or non-Linux processes).
    pub fn cwd(&self, id: u32) -> Result<String, String> {
        let mut sessions = self.sessions.lock().map_err(|_| "PTY lock poisoned")?;
        let session = sessions.get_mut(&id).ok_or("unknown terminal session")?;
        if let Some(pid) = session.pid {
            if let Some(path) = read_session_cwd(pid) {
                session.last_cwd = path;
            }
        }
        Ok(session.last_cwd.to_string_lossy().into_owned())
    }

    /// Whether the PTY line discipline currently has IXON enabled (Ctrl+S
    /// pauses output, Ctrl+Q resumes it).
    #[cfg(unix)]
    pub fn flow_control_enabled(&self, id: u32) -> bool {
        let Ok(sessions) = self.sessions.lock() else {
            return false;
        };
        let Some(session) = sessions.get(&id) else {
            return false;
        };
        let Some(fd) = session.master.as_raw_fd() else {
            return false;
        };
        // SAFETY: `fd` is a live fd borrowed from `session.master` under the
        // sessions lock. Zeroed `termios` is a valid out-parameter for
        // `tcgetattr`; it is only read if the call succeeds.
        let mut termios: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(fd, &mut termios) } != 0 {
            return false;
        }
        (termios.c_iflag & libc::IXON) != 0
    }

    #[cfg(not(unix))]
    pub fn flow_control_enabled(&self, _id: u32) -> bool {
        false
    }

    /// Whether the PTY line discipline has `IUTF8` enabled.
    #[cfg(unix)]
    pub fn utf8_input_enabled(&self, id: u32) -> bool {
        let Ok(sessions) = self.sessions.lock() else {
            return false;
        };
        let Some(session) = sessions.get(&id) else {
            return false;
        };
        let Some(fd) = session.master.as_raw_fd() else {
            return false;
        };
        // SAFETY: `fd` is a live fd borrowed from `session.master` under the
        // sessions lock. Zeroed `termios` is a valid out-parameter for
        // `tcgetattr`; it is only read if the call succeeds.
        let mut termios: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(fd, &mut termios) } != 0 {
            return false;
        }
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            (termios.c_iflag & libc::IUTF8 as libc::tcflag_t) != 0
        }
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        {
            false
        }
    }

    pub fn write(&self, id: u32, data: &str) -> Result<(), String> {
        self.write_bytes(id, data.as_bytes())
    }

    /// Queue raw bytes (keyboard input, terminal replies, bracketed paste) for
    /// a dedicated writer thread, so a shell that stops reading never blocks
    /// the UI thread.
    pub fn write_bytes(&self, id: u32, data: &[u8]) -> Result<(), String> {
        let writer = {
            let sessions = self.sessions.lock().map_err(|_| "PTY lock poisoned")?;
            let session = sessions.get(&id).ok_or("unknown terminal session")?;
            session.writer.clone()
        };
        writer
            .try_write(data)
            .map_err(|err| format!("could not write to terminal: {err}"))
    }

    /// Blocking variant for background relays (ZModem protocol stream) that
    /// must not drop bytes when the writer queue is under backpressure.
    pub fn write_bytes_blocking(&self, id: u32, data: &[u8]) -> Result<(), String> {
        let writer = {
            let sessions = self.sessions.lock().map_err(|_| "PTY lock poisoned")?;
            let session = sessions.get(&id).ok_or("unknown terminal session")?;
            session.writer.clone()
        };
        writer
            .write_blocking(data)
            .map_err(|err| format!("could not write to terminal: {err}"))
    }

    pub fn resize(
        &self,
        id: u32,
        cols: u16,
        rows: u16,
        pixel_width: u16,
        pixel_height: u16,
    ) -> Result<(), String> {
        let sessions = self.sessions.lock().map_err(|_| "PTY lock poisoned")?;
        let session = sessions.get(&id).ok_or("unknown terminal session")?;
        session
            .master
            .resize(PtySize {
                rows: rows.max(2),
                cols: cols.max(2),
                pixel_width,
                pixel_height,
            })
            .map_err(|err| format!("could not resize terminal: {err}"))
    }

    /// Close a session without stalling the UI: drop the PTY master and send
    /// SIGHUP immediately, then reap and escalate to SIGKILL on a background
    /// thread if the shell or any descendant job does not exit.
    pub fn close(&self, id: u32) -> Result<(), String> {
        let session = {
            let mut sessions = self.sessions.lock().map_err(|_| "PTY lock poisoned")?;
            sessions.remove(&id)
        };
        if let Some(session) = session {
            let PtySession {
                master,
                writer,
                child,
                pid,
                reaped,
                tag,
                ..
            } = session;
            #[cfg(unix)]
            let foreground_pgid = foreground_pgrp(master.as_raw_fd());
            #[cfg(not(unix))]
            let foreground_pgid = None;
            // Close our ends first so the child sees EOF/HUP immediately, and
            // wake any writers waiting on the byte budget.
            writer.close();
            drop(writer);
            drop(master);
            // Signal the direct child synchronously so tab closure feels
            // instant; /proc descendant discovery runs on the reaper thread.
            if !reaped {
                if let Some(pid) = pid {
                    signal_pid_and_group(pid, libc_sighup());
                }
            }
            let _ = thread::Builder::new()
                .name("darky-pty-reap".into())
                .spawn(move || {
                    let targets = collect_close_targets(pid, &tag, foreground_pgid);
                    send_close_signal(&targets, libc_sighup());
                    reap_session(child, pid, reaped, targets, Duration::from_millis(500))
                });
        }
        Ok(())
    }

    /// Exit status of the child, if it has already finished.
    pub fn exit_code(&self, id: u32) -> Option<i32> {
        let mut sessions = self.sessions.lock().ok()?;
        let session = sessions.get_mut(&id)?;
        let status = session
            .child
            .lock()
            .ok()
            .and_then(|mut child| child.try_wait().ok().flatten());
        if status.is_some() {
            session.reaped = true;
            session.pid = None;
        }
        status.map(|s| s.exit_code() as i32)
    }

    pub fn close_all(&self) {
        let drained: Vec<PtySession> = match self.sessions.lock() {
            Ok(mut sessions) => sessions.drain().map(|(_, session)| session).collect(),
            Err(_) => Vec::new(),
        };
        let mut live_children = Vec::with_capacity(drained.len());
        for session in drained {
            #[cfg(unix)]
            let foreground_pgid = foreground_pgrp(session.master.as_raw_fd());
            #[cfg(not(unix))]
            let foreground_pgid = None;
            let targets = collect_close_targets(session.pid, &session.tag, foreground_pgid);
            session.writer.close();
            drop(session.writer);
            drop(session.master);
            if session.reaped {
                send_close_signal(&targets, libc_sigkill());
                continue;
            }
            send_close_signal(&targets, libc_sighup());
            live_children.push((session.child, session.pid, session.reaped, targets));
        }
        let deadline = Instant::now() + Duration::from_millis(500);
        while !live_children.is_empty() && Instant::now() < deadline {
            live_children.retain(|(child, pid, _, targets)| {
                let child_alive = match child.lock() {
                    Ok(mut child) => matches!(child.try_wait(), Ok(None)),
                    Err(_) => false,
                };
                child_alive || close_targets_any_alive(targets, *pid)
            });
            if !live_children.is_empty() {
                thread::sleep(Duration::from_millis(15));
            }
        }
        for (child_handle, pid, reaped, targets) in live_children {
            // `portable_pty`'s kill() sends SIGHUP and then sleeps for up to
            // 200 ms before escalating, so use SIGKILL directly here to keep
            // the shared deadline for every session. Signal by pid before
            // acquiring the child mutex to reap it.
            send_close_signal(&targets, libc_sigkill());
            if !reaped {
                if let Some(pid) = pid {
                    if pid > 1 && pid <= i32::MAX as u32 {
                        signal_pid_and_group(pid, libc_sigkill());
                    }
                }
            }
            let kill_deadline = Instant::now() + Duration::from_millis(250);
            loop {
                let done = match child_handle.lock() {
                    Ok(mut child) => match child.try_wait() {
                        Ok(Some(_)) => true,
                        Ok(None) => false,
                        Err(_) => true,
                    },
                    Err(_) => true,
                };
                if done || Instant::now() >= kill_deadline {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            #[cfg(not(unix))]
            if let Ok(mut child) = child_handle.lock() {
                let _ = child.kill();
            }
            #[cfg(unix)]
            if pid.is_none() {
                if let Ok(mut child) = child_handle.lock() {
                    let _ = child.kill();
                }
            }
        }
    }
}


impl Drop for PtyManager {
    fn drop(&mut self) {
        self.close_all();
    }
}


pub use android_guest::{GUEST_ROOT, GUEST_HOME, GUEST_STORAGE, GUEST_PREFIX, GUEST_RUN, GUEST_CACHE, set_android_storage_access, android_storage_access, set_android_display_enabled, android_display_enabled, set_android_xwayland_enabled, android_xwayland_enabled, android_guest_active, android_guest_host_prefix, android_guest_host_home, android_guest_host_apps, android_guest_host_cache, android_guest_host_tmp, android_guest_host_rootfs, android_guest_default_cwd, host_to_guest, guest_to_host, android_guest_shell, cwd_exists, set_android_guest_shell, normalize_timezone_id, android_guest_env, android_guest_bind_args, android_guest_launch_parts, android_guest_launch_parts_env, spawn_android_guest_command, spawn_android_guest_command_grouped, spawn_android_guest_background, terminate_android_guest_background, run_android_guest};

mod android_guest;
mod reap;

#[cfg(all(test, unix))]
mod tests;
