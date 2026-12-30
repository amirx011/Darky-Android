use super::*;

/// Signal one process and its process group.
#[cfg(unix)]
pub(super) fn signal_pid_and_group(pid: u32, signal: i32) {
    if pid > 1 && pid <= i32::MAX as u32 {
        let pid = pid as i32;
        let own_pid = std::process::id() as i32;
        // SAFETY: `getpgrp()` takes no pointers and always has a defined
        // process-group result; the guards below exclude pid 1/self/own group
        // and the pid fits in i32. `kill` is passed only validated process ids
        // or negated process-group ids, and errors are ignored intentionally.
        let own_pgrp = unsafe { libc::getpgrp() };
        // SAFETY: see above; no memory is accessed through these calls.
        unsafe {
            if pid != own_pid && pid != own_pgrp {
                libc::kill(-pid, signal);
            }
            if pid != own_pid {
                libc::kill(pid, signal);
            }
        }
    }
}

#[cfg(not(unix))]
pub(super) fn signal_pid_and_group(_pid: u32, _signal: i32) {}

#[cfg(unix)]
pub(super) fn libc_sighup() -> i32 {
    libc::SIGHUP
}

#[cfg(unix)]
pub(super) fn libc_sigterm() -> i32 {
    libc::SIGTERM
}

#[cfg(unix)]
pub(super) fn libc_sigkill() -> i32 {
    libc::SIGKILL
}

#[cfg(not(unix))]
pub(super) fn libc_sighup() -> i32 {
    1
}

#[cfg(not(unix))]
pub(super) fn libc_sigterm() -> i32 {
    15
}

#[cfg(not(unix))]
pub(super) fn libc_sigkill() -> i32 {
    9
}

/// Process ids and process groups that belong to a PTY session at close time.
#[derive(Debug, Default)]
pub(super) struct CloseTargets {
    pub(super) pids: Vec<u32>,
    pub(super) pgids: Vec<i32>,
}

impl CloseTargets {
    fn add_pid(&mut self, pid: u32) {
        if pid > 1 && !self.pids.contains(&pid) {
            self.pids.push(pid);
        }
    }

