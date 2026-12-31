    use super::*;
    use super::protocol::surface_damage_rects;

    #[test]
    fn surface_damage_clips_scales_and_accumulates() {
        // Scale 2 surface damage becomes buffer damage.
        let damage = surface_damage_rects(
            100,
            100,
            2,
            false,
            &[(1, 2, 3, 4)],
            &[(10, 10, 5, 5)],
        );
        assert!(damage.contains(&DamageRect::new(2, 4, 6, 8)));
        assert!(damage.contains(&DamageRect::new(10, 10, 5, 5)));

        // Out-of-bounds damage is clipped to the buffer.
        let clipped = surface_damage_rects(
            10,
            10,
            1,
            false,
            &[(-2, -2, 5, 5)],
            &[(8, 8, 10, 10)],
        );
        assert!(clipped.contains(&DamageRect::new(0, 0, 3, 3)));
        assert!(clipped.contains(&DamageRect::new(8, 8, 2, 2)));

        // Empty damage becomes full damage, and buffer size changes always
        // damage the full surface.
        assert_eq!(
            surface_damage_rects(10, 10, 1, false, &[], &[]),
            vec![DamageRect::full(10, 10)]
        );
        assert_eq!(
            surface_damage_rects(8, 6, 1, true, &[(1, 1, 1, 1)], &[]),
            vec![DamageRect::full(8, 6)]
        );

        // Negative width/height are ignored.
        let ignored = surface_damage_rects(10, 10, 1, false, &[(1, 1, -2, 4)], &[]);
        assert_eq!(ignored, vec![DamageRect::full(10, 10)]);
    }

    #[test]
    fn viewporter_resolves_crop_scale_and_buffer_scale_geometry() {
        use super::viewporter::resolve_viewport;
        let fixed = |v: f64| (v * 256.0) as i32;

        // Destination scales the whole buffer to an explicit surface size.
        let geom = resolve_viewport(100, 50, 1, None, Some((20, 10)));
        assert_eq!((geom.width, geom.height), (20, 10));
        assert_eq!((geom.src_x, geom.src_y), (0, 0));
        assert_eq!((geom.src_w, geom.src_h), (100 * 256, 50 * 256));

        // Source rectangle crops without destination scaling.
        let source = super::protocol::ViewportSource {
            x: fixed(10.0),
            y: fixed(2.0),
            width: fixed(50.0),
            height: fixed(25.0),
        };
        let geom = resolve_viewport(100, 100, 1, Some(source), None);
        assert_eq!((geom.width, geom.height), (50, 25));
        assert_eq!((geom.src_x, geom.src_y), (fixed(10.0) as i64, fixed(2.0) as i64));
        assert_eq!(
            (geom.src_w, geom.src_h),
            (fixed(50.0) as i64, fixed(25.0) as i64)
        );

        // Buffer scale 2 halves the surface-local size.
        let geom = resolve_viewport(100, 50, 2, None, None);
        assert_eq!((geom.width, geom.height), (50, 25));

        // Source coordinates are surface-local, so buffer scale converts them
        // back to buffer pixels for sampling.
        let scaled_source = super::protocol::ViewportSource {
            x: fixed(10.0),
            y: fixed(2.0),
            width: fixed(30.0),
            height: fixed(20.0),
        };
        let geom = resolve_viewport(100, 100, 2, Some(scaled_source), Some((30, 40)));
        assert_eq!((geom.width, geom.height), (30, 40));
        assert_eq!(
            (geom.src_x, geom.src_w),
            (fixed(10.0) as i64 * 2, fixed(30.0) as i64 * 2)
        );

        // Out-of-bounds source is clamped instead of killing the client.
        let outside = super::protocol::ViewportSource {
            x: fixed(90.0),
            y: fixed(90.0),
            width: fixed(50.0),
            height: fixed(50.0),
        };
        let geom = resolve_viewport(100, 100, 1, Some(outside), Some((10, 10)));
        assert_eq!((geom.width, geom.height), (10, 10));
        assert_eq!(geom.src_w, fixed(10.0) as i64);
        assert_eq!(geom.src_h, fixed(10.0) as i64);

        // Fractional source without destination rounds to a valid size.
        let frac = super::protocol::ViewportSource {
            x: 0,
            y: 0,
            width: fixed(10.5),
            height: fixed(4.25),
        };
        let geom = resolve_viewport(100, 100, 1, Some(frac), None);
        assert_eq!((geom.width, geom.height), (11, 4));
    }

    #[test]
    fn clipboard_requires_foreground_and_on_policy() {
        let mut clip = ClipboardState::default();
        assert!(!clip.host_export_allowed());
        clip.policy = "on".to_string();
        assert!(!clip.host_export_allowed());
        clip.foreground = true;
        assert!(clip.host_export_allowed());
        clip.policy = "ask".to_string();
        assert!(!clip.host_export_allowed());
        clip.policy = "off".to_string();
        assert!(!clip.host_export_allowed());
    }

    #[test]
    fn socket_directory_and_socket_permissions_are_private() {
        let dir = std::env::temp_dir().join(format!(
            "darky-display-sock-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let socket = dir.join("wayland-0");
        let handle = start(DisplayConfig::new(&socket, 32, 24)).unwrap();
        let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        let sock_mode = std::fs::metadata(&socket).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(sock_mode, 0o600);
        assert_eq!(handle.socket_path(), socket.as_path());
        handle.stop();
        assert!(!socket.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

#[test]
fn valid_sync_burst_over_buffer_limit_keeps_client() {
    use std::io::{ErrorKind, Write};
    use std::time::{Duration, Instant};
    let (mut state, dir) = test_server();
    let mut peer = add_client(&mut state, 1);
    peer.set_nonblocking(true).unwrap();
    let mut burst = Vec::new();
    let mut next_id = 2u32;
    while burst.len() <= 4 * 1024 * 1024 {
        burst.extend_from_slice(&wire::encode_message(1, 0, &next_id.to_le_bytes()));
        next_id += 1;
    }
    let expected_messages = (next_id - 2) as usize;
    let mut written = 0usize;
    let deadline = Instant::now() + Duration::from_secs(10);
    while written < burst.len() {
        match peer.write(&burst[written..]) {
            Ok(0) => panic!("peer write returned zero"),
            Ok(n) => written += n,
            Err(err) if err.kind() == ErrorKind::WouldBlock => {}
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => panic!("peer write failed: {err}"),
        }
        state.read_client(1);
        assert!(Instant::now() < deadline, "burst test timed out");
    }
    state.read_client(1);
    let client = state.clients.get(&1).expect("valid burst must keep client");
    assert!(client.read_buf.is_empty(), "all valid messages consumed");
    assert_eq!(client.out.len(), expected_messages * 2);
    drop(peer);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unparseable_client_data_drops_client() {
    use std::io::Write;
    let (mut state, dir) = test_server();
    let mut peer = add_client(&mut state, 1);
    peer.write_all(&[1, 0, 0, 0, 4, 0, 0, 0]).unwrap();
    state.read_client(1);
    assert!(
        !state.clients.contains_key(&1),
        "invalid header must drop client"
    );
    drop(peer);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn text_input_fallback_synthesizes_preedit_and_commits_only_new_suffix() {
    let (mut state, dir) = test_server();
    let _peer = focused_keyboard_client(&mut state);

    state.apply_input(DisplayInput::TextPreedit {
        text: "hel".into(),
        cursor_begin: 3,
        cursor_end: 3,
    });
    assert_eq!(
        keyboard_presses(&mut state, 1, 20),
        vec![35, 18, 38],
        "preedit must be mirrored live through synthesized key taps"
    );

    state.apply_input(DisplayInput::TextCommit("hello".into()));
    assert_eq!(
        keyboard_presses(&mut state, 1, 20),
        vec![38, 24],
        "commit after preedit must only type the new suffix"
    );

    state.apply_input(DisplayInput::TextPreedit {
        text: "abc".into(),
        cursor_begin: 3,
        cursor_end: 3,
    });
    let _ = keyboard_presses(&mut state, 1, 20);
    state.apply_input(DisplayInput::TextPreedit {
        text: "ab".into(),
        cursor_begin: 2,
        cursor_end: 2,
    });
    assert_eq!(
        keyboard_presses(&mut state, 1, 20),
        vec![14],
        "shrinking preedit must backspace the removed suffix"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn text_input_v3_receives_preedit_and_commit_without_key_fallback() {
    let (mut state, dir) = test_server();
    let _peer = focused_keyboard_client(&mut state);
    state.clients.get_mut(&1).unwrap().objects.insert(
        30,
        super::protocol::Object::TextInput {
            enabled: true,
            surface_obj: Some(11),
        },
    );

    state.apply_input(DisplayInput::TextPreedit {
        text: "سلام".into(),
        cursor_begin: 4,
        cursor_end: 4,
    });
    let messages = drain_messages(&mut state, 1);
    assert!(
        messages
            .iter()
            .any(|(obj, opcode, payload)| *obj == 30
                && *opcode == 2
                && payload
                    .windows("سلام".len())
                    .any(|window| window == "سلام".as_bytes())),
        "enabled text-input-v3 must receive preedit_string"
    );
    assert!(messages.iter().any(|(obj, opcode, _)| *obj == 30 && *opcode == 5));
    assert!(
        !messages.iter().any(|(obj, opcode, _)| *obj == 20 && *opcode == 3),
        "text-input-v3 clients must not also get synthesized keyboard keys"
    );

    state.apply_input(DisplayInput::TextCommit("سلام".into()));
    let messages = drain_messages(&mut state, 1);
    assert!(
        messages
            .iter()
            .any(|(obj, opcode, payload)| *obj == 30
                && *opcode == 3
                && payload
                    .windows("سلام".len())
                    .any(|window| window == "سلام".as_bytes())),
        "enabled text-input-v3 must receive commit_string"
    );
    assert!(messages.iter().any(|(obj, opcode, _)| *obj == 30 && *opcode == 5));
    assert!(!messages.iter().any(|(obj, opcode, _)| *obj == 20 && *opcode == 3));
    let _ = std::fs::remove_dir_all(&dir);
}

fn focused_keyboard_client(state: &mut ServerState) -> UnixStream {
    let peer = add_client(state, 1);
    let client = state.clients.get_mut(&1).unwrap();
    client.objects.insert(
        20,
        super::protocol::Object::Keyboard {
            version: 5,
            entered_surface: Some(1),
        },
    );
    client.objects.insert(
        11,
        super::protocol::Object::Surface { surface_id: 1 },
    );
    let mut surface = super::protocol::SurfaceState::new(1, 11);
    surface.mapped = true;
    state.surfaces.insert(1, surface);
    state.focused_surface = Some(1);
    peer
}

fn drain_messages(state: &mut ServerState, cid: u64) -> Vec<(u32, u16, Vec<u8>)> {
    let Some(client) = state.clients.get_mut(&cid) else {
        return Vec::new();
    };
    client
        .out
        .drain(..)
        .map(|message| {
            let object = u32::from_le_bytes(message.data[0..4].try_into().unwrap());
            let word = u32::from_le_bytes(message.data[4..8].try_into().unwrap());
            let opcode = (word & 0xffff) as u16;
            (object, opcode, message.data[8..].to_vec())
        })
        .collect()
}

fn keyboard_presses(state: &mut ServerState, cid: u64, keyboard_obj: u32) -> Vec<u32> {
    drain_messages(state, cid)
        .into_iter()
        .filter(|(obj, opcode, _)| *obj == keyboard_obj && *opcode == 3)
        .filter_map(|(_, _, payload)| {
            if payload.len() < 16 {
                return None;
            }
            let keycode = u32::from_le_bytes(payload[8..12].try_into().unwrap());
            let key_state = u32::from_le_bytes(payload[12..16].try_into().unwrap());
            (key_state == KEY_STATE_PRESSED).then_some(keycode)
        })
        .collect()
}

fn test_server() -> (ServerState, std::path::PathBuf) {
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::AtomicUsize;
    use std::sync::{mpsc, Arc};
    let dir = std::env::temp_dir().join(format!(
        "darky-display-read-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("wayland-test");
    let listener = UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let config = DisplayConfig::new(&socket, 32, 24);
    let (wake_read, _wake_write) = super::wake::make_pipe().unwrap();
    let (control_tx, control_rx) = mpsc::channel();
    drop(control_tx);
    let frames = Arc::new(crate::frame::FrameStore::new(32, 24));
    let clients_shared = Arc::new(AtomicUsize::new(0));
    let state = ServerState::new(
        listener,
        config,
        frames,
        control_rx,
        wake_read,
        clients_shared,
    );
    (state, dir)
}

fn add_client(state: &mut ServerState, cid: u64) -> UnixStream {
    let (server, peer) = UnixStream::pair().unwrap();
    server.set_nonblocking(true).unwrap();
    let mut client = super::client::Client::new(server);
    client
        .objects
        .insert(1, super::protocol::Object::Display);
    state.clients.insert(cid, client);
    peer
}
