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

/// Result of filtering one PTY output chunk for ZModem initiation.
pub(crate) enum ChunkAction {
    /// Bytes that may be rendered in the terminal.
    Pass(Vec<u8>),
    /// A transfer header was found and must wait for explicit confirmation.
    Pending {
        kind: ZmodemKind,
        prefix: Vec<u8>,
        protocol: Vec<u8>,
    },
}

/// Scan one PTY chunk while holding split marker prefixes in `tail`.
///
/// While `strip` is set (confirmation modal or file picker open) repeated
/// initiation headers are stripped and never reach the renderer. When
/// `blocked` is set (another tab or modal owns ZModem) bytes pass through
/// unchanged. Finding a header only returns [`ChunkAction::Pending`]; callers
/// must queue it for user confirmation and never spawn `rz`/`sz` directly.
pub(crate) fn scan_chunk(
    tail: &mut Vec<u8>,
    incoming: &[u8],
    strip: Option<ZmodemKind>,
    blocked: bool,
) -> ChunkAction {
    if let Some(kind) = strip {
        return ChunkAction::Pass(strip_pending_headers(tail, incoming, kind));
    }
    if blocked {
        return ChunkAction::Pass(incoming.to_vec());
    }
    let mut combined = std::mem::take(tail);
    combined.extend_from_slice(incoming);
    if let Some(found) = detect(&combined) {
        let prefix = combined[..found.start].to_vec();
        let protocol = combined[found.start..].to_vec();
        return ChunkAction::Pending {
            kind: found.kind,
            prefix,
            protocol,
        };
    }
    let hold = marker_hold_back(&combined);
    let split = combined.len().saturating_sub(hold);
    *tail = combined[split..].to_vec();
    combined.truncate(split);
    ChunkAction::Pass(combined)
}

pub struct ZmodemBridge {
    pub tab_id: usize,
    pub pty_id: u32,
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

fn strip_pending_markers(tail: &mut Vec<u8>, incoming: &[u8], markers: &[&[u8]]) -> Vec<u8> {
    let mut combined = std::mem::take(tail);
    combined.extend_from_slice(incoming);
    let mut visible = Vec::with_capacity(combined.len());
    let mut i = 0;
    while i < combined.len() {
        let rest = &combined[i..];
        if let Some(marker) = markers.iter().find(|marker| rest.starts_with(marker)) {
            if rest.len() < HEADER_FRAME_LEN {
                tail.extend_from_slice(rest);
                break;
            }
            let _ = marker;
            i += HEADER_FRAME_LEN;
            continue;
        }
        let marker_prefix = markers
            .iter()
            .any(|marker| rest.len() < marker.len() && marker.starts_with(rest));
        if marker_prefix {
            tail.extend_from_slice(rest);
            break;
        }
        visible.push(combined[i]);
        i += 1;
    }
    visible
}

/// Strip repeated ZModem initiation headers while a confirmation modal or the
/// Android file picker is pending so they never leak into terminal output.
/// Incomplete marker/frame prefixes are held in `tail` for the next chunk.
pub fn strip_pending_headers(tail: &mut Vec<u8>, incoming: &[u8], kind: ZmodemKind) -> Vec<u8> {
    let marker = match kind {
        ZmodemKind::Download => DOWNLOAD_MARKER,
        ZmodemKind::Upload => UPLOAD_MARKER,
    };
    strip_pending_markers(tail, incoming, &[marker])
}

/// Strip queued ZModem initiation headers of either direction during the
/// short post-cancel/post-failure grace window. Any split marker or frame
/// prefix stays in `tail` for the next chunk.
pub(crate) fn strip_any_pending_headers(tail: &mut Vec<u8>, incoming: &[u8]) -> Vec<u8> {
    strip_pending_markers(tail, incoming, &[DOWNLOAD_MARKER, UPLOAD_MARKER])
}

impl ZmodemBridge {
    #[allow(clippy::too_many_arguments)]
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
            pty_id,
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
        Self::spawn(true, tab_id, pty_id, pty, host_dir, guest_cwd, None, detail)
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
            false, tab_id, pty_id, pty, host_file, None, guest_file, detail,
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

    #[cfg(test)]
    pub(crate) fn test_stub(tab_id: usize, pty_id: u32, exit_code: i32) -> Self {
        let child = Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("exit {exit_code}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn test bridge");
        Self {
            tab_id,
            pty_id,
            kind: ZmodemKind::Upload,
            detail: "test".to_string(),
            stdin: None,
            child,
            done: Arc::new(AtomicBool::new(true)),
        }
    }

    pub fn finish(mut self) -> Option<std::process::ExitStatus> {
        self.stdin.take();
        // The relay reader sees stdout EOF as the tool exits; give the child
        // a short grace period so its real exit status can be observed.
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(100);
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
    fn spawn_tool_uses_restricted_download_and_terminated_upload_argv() {
        let host = Path::new("/tmp");
        let download = spawn_tool(true, host, None, None).unwrap();
        assert_eq!(download.get_program(), "rz");
        let args: Vec<_> = download
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args.iter().any(|arg| arg == "-R"), "args: {args:?}");
        assert!(!args.iter().any(|arg| arg == "-y"), "args: {args:?}");
        assert_eq!(download.get_current_dir(), Some(host));

        let upload_file = "/tmp/-dangerous; rm -rf /";
        let upload = spawn_tool(false, Path::new(upload_file), None, Some(upload_file)).unwrap();
        assert_eq!(upload.get_program(), "sz");
        let args: Vec<_> = upload
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let dashdash = args
            .iter()
            .position(|arg| arg == "--")
            .expect("upload options must be terminated");
        let path_pos = args
            .iter()
            .position(|arg| arg == upload_file)
            .expect("upload path present");
        assert!(dashdash < path_pos, "args: {args:?}");
        assert!(!args.iter().any(|arg| arg == "-y"));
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
    #[test]
    fn strips_either_pending_header_across_split_chunks() {
        let mut tail = Vec::new();
        let mut chunk = b"before ".to_vec();
        // Split an upload header across two reads.
        chunk.extend_from_slice(&UPLOAD_MARKER[..5]);
        let mut visible = strip_any_pending_headers(&mut tail, &chunk);
        assert_eq!(visible, b"before ");
        let mut second = UPLOAD_MARKER[5..].to_vec();
        second.extend_from_slice(&[b'0'; 14]);
        second.extend_from_slice(b"middle ");
        second.extend_from_slice(DOWNLOAD_MARKER);
        second.extend_from_slice(&[b'0'; 14]);
        second.extend_from_slice(b"after");
        visible.extend_from_slice(&strip_any_pending_headers(&mut tail, &second));
        let text = String::from_utf8_lossy(&visible);
        assert!(!text.contains("**\x18"), "markers survived: {text:?}");
        assert!(text.contains("before "));
        assert!(text.contains("middle "));
        assert!(text.contains("after"));
        assert!(tail.is_empty());
    }
}
