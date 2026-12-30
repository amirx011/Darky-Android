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
