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

/// Standard ZModem cancellation sequence (5x CAN, 5x BS, CR).
pub const CANCEL_SEQUENCE: &[u8] = b"\x18\x18\x18\x18\x18\x08\x08\x08\x08\x08\r";

/// A ZRQINIT/ZRINIT frame is 8 marker bytes plus 12 bytes of hex headers.
const HEADER_FRAME_LEN: usize = 20;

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

/// Hardened lrzsz flags. `rz` uses restricted mode (`-R`) and never `-y`, so
/// an existing file is not silently overwritten; `sz` terminates options with
/// `--` before the file path.
fn tool_flags(download: bool) -> &'static [&'static str] {
    if download {
        &["-q", "-R", "-b"]
    } else {
        &["-q", "-b", "--"]
    }
}

#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
fn guest_argv(download: bool, guest_file: Option<&str>) -> Vec<String> {
    let mut argv = vec![if download {
        "/usr/bin/rz".to_string()
    } else {
        "/usr/bin/sz".to_string()
    }];
    argv.extend(tool_flags(download).iter().map(|arg| (*arg).to_string()));
    if !download {
        argv.push(guest_file.unwrap_or("/tmp/darky-upload").to_string());
    }
    argv
}

fn spawn_tool(
    download: bool,
    host_file: &Path,
    guest_cwd: Option<&str>,
    guest_file: Option<&str>,
) -> Result<Command, String> {
    let _ = (guest_cwd, guest_file);
    #[cfg(target_os = "android")]
    if darky_core::pty::android_guest_active() {
        let guest_argv = guest_argv(download, guest_file);
        return guest_command(&guest_argv, guest_cwd, host_file);
    }
    if download {
        let mut cmd = Command::new("rz");
        cmd.args(tool_flags(true)).current_dir(host_file);
        Ok(cmd)
    } else {
        let mut cmd = Command::new("sz");
        cmd.args(tool_flags(false)).arg(host_file);
        Ok(cmd)
    }
}

/// Strip repeated ZModem initiation headers while a confirmation modal or the
/// Android file picker is pending so they never leak into terminal output.
/// Incomplete marker/frame prefixes are held in `tail` for the next chunk.
pub fn strip_pending_headers(
    tail: &mut Vec<u8>,
    incoming: &[u8],
    kind: ZmodemKind,
) -> Vec<u8> {
    let marker = match kind {
        ZmodemKind::Download => DOWNLOAD_MARKER,
        ZmodemKind::Upload => UPLOAD_MARKER,
    };
    let mut combined = std::mem::take(tail);
    combined.extend_from_slice(incoming);
    let mut visible = Vec::with_capacity(combined.len());
    let mut i = 0;
    while i < combined.len() {
        let rest = &combined[i..];
        if rest.starts_with(marker) {
            if rest.len() < HEADER_FRAME_LEN {
                tail.extend_from_slice(rest);
                break;
            }
            i += HEADER_FRAME_LEN;
            continue;
        }
        if rest.len() < marker.len() && marker.starts_with(rest) {
            tail.extend_from_slice(rest);
            break;
        }
        visible.push(combined[i]);
        i += 1;
    }
    visible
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

    #[test]
    fn spawn_flags_disable_overwrite_and_terminate_options() {
        assert_eq!(tool_flags(true), &["-q", "-R", "-b"]);
        assert!(!tool_flags(true).contains(&"-y"));
        assert_eq!(tool_flags(false), &["-q", "-b", "--"]);
        assert_eq!(
            guest_argv(true, None),
            vec!["/usr/bin/rz", "-q", "-R", "-b"]
        );
        assert_eq!(
            guest_argv(false, Some("-weird name")),
            vec!["/usr/bin/sz", "-q", "-b", "--", "-weird name"]
        );
    }

    #[test]
    fn pending_headers_are_stripped_and_split_frames_are_held() {
        let upload_frame = b"**\x18B0100000023be50\r\n";
        let mut tail = Vec::new();
        let mut visible = strip_pending_headers(&mut tail, upload_frame, ZmodemKind::Upload);
        assert!(visible.is_empty());
        visible.extend_from_slice(&strip_pending_headers(
            &mut tail,
            upload_frame,
            ZmodemKind::Upload,
        ));
        assert!(visible.is_empty());
        visible.extend_from_slice(&strip_pending_headers(
            &mut tail,
            b"ok\r\n",
            ZmodemKind::Upload,
        ));
        assert_eq!(visible.as_slice(), b"ok\r\n");

        let mut tail = Vec::new();
        let visible = strip_pending_headers(&mut tail, b"before **\x18", ZmodemKind::Download);
        assert_eq!(visible.as_slice(), b"before ");
        assert_eq!(tail.as_slice(), b"**\x18");
        let second = format!("B00{}visible", "0".repeat(14));
        let visible = strip_pending_headers(&mut tail, second.as_bytes(), ZmodemKind::Download);
        assert_eq!(visible.as_slice(), b"visible");
        assert!(tail.is_empty());
    }

    #[test]
    fn cancel_sequence_is_standard_five_can_five_bs_cr() {
        assert_eq!(
            CANCEL_SEQUENCE,
            b"\x18\x18\x18\x18\x18\x08\x08\x08\x08\x08\r"
        );
    }
}
