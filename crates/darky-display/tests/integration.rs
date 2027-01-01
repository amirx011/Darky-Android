//! Linux host integration test: drives the compositor through a raw Wayland
//! wire client over the real Unix socket, commits SHM pixels and round-trips
//! pointer, keyboard, touch, IME and clipboard traffic.

use darky_display::shm;
use darky_display::wire::{self, ArgReader, ArgWriter};
use darky_display::{start_server, DisplayConfig};
use std::collections::VecDeque;
use std::io::Write;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

struct Message {
    object: u32,
    opcode: u16,
    payload: Vec<u8>,
    fd: Option<OwnedFd>,
}

impl Message {
    fn reader(&self) -> ArgReader<'_> {
        ArgReader::new(&self.payload)
    }
}

struct TestClient {
    stream: UnixStream,
    buf: Vec<u8>,
    received: u64,
    consumed: u64,
    fd_markers: VecDeque<(u64, OwnedFd)>,
}

impl TestClient {
    fn connect(path: &std::path::Path) -> Self {
        let stream = UnixStream::connect(path).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        Self {
            stream,
            buf: Vec::new(),
            received: 0,
            consumed: 0,
            fd_markers: VecDeque::new(),
        }
    }

    fn send(&mut self, object: u32, opcode: u16, writer: &ArgWriter) {
        let data = wire::encode_message(object, opcode, writer.bytes());
        self.stream.write_all(&data).unwrap();
    }

    fn send_with_fd(&mut self, object: u32, opcode: u16, writer: &ArgWriter, fd: &OwnedFd) {
        let data = wire::encode_message(object, opcode, writer.bytes());
        let sent = shm::send_with_fds(
            self.stream.as_raw_fd(),
            &data,
            &[fd.as_raw_fd()],
            libc::MSG_NOSIGNAL,
        )
        .unwrap();
        assert_eq!(sent, data.len());
    }

    fn recv_chunk(&mut self) {
        let mut tmp = [0u8; 65536];
        let (n, fds) = shm::recv_with_fds(self.stream.as_raw_fd(), &mut tmp, 0).unwrap();
        assert!(n > 0, "wayland server closed unexpectedly");
        let offset = self.received;
        for fd in fds {
            self.fd_markers.push_back((offset, shm::own_fd(fd)));
        }
        self.buf.extend_from_slice(&tmp[..n]);
        self.received += n as u64;
    }

    fn next_message(&mut self) -> Message {
        loop {
            if let Some((decoded, consumed)) = wire::decode_message(&self.buf).unwrap() {
                let start = self.consumed;
                let fd = if self
                    .fd_markers
                    .front()
                    .is_some_and(|(offset, _)| *offset <= start)
                {
                    self.fd_markers.pop_front().map(|(_, fd)| fd)
                } else {
                    None
                };
                self.buf.drain(..consumed);
                self.consumed += consumed as u64;
                return Message {
                    object: decoded.object_id,
                    opcode: decoded.opcode,
                    payload: decoded.payload,
                    fd,
                };
            }
            self.recv_chunk();
        }
    }
}