    fn add_pgid(&mut self, pgid: i32) {
        if pgid > 1 && !self.pgids.contains(&pgid) {
            self.pgids.push(pgid);
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn process_group_id(pid: u32) -> Option<i32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Field 5 (pgrp) follows `pid (comm) state ppid`; `comm` may contain
    // spaces or parentheses, so parse after the final ')'.
    let tail = stat.rsplit_once(')')?.1;
    let mut fields = tail.split_whitespace();
    let _state = fields.next()?;
    let _ppid = fields.next()?;
    fields.next()?.parse::<i32>().ok()
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(super) fn process_group_id(_pid: u32) -> Option<i32> {
    None
}

/// Query the foreground process group of a PTY master fd (fast ioctl).
#[cfg(unix)]
pub(super) fn foreground_pgrp(fd: Option<std::os::fd::RawFd>) -> Option<i32> {
    let fd = fd?;
    // SAFETY: `fd` is borrowed from the live PTY master for this call;
    // `tcgetpgrp` only queries the foreground process group and reads no
    // memory through the fd.
    let foreground = unsafe { libc::tcgetpgrp(fd) };
    (foreground > 1).then_some(foreground)
}

#[cfg(not(unix))]
pub(super) fn foreground_pgrp(_fd: Option<i32>) -> Option<i32> {
    None
}

/// Snapshot every process and process group controlled by a PTY session
/// before the shell can exit and orphan foreground/background jobs.
pub(super) fn collect_close_targets(
    pid: Option<u32>,
    tag: &str,
    foreground_pgid: Option<i32>,
) -> CloseTargets {
    let mut targets = CloseTargets::default();
    let own_pgrp = {
        #[cfg(unix)]
        {
            // SAFETY: `getpgrp()` takes no pointers and cannot violate memory
            // safety; the returned process-group id is only compared/stored.
            unsafe { libc::getpgrp() }
        }
        #[cfg(not(unix))]
        {
            0
        }
    };
    if let Some(foreground) = foreground_pgid {
        if foreground > 1 && foreground != own_pgrp {
            targets.add_pgid(foreground);
        }
    }
    let Some(pid) = pid else {
        return targets;
    };
    let own_pid = std::process::id();
    if pid <= 1 || pid == own_pid {
        return targets;
    }
    targets.add_pid(pid);
    for tagged in tagged_process_pids(tag) {
        if tagged != own_pid {
            targets.add_pid(tagged);
            if let Some(pgid) = process_group_id(tagged) {
                if pgid != own_pgrp {
                    targets.add_pgid(pgid);
                }
            }
        }
    }
    if let Some(pgid) = process_group_id(pid) {
        if pgid != own_pgrp {
            targets.add_pgid(pgid);
        }
    } else if (pid as i32) != own_pgrp {
        targets.add_pgid(pid as i32);
    }
    let mut stack = vec![pid];
    let mut seen = 0usize;
    while let Some(current) = stack.pop() {
        if seen > 512 {
            break;
        }
        seen += 1;
        for child in direct_child_pids(current) {
            if child <= 1 || child == own_pid {
                continue;
            }
            targets.add_pid(child);
            if let Some(pgid) = process_group_id(child) {
                if pgid != own_pgrp {
                    targets.add_pgid(pgid);
                }
            }
            if (child as i32) != own_pgrp {
                targets.add_pgid(child as i32);
            }
            stack.push(child);
        }
    }
    targets
}

pub(super) fn send_close_signal(targets: &CloseTargets, signal: i32) {
    #[cfg(unix)]
    {
        // SAFETY: `getpgrp()` takes no pointers and has no memory-safety
        // preconditions; the result excludes signaling our own process group.
        let own_pgrp = unsafe { libc::getpgrp() };
        for &pgid in &targets.pgids {
            if pgid > 1 && pgid != own_pgrp {
                // SAFETY: pgid > 1 and not our own group; `kill` reads no
                // memory and its error result is deliberately ignored.
                unsafe {
                    libc::kill(-pgid, signal);
                }
            }
        }
        for &pid in &targets.pids {
            if pid > 1 && pid <= i32::MAX as u32 {
                // SAFETY: pid was range-checked to fit in i32 and excludes
                // pid 1; `kill` reads no memory and errors are ignored.
                unsafe {
                    libc::kill(pid as i32, signal);
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (targets, signal);
    }
}

pub(super) fn close_targets_any_alive(targets: &CloseTargets, direct_pid: Option<u32>) -> bool {
    #[cfg(unix)]
    {
        for &pid in &targets.pids {
            if Some(pid) == direct_pid {
                continue;
            }
            if pid > 1 && pid <= i32::MAX as u32 {
                // SAFETY: pid is range-checked to fit in i32 and excludes
                // pid 1; signal 0 only probes liveness and reads no memory.
                if unsafe { libc::kill(pid as i32, 0) } == 0 {
                    return true;
                }
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EPERM) {
                    return true;
                }
            }
        }
        false
    }
    #[cfg(not(unix))]
    {
        let _ = (targets, direct_pid);
        false
    }
}

/// Ask the shell and every descendant job to hang up, wait briefly for a
/// clean exit, then escalate to SIGKILL if anything remains.
pub(super) fn reap_session(
    child: Arc<Mutex<Box<dyn Child + Send + Sync>>>,
    direct_pid: Option<u32>,
    already_reaped: bool,
    targets: CloseTargets,
    grace: Duration,
) {
    let deadline = Instant::now() + grace;
    let mut direct_done = already_reaped;
    loop {
        if !direct_done {
            direct_done = match child.lock() {
                Ok(mut child) => match child.try_wait() {
                    Ok(Some(_)) => true,
                    Ok(None) => false,
                    Err(_) => true,
                },
                Err(_) => true,
            };
        }
        if direct_done && !close_targets_any_alive(&targets, direct_pid) {
            return;
        }
        if Instant::now() >= deadline {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    send_close_signal(&targets, libc_sigkill());
    if let Some(pid) = direct_pid {
        signal_pid_and_group(pid, libc_sigkill());
    }
    let kill_deadline = Instant::now() + Duration::from_millis(500);
    loop {
        let done = match child.lock() {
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
    if let Ok(mut child) = child.lock() {
        let _ = child.kill();
    }
    #[cfg(unix)]
    if direct_pid.is_none() {
        if let Ok(mut child) = child.lock() {
            let _ = child.kill();
        }
    }
}
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn read_process_cwd(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(super) fn read_process_cwd(_pid: u32) -> Option<PathBuf> {
    None
}

/// Find processes that inherited this PTY session's marker environment
/// variable. This catches detached `setsid` jobs that were reparented away
/// from the shell and therefore no longer appear in its `/proc` descendant
/// tree or process group.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn tagged_process_pids(tag: &str) -> Vec<u32> {
    let needle = format!("DARKY_PTY_TAG={tag}");
    let needle = needle.as_bytes();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut pids = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(environ) = std::fs::read(entry.path().join("environ")) else {
            continue;
        };
        if environ.split(|byte| *byte == 0).any(|item| item == needle) {
            pids.push(pid);
        }
    }
    pids
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(super) fn tagged_process_pids(_tag: &str) -> Vec<u32> {
    Vec::new()
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn direct_child_pids(pid: u32) -> Vec<u32> {
    let Ok(raw) = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")) else {
        return Vec::new();
    };
    raw.split_whitespace()
        .filter_map(|value| value.parse::<u32>().ok())
        .collect()
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn read_process_tree_cwd(pid: u32) -> Option<PathBuf> {
    // The proot process itself stays in Darky's host directory; its tracee
    // child is the actual login/shell process.
    let children = direct_child_pids(pid);
    for child in children {
        if let Some(path) = read_process_cwd(child) {
            return Some(path);
        }
    }
    let mut stack = vec![pid];
    let mut seen = 0usize;
    while let Some(current) = stack.pop() {
        if seen > 256 {
            break;
        }
        seen += 1;
        for child in direct_child_pids(current) {
            if let Some(path) = read_process_cwd(child) {
                return Some(path);
            }
            stack.push(child);
        }
    }
    read_process_cwd(pid)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn read_session_cwd(pid: u32) -> Option<PathBuf> {
    if android_guest_active() {
        let host = read_process_tree_cwd(pid)?;
        Some(PathBuf::from(host_to_guest(&host)))
    } else {
        read_process_cwd(pid)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(super) fn read_session_cwd(_pid: u32) -> Option<PathBuf> {
    None
}
