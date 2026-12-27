//! ZModem auto-detection and host-side bridge.
//!
//! Guest `sz` starts a download with a ZRQINIT header (`**\x18B00`); guest
//! `rz` starts an upload with a ZRINIT header (`**\x18B01`). When either header
//! shows up in PTY output we spawn the opposite host/guest lrzsz tool and
//! relay the protocol stream between its stdio and the PTY.

use darky_core::pty::PtyManager;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

pub const DOWNLOAD_MARKER: &[u8] = b"**\x18B00";
pub const UPLOAD_MARKER: &[u8] = b"**\x18B01";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZmodemKind {
    Download,
    Upload,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZmodemMatch {
    pub kind: ZmodemKind,
    /// Offset of the leading `*` in the scanned buffer.
    pub start: usize,
}

fn find_marker(data: &[u8], marker: &[u8]) -> Option<usize> {
    data.windows(marker.len())
        .position(|window| window == marker)
}

/// Scan a PTY chunk for a ZModem initiation header. If both appear, the one
/// that starts first wins.
pub fn detect(data: &[u8]) -> Option<ZmodemMatch> {
    let download = find_marker(data, DOWNLOAD_MARKER);
    let upload = find_marker(data, UPLOAD_MARKER);
    match (download, upload) {
        (Some(d), Some(u)) if u < d => Some(ZmodemMatch {
            kind: ZmodemKind::Upload,
            start: u,
        }),
        (Some(d), _) => Some(ZmodemMatch {
            kind: ZmodemKind::Download,
            start: d,
        }),
        (None, Some(u)) => Some(ZmodemMatch {
            kind: ZmodemKind::Upload,
            start: u,
        }),
        (None, None) => None,
    }
}

/// Length of a suffix that could be the beginning of a ZModem marker split
/// across two PTY reads. Those bytes are held back until the next chunk.
pub fn marker_hold_back(data: &[u8]) -> usize {
    let max = DOWNLOAD_MARKER.len().min(UPLOAD_MARKER.len()) - 1;
    let limit = data.len().min(max);
    for len in (1..=limit).rev() {
        let suffix = &data[data.len() - len..];
        if DOWNLOAD_MARKER.starts_with(suffix) || UPLOAD_MARKER.starts_with(suffix) {
            return len;
        }
    }
    0
}

pub struct ZmodemBridge {
    pub tab_id: usize,
    pub kind: ZmodemKind,
    pub detail: String,
    stdin: Option<ChildStdin>,
    child: Child,
    done: Arc<AtomicBool>,
}

#[cfg(target_os = "android")]
fn guest_command(
    guest_argv: &[String],
    cwd_guest: Option<&str>,
    host_cwd: &Path,
) -> Result<Command, String> {
    let shell = PtyManager::resolve_shell(None);
    let (argv, env, cwd) = darky_core::pty::android_guest_launch_parts_env(
        cwd_guest,
        "xterm-256color",
        "15;0",
        &shell,
        guest_argv,
        &[],
    )?;
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]).current_dir(cwd).env_clear();
    for (key, value) in env {
        cmd.env(key, value);
    }
    let _ = host_cwd;
    Ok(cmd)
}

fn spawn_tool(
    download: bool,
    host_file: &Path,
    guest_cwd: Option<&str>,
    _guest_file: Option<&str>,
) -> Result<Command, String> {
    let _ = guest_cwd;
    #[cfg(target_os = "android")]
    if darky_core::pty::android_guest_active() {
        let guest_argv: Vec<String> = if download {
            vec![
                "/usr/bin/rz".to_string(),
                "-q".to_string(),
                "-y".to_string(),
                "-b".to_string(),
            ]
        } else {
            vec![
                "/usr/bin/sz".to_string(),
                "-q".to_string(),
                "-b".to_string(),
                _guest_file
                    .unwrap_or("/tmp/darky-upload")
                    .to_string(),
            ]
        };
        return guest_command(&guest_argv, guest_cwd, host_file);
    }
    if download {
        let mut cmd = Command::new("rz");
        cmd.arg("-q").arg("-y").arg("-b").current_dir(host_file);
        Ok(cmd)
    } else {
        let mut cmd = Command::new("sz");
        cmd.arg("-q").arg("-b").arg(host_file);
        Ok(cmd)
    }
}

