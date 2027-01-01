use super::*;
use super::protocol::*;

const MAX_CLIENT_READ_BUF: usize = 4 * 1024 * 1024;
const MAX_CLIENT_FD_QUEUE: usize = 128;

pub(super) struct OutMessage {
    pub(super) data: Vec<u8>,
    pub(super) offset: usize,
    pub(super) fds: Vec<OwnedFd>,
    pub(super) fds_sent: bool,
}

pub(super) struct Client {
    pub(super) stream: UnixStream,
    pub(super) read_buf: Vec<u8>,
    pub(super) fd_queue: VecDeque<OwnedFd>,
    pub(super) out: VecDeque<OutMessage>,
    pub(super) objects: HashMap<u32, Object>,
    pub(super) next_server_id: u32,
}

impl Client {
    pub(super) fn new(stream: UnixStream) -> Self {
        Self {
            stream,
            read_buf: Vec::new(),
            fd_queue: VecDeque::new(),
            out: VecDeque::new(),
            objects: HashMap::new(),
            next_server_id: SERVER_ID_START,
        }
    }

    pub(super) fn alloc_server_id(&mut self) -> u32 {
        let mut id = self.next_server_id;
        for _ in 0..1024 {
            if !self.objects.contains_key(&id) && id >= SERVER_ID_START {
                self.next_server_id = id.wrapping_add(1);
                if self.next_server_id < SERVER_ID_START {
                    self.next_server_id = SERVER_ID_START;
                }
                return id;
            }
            id = id.wrapping_add(1);
        }
        self.next_server_id
    }

    pub(super) fn queue(&mut self, data: Vec<u8>, fds: Vec<OwnedFd>) {
        self.out.push_back(OutMessage {
            data,
            offset: 0,
            fds,
            fds_sent: false,
        });
    }

