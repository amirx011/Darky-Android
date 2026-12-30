    use super::*;

    fn frame(bytes: usize) -> AnimationFrame {
        AnimationFrame {
            pixels: vec![0; bytes],
            gap_ms: 100,
            x: 0,
            y: 0,
            w: 1,
            h: 1,
            compose_mode: 0,
        }
    }

    fn image(id: u32, pixels: usize, root: Option<usize>, frames: &[usize]) -> Image {
        Image {
            id,
            width: 1,
            height: 1,
            generation: 1,
            pixels: vec![0; pixels],
            frames: frames.iter().map(|&bytes| frame(bytes)).collect(),
            anim_state: AnimState::Stopped,
            root_pixels: root.map(|bytes| vec![0; bytes]),
            root_gap_ms: 100,
            displayed_frame: 0,
            loading_next_tick: None,
        }
    }

    #[test]
    fn total_image_bytes_counts_pixels_root_and_animation_frames() {
        let first = image(1, 10, Some(20), &[30, 40]);
        assert_eq!(first.total_bytes(), 100);
        let second = image(2, 5, None, &[7]);
        assert_eq!(second.total_bytes(), 12);

        let mut graphics = KittyGraphics::new();
        graphics.images.insert(1, first);
        graphics.images.insert(2, second);
        assert_eq!(graphics.total_image_bytes(None), 112);
        assert_eq!(graphics.total_image_bytes(Some(1)), 12);
        assert_eq!(graphics.total_image_bytes(Some(2)), 100);
    }

    #[test]
    fn animation_frame_quota_rejects_frames_over_the_total_cap() {
        // Without eviction, a frame that pushes the store past MAX_TOTAL_BYTES
        // must be rejected.
        assert!(frame_quota_exceeded(MAX_TOTAL_BYTES - 10, 0, 11));
        assert!(frame_quota_exceeded(0, 0, MAX_IMAGE_BYTES + 1));
        assert!(!frame_quota_exceeded(MAX_TOTAL_BYTES - 10, 0, 10));
        // When the animation ring is full, the evicted oldest frame is removed
        // before the new frame is admitted.
        assert!(!frame_quota_exceeded(MAX_TOTAL_BYTES, 64, 64));
        assert!(frame_quota_exceeded(MAX_TOTAL_BYTES, 64, 65));
        assert_eq!(
            frame_quota_error(MAX_TOTAL_BYTES - 10, 0, 11),
            Some("ENOSPC:frame quota exceeded")
        );
        assert_eq!(frame_quota_error(MAX_TOTAL_BYTES - 10, 0, 10), None);
    }

    #[test]
    fn placement_reply_with_id_and_placement_does_not_duplicate_image_id() {
        let mut graphics = KittyGraphics::new();
        graphics.handle_apc(
            b"Ga=t,f=24,s=2,v=1,i=1;/wAAAP8A",
            (0, 0),
            0,
            (10, 10),
            false,
        );
        graphics.responses.clear();
        graphics.handle_apc(b"Ga=p,i=1,p=2;", (0, 0), 0, (10, 10), false);
        assert_eq!(graphics.responses.concat(), b"\x1b_Gi=1,p=2;OK\x1b\\");
    }

    #[test]
    fn chunked_quiet_mode_from_first_chunk_suppresses_reply() {
        let mut graphics = KittyGraphics::new();
        graphics.handle_apc(b"Ga=q,i=1,q=1,m=1;", (0, 0), 0, (10, 10), false);
        assert!(graphics.responses.is_empty());
        graphics.handle_apc(b"Gm=0;", (0, 0), 0, (10, 10), false);
        assert!(
            graphics.responses.is_empty(),
            "quiet=1 from first chunk should suppress final OK reply"
        );
    }

    fn unique_temp_entry(tag: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "darky-kitty-{}-{}-{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        path
    }

    fn encoded(path: &Path) -> String {
        STANDARD.encode(path.to_string_lossy().as_bytes())
    }

    #[cfg_attr(miri, ignore)]
    #[test]
    fn kitty_temp_payload_requires_marker_in_last_component_and_temp_root() {
        let dir = unique_temp_entry("tty-graphics-protocol-dir");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("payload.bin");
        fs::write(&file, [1u8, 2, 3]).unwrap();
        // Marker only in a parent directory name is not enough.
        assert_eq!(
            load_external_payload("t", &encoded(&file), None, 0, None),
            Err("EPERM:temp file must contain tty-graphics-protocol")
        );
        assert!(file.exists());

        let outside = Path::new("/root/tty-graphics-protocol-outside");
        assert_eq!(
            load_external_payload("t", &encoded(outside), None, 0, None),
            Err("EPERM:path not allowed")
        );
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join("tty-graphics-protocol-home"));
        if let Some(home) = home {
            assert_eq!(
                load_external_payload("t", &encoded(&home), None, 0, None),
                Err("EPERM:path not allowed")
            );
        }
        let _ = fs::remove_dir_all(&dir);

        let ok = unique_temp_entry("tty-graphics-protocol-ok");
        fs::write(&ok, [4u8, 5, 6]).unwrap();
        assert_eq!(
            load_external_payload("t", &encoded(&ok), None, 0, None),
            Ok(vec![4, 5, 6])
        );
        assert!(!ok.exists());
    }

    #[cfg(unix)]
    #[cfg_attr(miri, ignore)]
    #[test]
    fn kitty_temp_payload_rejects_symlink_without_deleting_target() {
        let target = unique_temp_entry("symlink-target");
        let link = unique_temp_entry("tty-graphics-protocol-link");
        fs::write(&target, [9u8, 8, 7]).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(
            load_external_payload("t", &encoded(&link), None, 0, None),
            Err("EPERM:symlinks not allowed")
        );
        assert!(target.exists(), "symlink target must never be removed");
        assert!(fs::symlink_metadata(&link).is_ok());
        let _ = fs::remove_file(&target);
        let _ = fs::remove_file(&link);
    }

    #[cfg_attr(miri, ignore)]
    #[test]
    fn kitty_regular_payload_rejects_hidden_paths_before_existence_check() {
        let hidden_missing = std::env::temp_dir().join(".darky-kitty-hidden-missing");
        assert_eq!(
            load_external_payload("f", &encoded(&hidden_missing), None, 0, None),
            Err("EPERM:path not allowed")
        );
        let visible_missing = unique_temp_entry("missing");
        assert_eq!(
            load_external_payload("f", &encoded(&visible_missing), None, 0, None),
            Err("ENOENT:file not found")
        );

        let hidden_dir = unique_temp_entry("hidden-dir");
        fs::create_dir_all(&hidden_dir).unwrap();
        let hidden_file = hidden_dir.join(".secret");
        fs::write(&hidden_file, [1u8]).unwrap();
        assert_eq!(
            load_external_payload("f", &encoded(&hidden_file), None, 0, None),
            Err("EPERM:path not allowed")
        );
        assert!(hidden_file.exists());
        let _ = fs::remove_dir_all(&hidden_dir);

        // Existing and non-existing paths outside allowlisted roots get the
        // same uniform EPERM before any size or existence oracle.
        let outside_existing = Path::new("/etc/hosts");
        let outside_missing = Path::new("/etc/darky-definitely-missing");
        assert_eq!(
            load_external_payload("f", &encoded(outside_existing), None, 0, None),
            Err("EPERM:path not allowed")
        );
        assert_eq!(
            load_external_payload("f", &encoded(outside_missing), None, 0, None),
            Err("EPERM:path not allowed")
        );
        let traversal = Path::new("/tmp/../etc/passwd");
        assert_eq!(
            load_external_payload("f", &encoded(traversal), None, 0, None),
            Err("EPERM:path not allowed")
        );
    }