impl ZmodemBridge {
    fn spawn(
        download: bool,
        tab_id: usize,
        pty_id: u32,
        pty: Arc<PtyManager>,
        host_path: &Path,
        guest_cwd: Option<&str>,
        guest_file: Option<&str>,
        detail: String,
    ) -> Result<Self, String> {
        let mut cmd = spawn_tool(download, host_path, guest_cwd, guest_file)?;
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd
            .spawn()
            .map_err(|err| format!("could not start ZModem bridge: {err}"))?;
        let stdin = child.stdin.take();
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| "ZModem bridge did not expose stdout".to_string())?;
        let done = Arc::new(AtomicBool::new(false));
        let done_thread = Arc::clone(&done);
        thread::Builder::new()
            .name("darky-zmodem".into())
            .spawn(move || {
                let mut buf = [0u8; 8192];
                loop {
                    match stdout.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            if pty.write_bytes_blocking(pty_id, &buf[..n]).is_err() {
                                break;
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                done_thread.store(true, Ordering::SeqCst);
                crate::wake_event_loop();
            })
            .map_err(|err| {
                let _ = child.kill();
                format!("could not start ZModem relay thread: {err}")
            })?;
        Ok(Self {
            tab_id,
            kind: if download {
                ZmodemKind::Download
            } else {
                ZmodemKind::Upload
            },
            detail,
            stdin,
            child,
            done,
        })
    }

    /// Receive a file from the guest into `host_dir` (guest `/sdcard/Download`).
    pub fn spawn_download(
        tab_id: usize,
        pty_id: u32,
        pty: Arc<PtyManager>,
        host_dir: &Path,
        guest_cwd: Option<&str>,
    ) -> Result<Self, String> {
        let detail = guest_cwd
            .map(str::to_string)
            .unwrap_or_else(|| host_dir.display().to_string());
        Self::spawn(
            true,
            tab_id,
            pty_id,
            pty,
            host_dir,
            guest_cwd,
            None,
            detail,
        )
    }

    /// Send `host_file` to the guest receiver. `guest_file` is the path the
    /// guest sees when running under the Android proot.
    pub fn spawn_upload(
        tab_id: usize,
        pty_id: u32,
        pty: Arc<PtyManager>,
        host_file: &Path,
        guest_file: Option<&str>,
    ) -> Result<Self, String> {
        let detail = guest_file
            .map(str::to_string)
            .unwrap_or_else(|| host_file.display().to_string());
        Self::spawn(
            false,
            tab_id,
            pty_id,
            pty,
            host_file,
            None,
            guest_file,
            detail,
        )
    }

    pub fn send(&mut self, data: &[u8]) -> bool {
        let Some(stdin) = self.stdin.as_mut() else {
            return false;
        };
        if stdin.write_all(data).and_then(|_| stdin.flush()).is_err() {
            self.done.store(true, Ordering::SeqCst);
            return false;
        }
        true
    }

    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }

    pub fn finish(mut self) -> Option<std::process::ExitStatus> {
        self.stdin.take();
        // The relay reader sees stdout EOF as the tool exits; give the child
        // a short grace period so its real exit status can be observed.
        let deadline =
            std::time::Instant::now() + std::time::Duration::from_millis(100);
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) if std::time::Instant::now() < deadline => {
                    thread::sleep(std::time::Duration::from_millis(10));
                }
                _ => break,
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_download_and_upload_headers() {
        assert_eq!(
            detect(b"prefix **\x18B00000000000000 rest"),
            Some(ZmodemMatch {
                kind: ZmodemKind::Download,
                start: 7
            })
        );
        assert_eq!(
            detect(b"rz waiting to receive.**\x18B0100000023be50\r\n"),
            Some(ZmodemMatch {
                kind: ZmodemKind::Upload,
                start: 22
            })
        );
        assert!(detect(b"ordinary output **\x18B02").is_none());
        assert!(detect(&[0u8; 64]).is_none());
    }

    #[test]
    fn holds_back_split_marker_prefixes_only() {
        assert_eq!(marker_hold_back(b"hello"), 0);
        assert_eq!(marker_hold_back(b"hello**"), 2);
        assert_eq!(marker_hold_back(b"hello**\x18"), 3);
        assert_eq!(marker_hold_back(b"hello**\x18B0"), 5);
        assert_eq!(marker_hold_back(b"hello**\x18B1"), 0);
        // A complete marker is detected instead of held back.
        assert!(detect(b"**\x18B00").is_some());
    }

    #[test]
    fn held_back_prefix_reassembles_with_next_chunk() {
        let first = b"download **\x18";
        let hold = marker_hold_back(first);
        assert_eq!(hold, 3);
        let mut combined = first[first.len() - hold..].to_vec();
        combined.extend_from_slice(b"B00rest of header");
        assert_eq!(
            detect(&combined),
            Some(ZmodemMatch {
                kind: ZmodemKind::Download,
                start: 0
            })
        );
        let mut upload = b"upload ".to_vec();
        upload.extend_from_slice(UPLOAD_MARKER);
        assert_eq!(
            detect(&upload),
            Some(ZmodemMatch {
                kind: ZmodemKind::Upload,
                start: 7
            })
        );
    }
}