    pub(super) fn flush(&mut self) -> io::Result<()> {
        loop {
            if self.out.front().is_some_and(|m| m.offset >= m.data.len()) {
                self.out.pop_front();
                continue;
            }
            let Some(msg) = self.out.front_mut() else {
                break;
            };
            let send_fds: Vec<RawFd> = if msg.fds_sent {
                Vec::new()
            } else {
                msg.fds.iter().map(|fd| fd.as_raw_fd()).collect()
            };
            let fd = self.stream.as_raw_fd();
            let result = shm::send_with_fds(
                fd,
                &msg.data[msg.offset..],
                &send_fds,
                libc::MSG_NOSIGNAL | libc::MSG_DONTWAIT,
            );
            match result {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "short wayland event write",
                    ))
                }
                Ok(written) => {
                    msg.offset += written;
                    if !send_fds.is_empty() {
                        msg.fds_sent = true;
                        // Kernel duplicated the fds; close our references.
                        msg.fds.clear();
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    pub(super) fn has_pending_writes(&self) -> bool {
        self.out
            .front()
            .is_some_and(|msg| msg.offset < msg.data.len())
    }
}

impl ServerState {
    pub(super) fn client_send(&mut self, client_id: u64, object_id: u32, opcode: u16, writer: ArgWriter) {
        let data = wire::encode_message(object_id, opcode, writer.bytes());
        if let Some(client) = self.clients.get_mut(&client_id) {
            client.queue(data, Vec::new());
        }
    }

    pub(super) fn client_send_fds(
        &mut self,
        client_id: u64,
        object_id: u32,
        opcode: u16,
        writer: ArgWriter,
        fds: Vec<OwnedFd>,
    ) {
        let data = wire::encode_message(object_id, opcode, writer.bytes());
        if let Some(client) = self.clients.get_mut(&client_id) {
            client.queue(data, fds);
        }
    }

    pub(super) fn flush_all(&mut self) {
        let mut dead = Vec::new();
        for (&cid, client) in self.clients.iter_mut() {
            if client.flush().is_err() {
                dead.push(cid);
            }
        }
        for cid in dead {
            self.drop_client(cid);
        }
    }

    pub(super) fn drop_client(&mut self, cid: u64) {
        if let Some(client) = self.clients.remove(&cid) {
            let surfaces: Vec<u32> = self
                .surfaces
                .iter()
                .filter(|(_, surface)| surface.owner_client == cid)
                .map(|(&id, _)| id)
                .collect();
            for surface_id in surfaces {
                self.remove_surface(surface_id);
            }
            if self.clipboard.guest_selection.as_ref().is_some_and(|sel| sel.client_id == cid) {
                self.clipboard.guest_selection = None;
            }
            drop(client);
        }
        self.clients_shared.store(self.clients.len(), Ordering::Release);
    }

    pub(super) fn protocol_error(&mut self, cid: u64, object_id: u32, message: String) {
        let mut w = ArgWriter::new();
        w.u32(object_id).u32(1).string(&message);
        let data = wire::encode_message(1, 0, w.bytes());
        if let Some(client) = self.clients.get_mut(&cid) {
            client.queue(data, Vec::new());
            let _ = client.flush();
        }
    }

    pub(super) fn accept_clients(&mut self) {
        loop {
            match self.listener.accept() {
                Ok((stream, _addr)) => {
                    if stream.set_nonblocking(true).is_err() {
                        continue;
                    }
                    let cid = self.next_client_id;
                    self.next_client_id = self.next_client_id.wrapping_add(1).max(1);
                    let mut client = Client::new(stream);
                    client.objects.insert(1, Object::Display);
                    self.clients.insert(cid, client);
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => {
                    log_error(&format!("accept failed: {err}"));
                    break;
                }
            }
        }
        self.clients_shared.store(self.clients.len(), Ordering::Release);
    }

    /// Drain queued control messages. Returns `true` when the server should
    /// stop.
    pub(super) fn drain_controls(&mut self) -> bool {
        loop {
            match self.control_rx.try_recv() {
                Ok(Control::Stop) => return true,
                Ok(Control::Presented) => self.on_presented(),
                Ok(Control::Input(input)) => self.apply_input(input),
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => return true,
            }
        }
    }

    pub(super) fn on_presented(&mut self) {
        self.frames.mark_presented();
        let callbacks = std::mem::take(&mut self.pending_present_callbacks);
        let time = self.now_ms();
        for (cid, callback_obj) in callbacks {
            let mut w = ArgWriter::new();
            w.u32(time);
            self.client_send(cid, callback_obj, 0, w);
            let exists = self
                .clients
                .get_mut(&cid)
                .is_some_and(|client| client.objects.remove(&callback_obj).is_some());
            if exists {
                let mut w = ArgWriter::new();
                w.u32(callback_obj);
                self.client_send(cid, 1, 1, w);
            }
        }
        let feedbacks = std::mem::take(&mut self.pending_presentation_feedback);
        let (sec_hi, sec_lo, nsec) = monotonic_time();
        for (cid, feedback_obj, surface_id) in feedbacks {
            if self.surfaces.contains_key(&surface_id) {
                let mut w = ArgWriter::new();
                w.u32(sec_hi)
                    .u32(sec_lo)
                    .u32(nsec)
                    .u32(16_666_667)
                    .u32(0)
                    .u32(0)
                    .u32(0);
                self.client_send(cid, feedback_obj, 1, w);
            } else {
                self.client_send(cid, feedback_obj, 2, ArgWriter::new());
            }
            let exists = self
                .clients
                .get_mut(&cid)
                .is_some_and(|client| client.objects.remove(&feedback_obj).is_some());
            if exists {
                let mut w = ArgWriter::new();
                w.u32(feedback_obj);
                self.client_send(cid, 1, 1, w);
            }
        }
        self.flush_all();
    }

    pub(super) fn read_client(&mut self, cid: u64) {
        let Some(fd) = self.clients.get(&cid).map(|c| c.stream.as_raw_fd()) else {
            return;
        };
        let mut closed = false;
        let mut limit_error = None;
        loop {
            let mut buf = [0u8; 65536];
            match shm::recv_with_fds(fd, &mut buf, libc::MSG_DONTWAIT) {
                Ok((0, _)) => {
                    closed = true;
                    break;
                }
                Ok((n, received)) => {
                    let Some(client) = self.clients.get_mut(&cid) else {
                        return;
                    };
                    client.read_buf.extend_from_slice(&buf[..n]);
                    for raw in received {
                        client.fd_queue.push_back(shm::own_fd(raw));
                    }
                    if !self.process_client_messages(cid) {
                        self.drop_client(cid);
                        return;
                    }
                    let Some(client) = self.clients.get(&cid) else {
                        return;
                    };
                    if client.read_buf.len() > MAX_CLIENT_READ_BUF {
                        limit_error = Some(format!(
                            "client read buffer exceeded {MAX_CLIENT_READ_BUF} bytes"
                        ));
                        break;
                    }
                    if client.fd_queue.len() > MAX_CLIENT_FD_QUEUE {
                        limit_error = Some(format!(
                            "client fd queue exceeded {MAX_CLIENT_FD_QUEUE} descriptors"
                        ));
                        break;
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    closed = true;
                    break;
                }
            }
        }
        if let Some(message) = limit_error {
            self.protocol_error(cid, 1, message);
            self.drop_client(cid);
            return;
        }
        if closed {
            self.drop_client(cid);
        }
    }

    pub(super) fn message_needs_fd(&self, cid: u64, object_id: u32, opcode: u16) -> bool {
        let Some(client) = self.clients.get(&cid) else {
            return false;
        };
        match client.objects.get(&object_id) {
            Some(Object::Shm) if opcode == 0 => true,
            Some(Object::DataOffer { .. }) if opcode == 1 => true,
            _ => false,
        }
    }

    pub(super) fn process_client_messages(&mut self, cid: u64) -> bool {
        loop {
            let Some((msg, consumed)) = (match self.clients.get(&cid) {
                Some(client) => match wire::decode_message(&client.read_buf) {
                    Ok(Some((msg, consumed))) => Some((msg, consumed)),
                    Ok(None) => None,
                    Err(err) => {
                        self.protocol_error(cid, 1, err);
                        return false;
                    }
                },
                None => return false,
            }) else {
                return true;
            };
            let needs_fd = self.message_needs_fd(cid, msg.object_id, msg.opcode);
            let fds = if needs_fd {
                let Some(client) = self.clients.get_mut(&cid) else {
                    return false;
                };
                match client.fd_queue.pop_front() {
                    Some(fd) => vec![fd],
                    None => {
                        self.protocol_error(
                            cid,
                            msg.object_id,
                            "missing file descriptor for request".to_string(),
                        );
                        return false;
                    }
                }
            } else {
                Vec::new()
            };
            if let Some(client) = self.clients.get_mut(&cid) {
                client.read_buf.drain(..consumed);
            }
            if !self.dispatch(cid, msg, fds) {
                return false;
            }
        }
    }

    pub(super) fn ensure_new_id(&self, cid: u64, new_id: u32, busy_id: u32) -> Result<(), String> {
        if new_id == 0 || new_id >= SERVER_ID_START || new_id == busy_id {
            return Err(format!("invalid new object id {new_id}"));
        }
        if self
            .clients
            .get(&cid)
            .is_some_and(|client| client.objects.contains_key(&new_id))
        {
            return Err(format!("duplicate object id {new_id}"));
        }
        Ok(())
    }

    pub(super) fn put_object(&mut self, cid: u64, id: u32, object: Object) -> Result<(), String> {
        let Some(client) = self.clients.get_mut(&cid) else {
            return Err("unknown client".to_string());
        };
        if id == 0 || id == 1 || client.objects.contains_key(&id) {
            return Err(format!("cannot create object {id}"));
        }
        client.objects.insert(id, object);
        Ok(())
    }

    pub(super) fn dispatch(&mut self, cid: u64, msg: RawMessage, fds: Vec<OwnedFd>) -> bool {
        let Some(mut object) = self
            .clients
            .get_mut(&cid)
            .and_then(|client| client.objects.remove(&msg.object_id))
        else {
            self.protocol_error(cid, msg.object_id, "unknown object".to_string());
            return false;
        };
        match self.dispatch_request(cid, msg.object_id, &mut object, msg.opcode, &msg.payload, fds)
        {
            Ok(keep) => {
                if keep {
                    let duplicate = self
                        .clients
                        .get(&cid)
                        .is_some_and(|client| client.objects.contains_key(&msg.object_id));
                    if duplicate {
                        self.protocol_error(cid, msg.object_id, "duplicate object id".to_string());
                        return false;
                    }
                    if let Some(client) = self.clients.get_mut(&cid) {
                        client.objects.insert(msg.object_id, object);
                    }
                }
                true
            }
            Err(err) => {
                self.protocol_error(cid, msg.object_id, err);
                false
            }
        }
    }
}
