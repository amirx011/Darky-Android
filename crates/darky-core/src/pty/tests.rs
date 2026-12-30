    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn spawns_shell_streams_output_and_accepts_input() {
        let manager = PtyManager::new();
        let (tx, rx) = mpsc::channel();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                None,
                Vec::new(),
                80,
                24,
                640,
                384,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn shell");
        manager.write(id, "printf 'DARKY_PTY_OK\\n'\n").unwrap();
        manager.resize(id, 100, 30, 800, 480).unwrap();

        let mut output = String::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline && !output.contains("DARKY_PTY_OK") {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(PtyEvent::Data { data }) => {
                    output.push_str(&String::from_utf8_lossy(&data));
                }
                Ok(PtyEvent::Exit { .. }) => break,
                Ok(PtyEvent::Error { .. }) => {}
                Err(_) => {}
            }
        }
        assert!(output.contains("DARKY_PTY_OK"), "got: {output:?}");
        manager.write(id, "exit 0\n").unwrap();
        manager.close(id).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn tracks_shell_working_directory() {
        let dir = std::env::temp_dir().join(format!("darky-cwd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let manager = PtyManager::new();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                Some(dir.to_string_lossy().into_owned()),
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                |_| {},
            )
            .expect("spawn shell");
        let initial = manager.cwd(id).expect("initial cwd");
        assert_eq!(
            std::fs::canonicalize(initial).unwrap(),
            std::fs::canonicalize(&dir).unwrap()
        );
        manager.write(id, "cd /tmp\n").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut current = String::new();
        while std::time::Instant::now() < deadline {
            current = manager.cwd(id).unwrap();
            if current == "/tmp" || current == "/private/tmp" {
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
        assert_eq!(current, "/tmp");
        manager.close(id).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pty_normal_exit_does_not_emit_eio_error() {
        let manager = PtyManager::new();
        let (tx, rx) = mpsc::channel();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn shell");
        manager.write(id, "exit 0\n").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut errors = 0usize;
        let mut exited = false;
        while Instant::now() < deadline && !exited {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(PtyEvent::Error { .. }) => errors += 1,
                Ok(PtyEvent::Exit { .. }) => exited = true,
                _ => {}
            }
        }
        assert!(exited, "shell did not exit");
        assert_eq!(errors, 0);
        manager.close(id).unwrap();
    }

    #[test]
    fn pty_reap_after_exit_code_does_not_signal() {
        let manager = PtyManager::new();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                |_| {},
            )
            .expect("spawn shell");
        manager.write(id, "exit 0\n").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut code = None;
        while Instant::now() < deadline {
            code = manager.exit_code(id);
            if code.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(code, Some(0));
        {
            let sessions = manager.sessions.lock().unwrap();
            let session = sessions.get(&id).expect("session retained");
            assert!(session.reaped);
            assert!(session.pid.is_none());
        }
        manager.close(id).unwrap();
    }

    #[test]
    fn pty_missing_cwd_falls_back_cleanly() {
        let dir = std::env::temp_dir().join(format!("darky-missing-cwd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let gone = dir.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        std::fs::remove_dir(&gone).unwrap();
        let manager = PtyManager::new();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                Some(gone.to_string_lossy().into_owned()),
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                |_| {},
            )
            .expect("spawn with missing cwd");
        let cwd = manager.cwd(id).unwrap();
        assert!(
            std::path::Path::new(&cwd).is_dir(),
            "cwd not a directory: {cwd}"
        );
        manager.close(id).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pty_close_all_reaps_multiple_sessions_in_parallel() {
        let manager = PtyManager::new();
        let mut ready = Vec::new();
        for _ in 0..4 {
            let (tx, rx) = mpsc::channel();
            let id = manager
                .spawn(
                    Some("/bin/sh".to_string()),
                    None,
                    None,
                    Vec::new(),
                    80,
                    24,
                    0,
                    0,
                    false,
                    move |event| {
                        if let PtyEvent::Data { data } = event {
                            if String::from_utf8_lossy(&data).contains("DARKY_READY") {
                                let _ = tx.send(());
                            }
                        }
                    },
                )
                .expect("spawn shell");
            manager
                .write(
                    id,
                    "trap '' HUP; printf 'DARKY_READY\\n'; while :; do :; done\n",
                )
                .unwrap();
            ready.push(rx);
        }
        for rx in ready {
            rx.recv_timeout(Duration::from_secs(3))
                .expect("shell did not install HUP trap");
        }
        let started = Instant::now();
        manager.close_all();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(900),
            "close_all took {elapsed:?}; sessions were reaped sequentially"
        );
    }
    #[test]
    fn close_all_does_not_deadlock_when_child_ignores_eof() {
        let manager = PtyManager::new();
        let (tx, rx) = mpsc::channel();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn shell");
        manager
            .write(
                id,
                "trap '' HUP; printf 'DARKY_IGNORE_EOF\\n'; while :; do :; done\n",
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut ready = false;
        while Instant::now() < deadline && !ready {
            if let Ok(PtyEvent::Data { data }) = rx.recv_timeout(Duration::from_millis(200)) {
                ready = String::from_utf8_lossy(&data).contains("DARKY_IGNORE_EOF");
            }
        }
        assert!(ready, "shell did not become ready");
        let started = Instant::now();
        manager.close_all();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(1100),
            "close_all took {elapsed:?}; reader held the child mutex across wait"
        );
        let exit_deadline = Instant::now() + Duration::from_secs(2);
        let mut exited = false;
        while Instant::now() < exit_deadline && !exited {
            if let Ok(PtyEvent::Exit { .. }) = rx.recv_timeout(Duration::from_millis(100)) {
                exited = true;
            }
        }
        assert!(exited, "reader thread did not report exit after SIGKILL");
    }

    #[test]
    fn timezone_id_normalisation_handles_iana_and_fixed_offsets() {
        assert_eq!(
            normalize_timezone_id("Asia/Tehran").as_deref(),
            Some("Asia/Tehran")
        );
        assert_eq!(
            normalize_timezone_id("GMT+03:30").as_deref(),
            Some("<+0330>-03:30")
        );
        assert_eq!(
            normalize_timezone_id("GMT-05:00").as_deref(),
            Some("<-0500>+05:00")
        );
        assert_eq!(normalize_timezone_id("UTC").as_deref(), Some("UTC"));
        assert_eq!(
            normalize_timezone_id("UTC+0330").as_deref(),
            Some("<+0330>-03:30")
        );
        assert_eq!(normalize_timezone_id("../etc/passwd"), None);
        assert_eq!(normalize_timezone_id(""), None);
        assert_eq!(normalize_timezone_id("GMT+bad"), None);
    }
    #[test]
    fn android_guest_env_exports_browser_helper_for_oauth_flows() {
        let env = android_guest_env("darky-256color", "15;0", "/bin/bash");
        let browser = env
            .iter()
            .find(|(key, _)| key == "BROWSER")
            .map(|(_, value)| value.as_str());
        assert_eq!(browser, Some("/usr/local/bin/darky-open-url"));
        let values: Vec<&str> = env.iter().map(|(_, value)| value.as_str()).collect();
        assert_eq!(
            values
                .iter()
                .filter(|value| **value == "/usr/local/bin/darky-open-url")
                .count(),
            1
        );
    }

    #[test]
    fn android_guest_env_exports_display_socket_when_enabled() {
        set_android_display_enabled(false);
        set_android_xwayland_enabled(false);
        let env = android_guest_env("darky-256color", "15;0", "/bin/bash");
        assert!(!env.iter().any(|(key, _)| key == "WAYLAND_DISPLAY"));
        assert!(!env.iter().any(|(key, _)| key == "DISPLAY"));

        set_android_display_enabled(true);
        let env = android_guest_env("darky-256color", "15;0", "/bin/bash");
        fn lookup<'a>(env: &'a [(String, String)], key: &str) -> Option<&'a str> {
            env.iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
        }
        assert_eq!(lookup(&env, "XDG_RUNTIME_DIR"), Some("/run/darky"));
        assert_eq!(lookup(&env, "WAYLAND_DISPLAY"), Some("wayland-0"));
        assert_eq!(lookup(&env, "DISPLAY"), None);

        set_android_xwayland_enabled(true);
        let env = android_guest_env("darky-256color", "15;0", "/bin/bash");
        assert_eq!(lookup(&env, "DISPLAY"), Some(":0"));
        assert_eq!(lookup(&env, "XAUTHORITY"), Some("/run/darky/Xauthority"));

        set_android_xwayland_enabled(false);
        set_android_display_enabled(false);
        let env = android_guest_env("darky-256color", "15;0", "/bin/bash");
        assert_eq!(lookup(&env, "DISPLAY"), None);
    }

    #[test]
    fn default_cwd_requires_storage_access() {
        assert_eq!(default_guest_cwd(true, true), GUEST_STORAGE);
        assert_eq!(default_guest_cwd(false, true), GUEST_HOME);
        assert_eq!(default_guest_cwd(true, false), GUEST_HOME);
        assert_eq!(default_guest_cwd(false, false), GUEST_HOME);
    }

    #[test]
    fn storage_access_flag_updates_atomically() {
        set_android_storage_access(true);
        assert!(android_storage_access());
        set_android_storage_access(false);
        assert!(!android_storage_access());
    }

    #[test]
    fn normalize_guest_path_resolves_dot_components() {
        assert_eq!(normalize_guest_path("/root/../usr/bin/ls"), "/usr/bin/ls");
        assert_eq!(normalize_guest_path("/root/../../"), "/");
        assert_eq!(normalize_guest_path("/root/./a//b/"), "/root/a/b");
        assert_eq!(normalize_guest_path("relative/../x"), "x");
        assert_eq!(normalize_guest_path("/../.."), "/");
    }

    #[test]
    fn canonical_android_data_path_maps_user_zero_alias() {
        assert_eq!(
            canonical_android_data_path(Path::new("/data/user/0/dev.darky.darky/files/rootfs")),
            PathBuf::from("/data/data/dev.darky.darky/files/rootfs")
        );
        assert_eq!(
            canonical_android_data_path(Path::new("/data/data/dev.darky.darky/files/tmp")),
            PathBuf::from("/data/data/dev.darky.darky/files/tmp")
        );
        assert_eq!(
            canonical_android_data_path(Path::new("/tmp/other")),
            PathBuf::from("/tmp/other")
        );
    }

    #[test]
    fn write_bytes_handles_large_queued_input_without_drops() {
        let manager = PtyManager::new();
        let (tx, rx) = mpsc::channel();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                Some(vec![
                    "/bin/sh".to_string(),
                    "-c".to_string(),
                    "stty raw -echo; printf 'READY\\n'; sleep 1; head -c 4000 | wc -c".to_string(),
                ]),
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn reader command");

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut output = String::new();
        while Instant::now() < deadline && !output.contains("READY") {
            if let Ok(PtyEvent::Data { data }) = rx.recv_timeout(Duration::from_millis(200)) {
                output.push_str(&String::from_utf8_lossy(&data));
            }
        }
        assert!(output.contains("READY"), "got: {output:?}");
        for _ in 0..2000 {
            manager
                .write_bytes_blocking(id, b"ab")
                .expect("queue input");
        }
        while Instant::now() < deadline && !output.contains("4000") {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(PtyEvent::Data { data }) => {
                    output.push_str(&String::from_utf8_lossy(&data));
                }
                Ok(PtyEvent::Exit { .. }) if output.contains("4000") => break,
                _ => {}
            }
        }
        assert!(output.contains("4000"), "bytes dropped, got: {output:?}");
        manager.close(id).unwrap();
    }

    #[test]
    fn exit_event_reports_child_exit_code() {
        let manager = PtyManager::new();
        let (tx, rx) = mpsc::channel();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                Some(vec![
                    "/bin/sh".to_string(),
                    "-c".to_string(),
                    "exit 7".to_string(),
                ]),
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn exiting command");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut code = None;
        while Instant::now() < deadline {
            if let Ok(PtyEvent::Exit { code: exit_code }) =
                rx.recv_timeout(Duration::from_millis(200))
            {
                code = exit_code;
                break;
            }
        }
        assert_eq!(code, Some(7));
        manager.close(id).unwrap();
    }

    #[test]
    fn guest_to_host_passes_through_android_bound_roots() {
        for path in [
            "/sdcard/DCIM/photo.jpg",
            "/storage/emulated/0/Download/report.pdf",
            "/mnt/media_rw/usb/file.txt",
            "/system/etc/hosts",
            "/apex/com.android.runtime/bin/linker",
            "/vendor/etc/fstab",
            "/product/app/foo.apk",
            "/system_ext/lib64/libfoo.so",
            "/odm/etc/build.prop",
        ] {
            assert_eq!(guest_to_host(path), PathBuf::from(path), "path: {path}");
        }
    }

    #[test]
    fn pty_enables_utf8_input_discipline() {
        let manager = PtyManager::new();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                |_| {},
            )
            .expect("spawn shell");
        assert!(
            manager.utf8_input_enabled(id),
            "PTY c_iflag must include IUTF8"
        );
        manager.close(id).unwrap();
    }

    #[cfg(target_os = "linux")]
    fn pid_is_running(pid: u32) -> bool {
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        let Some((_, tail)) = stat.rsplit_once(')') else {
            return false;
        };
        let state = tail.split_whitespace().next().unwrap_or("Z");
        state != "Z"
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn pty_close_kills_hup_ignoring_foreground_job_without_blocking() {
        let manager = PtyManager::new();
        let pid_file = std::env::temp_dir().join(format!(
            "darky-pty-job-{}-{}.pid",
            std::process::id(),
            manager.next_id.load(Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&pid_file);
        let (tx, rx) = mpsc::channel();
        let id = manager
            .spawn(
                Some("/bin/sh".to_string()),
                None,
                None,
                Vec::new(),
                80,
                24,
                0,
                0,
                false,
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .expect("spawn shell");
        let command = format!(
            "trap '' HUP; setsid sh -c 'trap \"\" HUP; printf \"%s\\n\" $$ > {}; while :; do :; done' >/dev/null 2>&1 & printf 'DARKY_HUP_READY\\n'; while :; do :; done\n",
            pid_file.display()
        );
        manager.write(id, &command).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut ready = false;
        let mut child_pid = None;
        while Instant::now() < deadline && (!ready || child_pid.is_none()) {
            if let Ok(PtyEvent::Data { data }) = rx.recv_timeout(Duration::from_millis(100)) {
                if String::from_utf8_lossy(&data).contains("DARKY_HUP_READY") {
                    ready = true;
                }
            }
            if child_pid.is_none() {
                child_pid = std::fs::read_to_string(&pid_file)
                    .ok()
                    .and_then(|raw| raw.trim().parse::<u32>().ok());
            }
        }
        assert!(ready, "shell did not become ready");
        let child_pid = child_pid.expect("setsid child pid file not written");
        assert!(
            pid_is_running(child_pid),
            "detached HUP-ignoring child should be running"
        );

        let started = Instant::now();
        manager.close(id).unwrap();
        let close_elapsed = started.elapsed();
        assert!(
            close_elapsed < Duration::from_millis(250),
            "close() blocked for {close_elapsed:?}"
        );

        let exit_deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < exit_deadline && pid_is_running(child_pid) {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            !pid_is_running(child_pid),
            "detached HUP-ignoring job {child_pid} survived close()"
        );
        let _ = std::fs::remove_file(&pid_file);
    }

    #[test]
    fn writer_queue_reports_backpressure_and_blocking_write_waits() {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(WRITER_QUEUE_CHUNKS);
        let queue = WriteQueue {
            sender: tx,
            budget: WriteBudget::new(),
        };
        for _ in 0..WRITER_QUEUE_CHUNKS {
            queue.try_write(b"x").expect("queue accepts chunk");
        }
        let err = queue.try_write(b"x").expect_err("full queue rejects");
        assert!(err.contains("full"), "unexpected error: {err}");

        let blocking = queue.clone();
        let handle = thread::spawn(move || blocking.write_blocking(b"late"));
        thread::sleep(Duration::from_millis(30));
        assert!(!handle.is_finished(), "blocking write should wait for room");
        assert_eq!(rx.recv().expect("drain chunk"), b"x");
        handle.join().expect("join writer").expect("blocking write");
        assert!(rx.try_recv().is_ok());
    }

    #[test]
    fn write_budget_enforces_byte_cap_and_close_wakes_blocked_writers() {
        let budget = WriteBudget::new();
        assert!(budget.try_reserve(WRITER_QUEUE_MAX_BYTES));
        assert!(!budget.try_reserve(1));
        let waiter = Arc::clone(&budget);
        let handle = thread::spawn(move || waiter.reserve_blocking(64));
        thread::sleep(Duration::from_millis(20));
        assert!(!handle.is_finished());
        budget.release(WRITER_QUEUE_MAX_BYTES);
        assert!(handle.join().expect("join waiter"));
        // The waiter's 64-byte reservation is still held; closing must wake
        // any future blocked writers instead of deadlocking.
        budget.close();
        assert!(!budget.try_reserve(0));
        let waiter = Arc::clone(&budget);
        let handle = thread::spawn(move || waiter.reserve_blocking(1));
        assert!(!handle.join().expect("join blocked waiter"));
        budget.release(64);
    }

    #[cfg(unix)]
    #[test]
    fn background_child_termination_reaps_process_group() {
        use std::os::unix::process::CommandExt;
        use std::process::Command;
        let pid_file =
            std::env::temp_dir().join(format!("darky-bg-child-{}.pid", std::process::id()));
        let _ = std::fs::remove_file(&pid_file);
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("sleep 30 & echo $! > {}; wait", pid_file.display()))
            .process_group(0)
            .spawn()
            .expect("spawn test child");
        let pid = child.id();
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut sleep_pid = None;
        while Instant::now() < deadline && sleep_pid.is_none() {
            sleep_pid = std::fs::read_to_string(&pid_file)
                .ok()
                .and_then(|raw| raw.trim().parse::<u32>().ok());
            if sleep_pid.is_none() {
                thread::sleep(Duration::from_millis(10));
            }
        }
        let sleep_pid = sleep_pid.expect("child pid file was not written");
        terminate_android_guest_background(&mut child);
        assert!(child.try_wait().expect("try_wait").is_some());
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline && pid_is_running(sleep_pid) {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !pid_is_running(sleep_pid),
            "process-group child {sleep_pid} survived termination of {pid}"
        );
        let _ = std::fs::remove_file(&pid_file);
    }
