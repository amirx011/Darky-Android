use super::*;

pub(super) fn write_wake(fd: &OwnedFd) {
    let byte = [1u8; 1];
    // SAFETY: `fd` is the write end of a non-blocking pipe owned by `Shared`
    // and `byte` is a valid one-byte buffer.
    let _ = unsafe { libc::write(fd.as_raw_fd(), byte.as_ptr().cast(), 1) };
}

pub(super) fn make_pipe() -> Result<(OwnedFd, OwnedFd), String> {
    let mut fds = [0i32; 2];
    // SAFETY: `fds` is a writable array of two integers; pipe2 fills both on
    // success. O_CLOEXEC avoids leaking the pipe into guest child processes.
    let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) };
    if rc != 0 {
        return Err(format!("pipe2 failed: {}", io::Error::last_os_error()));
    }
    Ok((shm::own_fd(fds[0]), shm::own_fd(fds[1])))
}

impl ServerState {
    pub(super) fn run(&mut self) {
        loop {
            if self.drain_controls() {
                break;
            }
            let mut pollfds: Vec<libc::pollfd> = Vec::with_capacity(2 + self.clients.len());
            pollfds.push(libc::pollfd {
                fd: self.listener.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            pollfds.push(libc::pollfd {
                fd: self.wake_read.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            let mut client_order: Vec<u64> = self.clients.keys().copied().collect();
            client_order.sort_unstable();
            for &cid in &client_order {
                if let Some(client) = self.clients.get(&cid) {
                    let mut events = libc::POLLIN;
                    if client.has_pending_writes() {
                        events |= libc::POLLOUT;
                    }
                    pollfds.push(libc::pollfd {
                        fd: client.stream.as_raw_fd(),
                        events,
                        revents: 0,
                    });
                }
            }
            // SAFETY: `pollfds` is a valid mutable slice of pollfd values.
            let ready = unsafe { libc::poll(pollfds.as_mut_ptr(), pollfds.len() as libc::nfds_t, -1) };
            if ready < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                log_error(&format!("poll failed: {err}"));
                break;
            }
            if pollfds[0].revents & libc::POLLIN != 0 {
                self.accept_clients();
            }
            if pollfds[1].revents & libc::POLLIN != 0 {
                let mut buf = [0u8; 256];
                loop {
                    // SAFETY: `wake_read` is the pipe read end and `buf` is a
                    // valid writable buffer.
                    let n = unsafe {
                        libc::read(
                            self.wake_read.as_raw_fd(),
                            buf.as_mut_ptr().cast(),
                            buf.len(),
                        )
                    };
                    if n <= 0 {
                        break;
                    }
                }
                if self.drain_controls() {
                    break;
                }
            }
            let mut to_read = Vec::new();
            for (index, &cid) in client_order.iter().enumerate() {
                let Some(pollfd) = pollfds.get(index + 2) else {
                    break;
                };
                if pollfd.revents == 0 {
                    continue;
                }
                if pollfd.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
                    to_read.push(cid);
                } else if pollfd.revents & libc::POLLOUT != 0 {
                    if let Some(client) = self.clients.get_mut(&cid) {
                        if client.flush().is_err() {
                            self.drop_client(cid);
                        }
                    }
                }
            }
            for cid in to_read {
                self.read_client(cid);
            }
            self.flush_all();
        }
        // Best-effort cleanup of all client sockets.
        let ids: Vec<u64> = self.clients.keys().copied().collect();
        for cid in ids {
            self.drop_client(cid);
        }
    }
}