fn wait_for<F>(mut predicate: F)
where
    F: FnMut() -> bool,
{
    let deadline = Instant::now() + Duration::from_secs(5);
    while !predicate() {
        assert!(Instant::now() < deadline, "timed out waiting for state");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn expect_message(client: &mut TestClient, object: u32, opcode: u16) -> Message {
    loop {
        let msg = client.next_message();
        if msg.object == 1 && msg.opcode == 0 {
            let mut r = msg.reader();
            let obj = r.u32().ok();
            let code = r.u32().ok();
            let text = r.string().ok();
            panic!(
                "protocol error while waiting for {object}:{opcode} (obj={obj:?} code={code:?}): {text:?}"
            );
        }
        if msg.object == object && msg.opcode == opcode {
            return msg;
        }
    }
}

#[test]
fn commits_pixels_and_roundtrips_protocol_input_ime_and_clipboard() {
    let dir = std::env::temp_dir().join(format!(
        "darky-display-it-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let socket_path = dir.join("wayland-0");
    let handle = start_server(DisplayConfig::new(&socket_path, 32, 24)).unwrap();
    let mut client = TestClient::connect(&socket_path);

    // wl_display.get_registry(2)
    let mut w = ArgWriter::new();
    w.new_id(2);
    client.send(1, 1, &w);

    let mut globals = std::collections::HashMap::new();
    for _ in 0..16 {
        let msg = client.next_message();
        assert_eq!((msg.object, msg.opcode), (2, 0));
        let mut r = msg.reader();
        let name = r.u32().unwrap();
        let interface = r.string().unwrap();
        let version = r.u32().unwrap();
        r.expect_end().unwrap();
        globals.insert(interface, (name, version));
    }
    assert_eq!(globals.len(), 16);

    // Bind every global with its advertised name/version.
    let mut bind = |interface: &str, version: u32, new_id: u32| {
        let (name, _) = globals[interface];
        let mut w = ArgWriter::new();
        w.u32(name).string(interface).u32(version).new_id(new_id);
        client.send(2, 0, &w);
    };
    bind("wl_compositor", 4, 10);
    bind("wl_subcompositor", 1, 9);
    bind("wl_shm", 1, 11);
    bind("wl_output", 3, 12);
    bind("wl_seat", 5, 13);
    bind("xdg_wm_base", 1, 14);
    bind("zwp_text_input_manager_v3", 1, 15);
    bind("wl_data_device_manager", 3, 16);
    bind("wp_viewporter", 1, 17);
    bind("wp_single_pixel_buffer_manager_v1", 1, 18);
    bind("zxdg_decoration_manager_v1", 2, 19);
    bind("wp_presentation", 1, 23);
    bind("xdg_activation_v1", 1, 24);
    bind("wp_fractional_scale_manager_v1", 1, 25);
    bind("wp_cursor_shape_manager_v1", 1, 26);
    bind("zwp_idle_inhibit_manager_v1", 1, 27);

    // shm formats (2), output geometry/mode/scale/done (4), seat name/caps (2),
    // presentation clock id (1)
    let mut shm_formats = Vec::new();
    let mut seat_caps = 0;
    let mut output_scale = 0;
    for _ in 0..9 {
        let msg = client.next_message();
        match (msg.object, msg.opcode) {
            (23, 0) => {
                let mut r = msg.reader();
                assert_eq!(r.u32().unwrap(), 1);
                r.expect_end().unwrap();
            }
            (11, 0) => {
                let mut r = msg.reader();
                shm_formats.push(r.u32().unwrap());
                r.expect_end().unwrap();
            }
            (12, 0) => {
                let mut r = msg.reader();
                assert_eq!(r.i32().unwrap(), 0);
                assert_eq!(r.i32().unwrap(), 0);
                let _ = r.i32().unwrap();
                let _ = r.i32().unwrap();
                let _ = r.i32().unwrap();
                let _ = r.string().unwrap();
                let _ = r.string().unwrap();
                let _ = r.i32().unwrap();
                r.expect_end().unwrap();
            }
            (12, 1) => {
                let mut r = msg.reader();
                assert_eq!(r.u32().unwrap(), 3);
                assert_eq!(r.i32().unwrap(), 32);
                assert_eq!(r.i32().unwrap(), 24);
                let _ = r.i32().unwrap();
                r.expect_end().unwrap();
            }
            (12, 2) => {}
            (12, 3) => {
                let mut r = msg.reader();
                output_scale = r.i32().unwrap();
                r.expect_end().unwrap();
            }
            (13, 0) => {
                let mut r = msg.reader();
                seat_caps = r.u32().unwrap();
                r.expect_end().unwrap();
            }
            (13, 1) => {
                let mut r = msg.reader();
                assert_eq!(r.string().unwrap(), "seat0");
                r.expect_end().unwrap();
            }
            other => panic!("unexpected initial event {other:?}"),
        }
    }
    assert_eq!(shm_formats, vec![0, 1]);
    assert_eq!(seat_caps, 1 | 2 | 4);
    assert_eq!(output_scale, 1);

    // Surface + xdg_toplevel lifecycle.
    let mut w = ArgWriter::new();
    w.new_id(20);
    client.send(10, 0, &w);
    let mut w = ArgWriter::new();
    w.new_id(21).object(20);
    client.send(14, 2, &w);
    let mut w = ArgWriter::new();
    w.new_id(22);
    client.send(21, 1, &w);
    let w = ArgWriter::new();
    client.send(20, 6, &w);

    let mut configure_serial = 0;
    let mut saw_toplevel_configure = false;
    for _ in 0..2 {
        let msg = client.next_message();
        match (msg.object, msg.opcode) {
            (21, 0) => {
                let mut r = msg.reader();
                configure_serial = r.u32().unwrap();
                r.expect_end().unwrap();
            }
            (22, 0) => {
                let mut r = msg.reader();
                assert_eq!(r.i32().unwrap(), 32);
                assert_eq!(r.i32().unwrap(), 24);
                let states = r.array().unwrap();
                r.expect_end().unwrap();
                let states: Vec<u32> = states
                    .chunks(4)
                    .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                    .collect();
                assert!(states.contains(&1)); // maximized
                assert!(states.contains(&4)); // activated
                saw_toplevel_configure = true;
            }
            other => panic!("unexpected configure event {other:?}"),
        }
    }
    assert!(saw_toplevel_configure);
    assert_ne!(configure_serial, 0);
    let mut w = ArgWriter::new();
    w.u32(configure_serial);
    client.send(21, 4, &w);

    // Prepare known BGRA pixels (ARGB8888 little-endian) and commit them.
    let width = 32usize;
    let height = 24usize;
    let stride = width * 4;
    let mut pixels = vec![0u8; stride * height];
    for y in 0..height {
        for x in 0..width {
            let r = (x * 7) as u8;
            let g = (y * 9) as u8;
            let b = ((x + y) * 3) as u8;
            let off = (y * width + x) * 4;
            pixels[off] = b;
            pixels[off + 1] = g;
            pixels[off + 2] = r;
            pixels[off + 3] = 255;
        }
    }
    let (raw_pool, _) = shm::create_shm_fd("client-pool", &pixels).unwrap();
    let pool_fd = shm::own_fd(raw_pool);
    let mut w = ArgWriter::new();
    w.new_id(30).u32(pixels.len() as u32);
    client.send_with_fd(11, 0, &w, &pool_fd);
    let mut w = ArgWriter::new();
    w.new_id(31)
        .i32(0)
        .i32(width as i32)
        .i32(height as i32)
        .i32(stride as i32)
        .u32(0);
    client.send(30, 0, &w);
    let mut w = ArgWriter::new();
    w.object(31).i32(0).i32(0);
    client.send(20, 1, &w);
    let mut w = ArgWriter::new();
    w.i32(0).i32(0).i32(width as i32).i32(height as i32);
    client.send(20, 9, &w);
    let w = ArgWriter::new();
    client.send(20, 6, &w);

    let release = client.next_message();
    assert_eq!((release.object, release.opcode), (31, 0));
    assert!(release.payload.is_empty());

    let frame = handle.snapshot();
    assert_eq!(frame.generation, 1);
    assert_eq!((frame.width, frame.height), (32, 24));
    for &(x, y) in &[(0usize, 0usize), (1, 2), (31, 23), (17, 19)] {
        let expected = [
            (x * 7) as u8,
            (y * 9) as u8,
            ((x + y) * 3) as u8,
            255,
        ];
        assert_eq!(frame.pixel(x as u32, y as u32), Some(expected));
    }

    // Frame callback + partial damage accumulation. First clear the initial
    // full-frame damage via mark_presented, then commit a small damage rect.
    handle.mark_presented();
    let mut w = ArgWriter::new();
    w.new_id(32);
    client.send(20, 3, &w);
    let mut w = ArgWriter::new();
    w.object(31).i32(0).i32(0);
    client.send(20, 1, &w);
    let mut w = ArgWriter::new();
    w.i32(2).i32(3).i32(4).i32(5);
    client.send(20, 9, &w);
    let w = ArgWriter::new();
    client.send(20, 6, &w);
    let release = client.next_message();
    assert_eq!((release.object, release.opcode), (31, 0));
    let frame = handle.snapshot();
    assert_eq!(frame.generation, 2);
    assert!(
        frame.damage.contains(&darky_display::DamageRect::new(2, 3, 4, 5)),
        "damage was {:?}",
        frame.damage
    );
    assert!(!frame.damage.iter().any(|r| r.x == 0 && r.y == 0 && r.width == 32));

    handle.mark_presented();
    let done = client.next_message();
    assert_eq!((done.object, done.opcode), (32, 0));
    let mut r = done.reader();
    let _time = r.u32().unwrap();
    r.expect_end().unwrap();
    let delete_id = client.next_message();
    assert_eq!((delete_id.object, delete_id.opcode), (1, 1));
    let mut r = delete_id.reader();
    assert_eq!(r.u32().unwrap(), 32);
    r.expect_end().unwrap();

    // Live output update propagates geometry/scale/mode and reconfigures.
    handle.set_output_size(64, 48, 2);
    let mut saw_output_done = false;
    let mut configure_events = 0;
    while !(saw_output_done && configure_events == 2) {
        let msg = client.next_message();
        match (msg.object, msg.opcode) {
            (12, 0) => {
                let mut r = msg.reader();
                let _ = r.i32().unwrap();
                let _ = r.i32().unwrap();
                let _ = r.i32().unwrap();
                let _ = r.i32().unwrap();
                let _ = r.i32().unwrap();
                let _ = r.string().unwrap();
                let _ = r.string().unwrap();
                let _ = r.i32().unwrap();
                r.expect_end().unwrap();
            }
            (12, 1) => {
                let mut r = msg.reader();
                assert_eq!(r.u32().unwrap(), 3);
                assert_eq!(r.i32().unwrap(), 64);
                assert_eq!(r.i32().unwrap(), 48);
                let _ = r.i32().unwrap();
                r.expect_end().unwrap();
            }
            (12, 3) => {
                let mut r = msg.reader();
                assert_eq!(r.i32().unwrap(), 2);
                r.expect_end().unwrap();
            }
            (12, 2) => saw_output_done = true,
            (22, 0) => {
                let mut r = msg.reader();
                assert_eq!(r.i32().unwrap(), 32);
                assert_eq!(r.i32().unwrap(), 24);
                let _ = r.array().unwrap();
                r.expect_end().unwrap();
                configure_events += 1;
            }
            (21, 0) => {
                let mut r = msg.reader();
                let _ = r.u32().unwrap();
                r.expect_end().unwrap();
                configure_events += 1;
            }
            other => panic!("unexpected output update event {other:?}"),
        }
    }

    // Seat devices: pointer, keyboard (with XKB keymap fd), touch.
    for (opcode, id) in [(0u16, 40u32), (1, 41), (2, 42)] {
        let mut w = ArgWriter::new();
        w.new_id(id);
        client.send(13, opcode, &w);
    }
    let keymap = client.next_message();
    assert_eq!((keymap.object, keymap.opcode), (41, 0));
    let keymap_fd = keymap.fd.as_ref().expect("keymap event must carry an fd");
    let mut r = keymap.reader();
    let format = r.u32().unwrap();
    let size = r.u32().unwrap();
    r.expect_end().unwrap();
    assert_eq!(format, 1);
    let bytes = shm::read_fd_all(keymap_fd.as_raw_fd()).unwrap();
    assert_eq!(bytes.len(), size as usize);
    assert_eq!(*bytes.last().unwrap(), 0);
    let text = std::str::from_utf8(&bytes[..bytes.len() - 1]).unwrap();
    assert!(text.contains("xkb_keymap"));
    assert!(text.contains("pc+us"));
    let enter = client.next_message();
    assert_eq!((enter.object, enter.opcode), (41, 1));
    let mut r = enter.reader();
    let _serial = r.u32().unwrap();
    assert_eq!(r.object().unwrap(), 20);
    let keys = r.array().unwrap();
    assert!(keys.is_empty());
    r.expect_end().unwrap();
    let modifiers = client.next_message();
    assert_eq!((modifiers.object, modifiers.opcode), (41, 4));

    // Pointer round-trip: enter, motion, frame, button, axis.
    handle.pointer_motion(10.0, 12.0);
    let enter = client.next_message();
    assert_eq!((enter.object, enter.opcode), (40, 0));
    let mut r = enter.reader();
    let _serial = r.u32().unwrap();
    assert_eq!(r.object().unwrap(), 20);
    assert_eq!(r.fixed().unwrap(), 10.0);
    assert_eq!(r.fixed().unwrap(), 12.0);
    r.expect_end().unwrap();
    let motion = client.next_message();
    assert_eq!((motion.object, motion.opcode), (40, 2));
    let mut r = motion.reader();
    let _time = r.u32().unwrap();
    assert_eq!(r.fixed().unwrap(), 10.0);
    assert_eq!(r.fixed().unwrap(), 12.0);
    r.expect_end().unwrap();
    let frame = client.next_message();
    assert_eq!((frame.object, frame.opcode), (40, 5));
    assert!(frame.payload.is_empty());

    handle.pointer_button(272, true);
    let button = client.next_message();
    assert_eq!((button.object, button.opcode), (40, 3));
    let mut r = button.reader();
    let _serial = r.u32().unwrap();
    let _time = r.u32().unwrap();
    assert_eq!(r.u32().unwrap(), 272);
    assert_eq!(r.u32().unwrap(), 1);
    r.expect_end().unwrap();
    let frame = client.next_message();
    assert_eq!((frame.object, frame.opcode), (40, 5));

    handle.pointer_axis(true, 15.0);
    let axis = client.next_message();
    assert_eq!((axis.object, axis.opcode), (40, 4));
    let mut r = axis.reader();
    let _time = r.u32().unwrap();
    assert_eq!(r.u32().unwrap(), 0);
    assert_eq!(r.fixed().unwrap(), 15.0);
    r.expect_end().unwrap();
    let frame = client.next_message();
    assert_eq!((frame.object, frame.opcode), (40, 5));

    // Keyboard key + modifiers synced from the hardware keybar.
    handle.key(30, true);
    let key = client.next_message();
    assert_eq!((key.object, key.opcode), (41, 3));
    let mut r = key.reader();
    let _serial = r.u32().unwrap();
    let _time = r.u32().unwrap();
    assert_eq!(r.u32().unwrap(), 30);
    assert_eq!(r.u32().unwrap(), 1);
    r.expect_end().unwrap();
    handle.modifiers(1, 0, 0, 0);
    let mods = client.next_message();
    assert_eq!((mods.object, mods.opcode), (41, 4));
    let mut r = mods.reader();
    let _serial = r.u32().unwrap();
    assert_eq!(r.u32().unwrap(), 1);
    assert_eq!(r.u32().unwrap(), 0);
    assert_eq!(r.u32().unwrap(), 0);
    assert_eq!(r.u32().unwrap(), 0);
    r.expect_end().unwrap();

    // Touch down/motion/up/cancel.
    handle.touch_down(7, 3.0, 4.0);
    let down = client.next_message();
    assert_eq!((down.object, down.opcode), (42, 0));
    let mut r = down.reader();
    let _serial = r.u32().unwrap();
    let _time = r.u32().unwrap();
    assert_eq!(r.object().unwrap(), 20);
    assert_eq!(r.i32().unwrap(), 7);
    assert_eq!(r.fixed().unwrap(), 3.0);
    assert_eq!(r.fixed().unwrap(), 4.0);
    r.expect_end().unwrap();
    let frame = client.next_message();
    assert_eq!((frame.object, frame.opcode), (42, 3));
    handle.touch_motion(7, 5.0, 6.0);
    let motion = client.next_message();
    assert_eq!((motion.object, motion.opcode), (42, 2));
    let mut r = motion.reader();
    let _time = r.u32().unwrap();
    assert_eq!(r.i32().unwrap(), 7);
    assert_eq!(r.fixed().unwrap(), 5.0);
    assert_eq!(r.fixed().unwrap(), 6.0);
    r.expect_end().unwrap();
    let frame = client.next_message();
    assert_eq!((frame.object, frame.opcode), (42, 3));
    handle.touch_up(7);
    let up = client.next_message();
    assert_eq!((up.object, up.opcode), (42, 1));
    let mut r = up.reader();
    let _serial = r.u32().unwrap();
    let _time = r.u32().unwrap();
    assert_eq!(r.i32().unwrap(), 7);
    r.expect_end().unwrap();
    let frame = client.next_message();
    assert_eq!((frame.object, frame.opcode), (42, 3));
    handle.touch_cancel();
    let cancel = client.next_message();
    assert_eq!((cancel.object, cancel.opcode), (42, 4));

    // IME text input: enter, preedit, commit, done.
    let mut w = ArgWriter::new();
    w.new_id(50).object(13);
    client.send(15, 1, &w);
    let w = ArgWriter::new();
    client.send(50, 1, &w);
    let w = ArgWriter::new();
    client.send(50, 7, &w);
    let enter = client.next_message();
    assert_eq!((enter.object, enter.opcode), (50, 0));
    let mut r = enter.reader();
    assert_eq!(r.object().unwrap(), 20);
    r.expect_end().unwrap();

    handle.text_commit("hello", );
    let preedit = client.next_message();
    assert_eq!((preedit.object, preedit.opcode), (50, 2));
    let mut r = preedit.reader();
    assert_eq!(r.string().unwrap(), "");
    assert_eq!(r.i32().unwrap(), 0);
    assert_eq!(r.i32().unwrap(), 0);
    r.expect_end().unwrap();
    let commit = client.next_message();
    assert_eq!((commit.object, commit.opcode), (50, 3));
    let mut r = commit.reader();
    assert_eq!(r.string().unwrap(), "hello");
    r.expect_end().unwrap();
    let done = client.next_message();
    assert_eq!((done.object, done.opcode), (50, 5));
    let mut r = done.reader();
    let _serial = r.u32().unwrap();
    r.expect_end().unwrap();

    // Clipboard bridge: only offered when foreground + policy "on".
    let mut w = ArgWriter::new();
    w.new_id(60);
    client.send(16, 0, &w);
    let mut w = ArgWriter::new();
    w.string("text/plain;charset=utf-8");
    client.send(60, 0, &w);
    let mut w = ArgWriter::new();
    w.new_id(61).object(13);
    client.send(16, 1, &w);
    let selection = client.next_message();
    assert_eq!((selection.object, selection.opcode), (61, 5));
    let mut r = selection.reader();
    assert_eq!(r.nullable_object().unwrap(), None);
    r.expect_end().unwrap();

    handle.set_foreground(true);
    handle.set_clipboard_policy("on");
    handle.set_host_clipboard(Some("clipboard-from-host".to_string()));
    // Drain intermediate empty selections until the host offer arrives.
    let offer_id;
    loop {
        let msg = client.next_message();
        if msg.object == 61 && msg.opcode == 0 {
            let mut r = msg.reader();
            offer_id = r.new_id().unwrap();
            r.expect_end().unwrap();
            break;
        }
        assert!(msg.object == 61 && msg.opcode == 5, "unexpected event while awaiting clipboard: obj {} op {}", msg.object, msg.opcode);
    }
    let mut offered_mimes = Vec::new();
    for _ in 0..4 {
        let msg = client.next_message();
        assert_eq!((msg.object, msg.opcode), (offer_id, 0));
        let mut r = msg.reader();
        offered_mimes.push(r.string().unwrap());
        r.expect_end().unwrap();
    }
    assert!(offered_mimes.iter().any(|m| m == "text/plain;charset=utf-8"));
    let selection = client.next_message();
    assert_eq!((selection.object, selection.opcode), (61, 5));
    let mut r = selection.reader();
    assert_eq!(r.nullable_object().unwrap(), Some(offer_id));
    r.expect_end().unwrap();

    // Receive the host clipboard into a pipe.
    let mut pipe_fds = [0i32; 2];
    // SAFETY: `pipe_fds` is a valid writable two-element array and pipe2
    // fills both descriptors on success.
    let rc = unsafe { libc::pipe2(pipe_fds.as_mut_ptr(), libc::O_CLOEXEC) };
    assert_eq!(rc, 0);
    let read_end = shm::own_fd(pipe_fds[0]);
    let write_end = shm::own_fd(pipe_fds[1]);
    let mut w = ArgWriter::new();
    w.string("text/plain;charset=utf-8");
    client.send_with_fd(offer_id, 1, &w, &write_end);
    drop(write_end);
    let received = shm::read_fd_all(read_end.as_raw_fd()).unwrap();
    assert_eq!(received, b"clipboard-from-host");

    // Large clipboard payloads are written off the compositor thread so a
    // blocked pipe consumer cannot stall protocol sync roundtrips.
    let large_payload: String = (0..200 * 1024)
        .map(|index| (b'a' + (index % 26) as u8) as char)
        .collect();
    handle.set_host_clipboard(Some(large_payload.clone()));
    let large_offer_id;
    loop {
        let msg = client.next_message();
        if msg.object == 61 && msg.opcode == 0 {
            let mut r = msg.reader();
            large_offer_id = r.new_id().unwrap();
            r.expect_end().unwrap();
            break;
        }
        assert!(
            msg.object == 61 && msg.opcode == 5,
            "unexpected event while awaiting large clipboard offer"
        );
    }
    for _ in 0..4 {
        let msg = client.next_message();
        assert_eq!((msg.object, msg.opcode), (large_offer_id, 0));
        let mut r = msg.reader();
        let _ = r.string().unwrap();
        r.expect_end().unwrap();
    }
    let selection = client.next_message();
    assert_eq!((selection.object, selection.opcode), (61, 5));
    let mut r = selection.reader();
    assert_eq!(r.nullable_object().unwrap(), Some(large_offer_id));
    r.expect_end().unwrap();

    let mut large_pipe = [0i32; 2];
    // SAFETY: `large_pipe` is a valid writable two-element array and pipe2
    // fills both descriptors on success.
    let rc = unsafe { libc::pipe2(large_pipe.as_mut_ptr(), libc::O_CLOEXEC) };
    assert_eq!(rc, 0);
    let large_read_end = shm::own_fd(large_pipe[0]);
    let large_write_end = shm::own_fd(large_pipe[1]);
    let mut w = ArgWriter::new();
    w.string("text/plain;charset=utf-8");
    client.send_with_fd(large_offer_id, 1, &w, &large_write_end);
    drop(large_write_end);

    let sync_started = Instant::now();
    let mut w = ArgWriter::new();
    w.new_id(70);
    client.send(1, 0, &w);
    expect_message(&mut client, 70, 0);
    assert!(
        sync_started.elapsed() < Duration::from_secs(2),
        "sync stalled behind large clipboard write"
    );
    let large_received = shm::read_fd_all(large_read_end.as_raw_fd()).unwrap();
    assert_eq!(large_received, large_payload.as_bytes());

    wait_for(|| handle.client_count() == 1);
    handle.stop();
    drop(client);
    let _ = std::fs::remove_dir_all(&dir);
}

fn temp_socket(label: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "darky-display-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let socket = dir.join("wayland-0");
    (dir, socket)
}

#[test]
fn burst_of_sync_requests_completes_without_waiting_for_new_input() {
    let (dir, socket_path) = temp_socket("burst");
    let handle = start_server(DisplayConfig::new(&socket_path, 16, 16)).unwrap();
    let mut client = TestClient::connect(&socket_path);
    let mut batch = Vec::new();
    for index in 0..300u32 {
        let mut w = ArgWriter::new();
        w.new_id(1000 + index);
        batch.extend_from_slice(&wire::encode_message(1, 0, w.bytes()));
    }
    client.stream.write_all(&batch).unwrap();
    let started = Instant::now();
    let mut completed = 0usize;
    while completed < 300 {
        let msg = client.next_message();
        if msg.object == 1 && msg.opcode == 0 {
            panic!("unexpected protocol error while draining sync burst");
        }
        if msg.object == 1 && msg.opcode == 1 {
            continue;
        }
        assert_eq!(msg.opcode, 0, "expected sync done event");
        assert!((1000..1300).contains(&msg.object));
        let mut r = msg.reader();
        let _ = r.u32().unwrap();
        r.expect_end().unwrap();
        completed += 1;
    }
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "sync burst stalled at {completed}/300 callbacks"
    );
    handle.stop();
    drop(client);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn oversized_client_fd_queue_is_rejected_cleanly() {
    let (dir, socket_path) = temp_socket("fdqueue");
    let handle = start_server(DisplayConfig::new(&socket_path, 16, 16)).unwrap();
    let mut client = TestClient::connect(&socket_path);
    let (raw_source, _) = shm::create_shm_fd("fd-source", b"x").unwrap();
    let source = shm::own_fd(raw_source);
    let many_fds = vec![source.as_raw_fd(); 70];
    for callback in [100u32, 101u32] {
        let mut w = ArgWriter::new();
        w.new_id(callback);
        let data = wire::encode_message(1, 0, w.bytes());
        let sent = shm::send_with_fds(
            client.stream.as_raw_fd(),
            &data,
            &many_fds,
            libc::MSG_NOSIGNAL,
        )
        .unwrap();
        assert_eq!(sent, data.len());
    }
    wait_for(|| handle.client_count() == 0);
    let mut error_text = None;
    for _ in 0..8 {
        let msg = client.next_message();
        if msg.object == 1 && msg.opcode == 0 {
            let mut r = msg.reader();
            let _object = r.u32().unwrap();
            let _code = r.u32().unwrap();
            error_text = Some(r.string().unwrap());
            r.expect_end().unwrap();
            break;
        }
    }
    let text = error_text.expect("expected protocol error for fd queue overflow");
    assert!(text.contains("fd queue"), "unexpected error: {text}");
    handle.stop();
    drop(client);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rapid_resize_ack_and_transparent_buffer_clearing() {
    let (dir, socket_path) = temp_socket("xdg");
    let handle = start_server(DisplayConfig::new(&socket_path, 8, 8)).unwrap();
    let mut client = TestClient::connect(&socket_path);

    let mut w = ArgWriter::new();
    w.new_id(2);
    client.send(1, 1, &w);
    let mut globals = std::collections::HashMap::new();
    for _ in 0..16 {
        let msg = expect_message(&mut client, 2, 0);
        let mut r = msg.reader();
        let name = r.u32().unwrap();
        let interface = r.string().unwrap();
        let version = r.u32().unwrap();
        r.expect_end().unwrap();
        globals.insert(interface, (name, version));
    }
    for (interface, version, id) in [
        ("wl_compositor", 4u32, 10u32),
        ("wl_shm", 1, 11),
        ("xdg_wm_base", 1, 14),
    ] {
        let (name, _) = globals[interface];
        let mut w = ArgWriter::new();
        w.u32(name).string(interface).u32(version).new_id(id);
        client.send(2, 0, &w);
    }

    let mut w = ArgWriter::new();
    w.new_id(20);
    client.send(10, 0, &w);
    let mut w = ArgWriter::new();
    w.new_id(21).object(20);
    client.send(14, 2, &w);
    let mut w = ArgWriter::new();
    w.new_id(22);
    client.send(21, 1, &w);
    client.send(20, 6, &ArgWriter::new());

    let first = expect_message(&mut client, 21, 0);
    let mut r = first.reader();
    let serial1 = r.u32().unwrap();
    r.expect_end().unwrap();

    handle.set_output_size(16, 16, 1);
    let second = expect_message(&mut client, 21, 0);
    let mut r = second.reader();
    let serial2 = r.u32().unwrap();
    r.expect_end().unwrap();
    assert_ne!(serial1, serial2);

    let mut w = ArgWriter::new();
    w.u32(serial1);
    client.send(21, 4, &w);
    let mut w = ArgWriter::new();
    w.new_id(70);
    client.send(1, 0, &w);
    expect_message(&mut client, 70, 0);
    assert_eq!(handle.client_count(), 1);

    // First commit a full-size non-black buffer.
    let full_w = 8usize;
    let full_h = 8usize;
    let full_stride = full_w * 4;
    let mut full_pixels = vec![0u8; full_stride * full_h];
    for pixel in full_pixels.as_chunks_mut::<4>().0 {
        *pixel = [10, 20, 30, 255];
    }
    let (raw_full, _) = shm::create_shm_fd("rapid-full", &full_pixels).unwrap();
    let full_fd = shm::own_fd(raw_full);
    let mut w = ArgWriter::new();
    w.new_id(30).u32(full_pixels.len() as u32);
    client.send_with_fd(11, 0, &w, &full_fd);
    let mut w = ArgWriter::new();
    w.new_id(31)
        .i32(0)
        .i32(full_w as i32)
        .i32(full_h as i32)
        .i32(full_stride as i32)
        .u32(0);
    client.send(30, 0, &w);
    let mut w = ArgWriter::new();
    w.object(31).i32(0).i32(0);
    client.send(20, 1, &w);
    client.send(20, 6, &ArgWriter::new());
    expect_message(&mut client, 31, 0);
    let frame = handle.snapshot();
    assert_eq!(frame.pixel(7, 7), Some([30, 20, 10, 255]));

    // Commit a smaller buffer with transparent and semi-transparent pixels.
    let small_w = 4usize;
    let small_h = 4usize;
    let small_stride = small_w * 4;
    let mut small_pixels = vec![0u8; small_stride * small_h];
    small_pixels[0..4].copy_from_slice(&[50, 60, 70, 0]);
    small_pixels[4..8].copy_from_slice(&[10, 20, 30, 128]);
    small_pixels[8..12].copy_from_slice(&[1, 2, 3, 255]);
    let (raw_small, _) = shm::create_shm_fd("rapid-small", &small_pixels).unwrap();
    let small_fd = shm::own_fd(raw_small);
    let mut w = ArgWriter::new();
    w.new_id(32).u32(small_pixels.len() as u32);
    client.send_with_fd(11, 0, &w, &small_fd);
    let mut w = ArgWriter::new();
    w.new_id(33)
        .i32(0)
        .i32(small_w as i32)
        .i32(small_h as i32)
        .i32(small_stride as i32)
        .u32(0);
    client.send(32, 0, &w);
    let mut w = ArgWriter::new();
    w.object(33).i32(0).i32(0);
    client.send(20, 1, &w);
    client.send(20, 6, &ArgWriter::new());
    expect_message(&mut client, 33, 0);

    let frame = handle.snapshot();
    assert_eq!(frame.pixel(0, 0), Some([0, 0, 0, 255]));
    assert_eq!(frame.pixel(1, 0), Some([30, 20, 10, 255]));
    assert_eq!(frame.pixel(2, 0), Some([3, 2, 1, 255]));
    assert_eq!(frame.pixel(7, 7), Some([0, 0, 0, 255]));

    handle.stop();
    drop(client);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn viewporter_renders_cropped_scaled_and_single_pixel_buffers() {
    let (dir, socket_path) = temp_socket("viewporter");
    let handle = start_server(DisplayConfig::new(&socket_path, 8, 8)).unwrap();
    let mut client = TestClient::connect(&socket_path);

    let mut w = ArgWriter::new();
    w.new_id(2);
    client.send(1, 1, &w);
    let mut globals = std::collections::HashMap::new();
    for _ in 0..16 {
        let msg = expect_message(&mut client, 2, 0);
        let mut r = msg.reader();
        let name = r.u32().unwrap();
        let interface = r.string().unwrap();
        let version = r.u32().unwrap();
        r.expect_end().unwrap();
        globals.insert(interface, (name, version));
    }
    for (interface, version, id) in [
        ("wl_compositor", 4u32, 10u32),
        ("wl_shm", 1, 11),
        ("xdg_wm_base", 1, 14),
        ("wp_viewporter", 1, 15),
        ("wp_single_pixel_buffer_manager_v1", 1, 16),
        ("wp_presentation", 1, 17),
        ("zxdg_decoration_manager_v1", 2, 18),
        ("xdg_activation_v1", 1, 19),
        ("wp_fractional_scale_manager_v1", 1, 23),
    ] {
        let (name, _) = globals[interface];
        let mut w = ArgWriter::new();
        w.u32(name).string(interface).u32(version).new_id(id);
        client.send(2, 0, &w);
    }
    // wp_presentation.clock_id
    let clock = expect_message(&mut client, 17, 0);
    let mut r = clock.reader();
    assert_eq!(r.u32().unwrap(), 1);
    r.expect_end().unwrap();

    // Surface + xdg toplevel + server-side decoration.
    let mut w = ArgWriter::new();
    w.new_id(20);
    client.send(10, 0, &w);
    let mut w = ArgWriter::new();
    w.new_id(21).object(20);
    client.send(14, 2, &w);
    let mut w = ArgWriter::new();
    w.new_id(22);
    client.send(21, 1, &w);
    let mut w = ArgWriter::new();
    w.new_id(24).object(22);
    client.send(18, 1, &w);
    let deco = expect_message(&mut client, 24, 0);
    let mut r = deco.reader();
    assert_eq!(r.u32().unwrap(), 2); // server-side
    r.expect_end().unwrap();
    let mut w = ArgWriter::new();
    w.u32(1); // request client-side; compositor still owns decorations.
    client.send(24, 1, &w);
    let deco_reply = expect_message(&mut client, 24, 0);
    let mut r = deco_reply.reader();
    assert_eq!(r.u32().unwrap(), 2);
    r.expect_end().unwrap();
    client.send(20, 6, &ArgWriter::new());
    let _toplevel_configure = expect_message(&mut client, 22, 0);
    let surface_configure = expect_message(&mut client, 21, 0);
    let mut r = surface_configure.reader();
    let serial = r.u32().unwrap();
    r.expect_end().unwrap();
    let mut w = ArgWriter::new();
    w.u32(serial);
    client.send(21, 4, &w);

    // 2x2 shm buffer: top-left red, top-right green, bottom-left blue,
    // bottom-right white.
    let pixels: Vec<u8> = vec![
        0, 0, 255, 255, // red
        0, 255, 0, 255, // green
        255, 0, 0, 255, // blue
        255, 255, 255, 255, // white
    ];
    let (raw_pool, _) = shm::create_shm_fd("viewporter-pool", &pixels).unwrap();
    let pool_fd = shm::own_fd(raw_pool);
    let mut w = ArgWriter::new();
    w.new_id(30).u32(pixels.len() as u32);
    client.send_with_fd(11, 0, &w, &pool_fd);
    let mut w = ArgWriter::new();
    w.new_id(31).i32(0).i32(2).i32(2).i32(8).u32(0);
    client.send(30, 0, &w);

    // Viewport: crop the top-left 1x1 pixel and scale it to the whole output.
    let mut w = ArgWriter::new();
    w.new_id(25).object(20);
    client.send(15, 1, &w);
    let mut w = ArgWriter::new();
    w.i32(0).i32(0).i32(256).i32(256);
    client.send(25, 1, &w);
    let mut w = ArgWriter::new();
    w.i32(8).i32(8);
    client.send(25, 2, &w);
    let mut w = ArgWriter::new();
    w.object(31).i32(0).i32(0);
    client.send(20, 1, &w);
    client.send(20, 6, &ArgWriter::new());
    expect_message(&mut client, 31, 0);
    let frame = handle.snapshot();
    assert_eq!(frame.pixel(0, 0), Some([255, 0, 0, 255]));
    assert_eq!(frame.pixel(7, 7), Some([255, 0, 0, 255]));

    // Crop the full 2x2 buffer and scale to 8x8: each source pixel maps to a
    // 4x4 destination quadrant.
    let mut w = ArgWriter::new();
    w.i32(0).i32(0).i32(512).i32(512);
    client.send(25, 1, &w);
    let mut w = ArgWriter::new();
    w.object(31).i32(0).i32(0);
    client.send(20, 1, &w);
    client.send(20, 6, &ArgWriter::new());
    expect_message(&mut client, 31, 0);
    let frame = handle.snapshot();
    assert_eq!(frame.pixel(0, 0), Some([255, 0, 0, 255]));
    assert_eq!(frame.pixel(7, 0), Some([0, 255, 0, 255]));
    assert_eq!(frame.pixel(0, 7), Some([0, 0, 255, 255]));
    assert_eq!(frame.pixel(7, 7), Some([255, 255, 255, 255]));

    // Single-pixel buffer scaled through the same viewport.
    let mut w = ArgWriter::new();
    w.i32(-256).i32(-256).i32(-256).i32(-256);
    client.send(25, 1, &w);
    let mut w = ArgWriter::new();
    w.new_id(32)
        .u32(0xffff_ffff)
        .u32(0x8000_0000)
        .u32(0)
        .u32(0xffff_ffff);
    client.send(16, 1, &w);
    let mut w = ArgWriter::new();
    w.object(32).i32(0).i32(0);
    client.send(20, 1, &w);
    client.send(20, 6, &ArgWriter::new());
    expect_message(&mut client, 32, 0);
    let frame = handle.snapshot();
    assert_eq!(frame.pixel(0, 0), Some([255, 128, 0, 255]));
    assert_eq!(frame.pixel(7, 7), Some([255, 128, 0, 255]));

    // Fractional scale advertises 1.0 as 120.
    let mut w = ArgWriter::new();
    w.new_id(26).object(20);
    client.send(23, 1, &w);
    let scale = expect_message(&mut client, 26, 0);
    let mut r = scale.reader();
    assert_eq!(r.u32().unwrap(), 120);
    r.expect_end().unwrap();

    // Presentation feedback is delivered on the next presented frame.
    let mut w = ArgWriter::new();
    w.object(20).new_id(40);
    client.send(17, 1, &w);
    let mut w = ArgWriter::new();
    w.new_id(41);
    client.send(1, 0, &w);
    expect_message(&mut client, 41, 0);
    handle.mark_presented();
    let presented = expect_message(&mut client, 40, 1);
    let mut r = presented.reader();
    for _ in 0..7 {
        let _ = r.u32().unwrap();
    }
    r.expect_end().unwrap();

    // Activation tokens are completed and can activate an existing surface.
    let mut w = ArgWriter::new();
    w.new_id(27);
    client.send(19, 1, &w);
    client.send(27, 3, &ArgWriter::new());
    let done = expect_message(&mut client, 27, 0);
    let mut r = done.reader();
    let token = r.string().unwrap();
    r.expect_end().unwrap();
    assert!(!token.is_empty());
    let mut w = ArgWriter::new();
    w.string(&token).object(20);
    client.send(19, 2, &w);
    client.send(27, 4, &ArgWriter::new());
    client.send(25, 0, &ArgWriter::new());
    let mut w = ArgWriter::new();
    w.new_id(42);
    client.send(1, 0, &w);
    expect_message(&mut client, 42, 0);

    handle.stop();
    drop(client);
    let _ = std::fs::remove_dir_all(&dir);
}
