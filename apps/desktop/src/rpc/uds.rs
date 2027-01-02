use super::*;

pub(super) trait UdsWriteStream: Write + Send {
    fn shutdown(&self) -> std::io::Result<()>;
}

impl UdsWriteStream for UnixStream {
    fn shutdown(&self) -> std::io::Result<()> {
        UnixStream::shutdown(self, std::net::Shutdown::Both)
    }
}

pub(super) struct UdsInner {
    pub(super) socket_path: String,
    pub(super) writer: Mutex<Option<Box<dyn UdsWriteStream>>>,
    pub(super) pending: Mutex<HashMap<String, mpsc::SyncSender<Result<Value, RpcError>>>>,
    pub(super) seq: AtomicU64,
    pub(super) conn_gen: AtomicU64,
    pub(super) connected: AtomicBool,
    pub(super) closed: AtomicBool,
    pub(super) last_error: Mutex<String>,
    pub(super) on_lifecycle: LifecycleCallback,
    pub(super) on_push: PushCallback,
}

pub struct UdsClient {
    pub(super) inner: Arc<UdsInner>,
}

impl UdsClient {
    pub fn new_with_lifecycle(
        socket_path: impl Into<String>,
        on_lifecycle: LifecycleCallback,
        on_push: PushCallback,
    ) -> Arc<Self> {
        let inner = Arc::new(UdsInner {
            socket_path: socket_path.into(),
            writer: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            seq: AtomicU64::new(1),
            conn_gen: AtomicU64::new(0),
            connected: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            last_error: Mutex::new(String::new()),
            on_lifecycle,
            on_push,
        });
        let client = Arc::new(Self { inner });
        client.start_lifecycle();
        client
    }

    pub fn socket_path(&self) -> &str {
        &self.inner.socket_path
    }

    fn start_lifecycle(self: &Arc<Self>) {
        let weak = Arc::downgrade(&self.inner);
        std::thread::Builder::new()
            .name("workstation-uds-lifecycle".into())
            .spawn(move || {
                let mut backoff = Duration::from_millis(200);
                loop {
                    let Some(inner) = weak.upgrade() else { break };
                    if inner.closed.load(Ordering::SeqCst) {
                        break;
                    }
                    if inner.connected.load(Ordering::SeqCst) {
                        drop(inner);
                        if sleep_until_closed(&weak, Duration::from_millis(200)) {
                            break;
                        }
                        continue;
                    }
                    drop(inner);
                    if let Some(inner) = weak.upgrade() {
                        if inner.closed.load(Ordering::SeqCst) {
                            break;
                        }
                        (inner.on_lifecycle)(ConnectionEvent::Connecting);
                        match UnixStream::connect(&inner.socket_path) {
                            Ok(stream) => {
                                backoff = Duration::from_millis(200);
                                inner.attach_stream(stream);
                                continue;
                            }
                            Err(e) => {
                                if !inner.closed.load(Ordering::SeqCst) {
                                    let msg = sanitize_connection_error(
                                        &format!("UDS_CONNECT_FAILED ({}): {e}", inner.socket_path),
                                        "",
                                    );
                                    *inner.last_error.lock().unwrap() = msg.clone();
                                    (inner.on_lifecycle)(ConnectionEvent::Failed { error: msg });
                                }
                                drop(inner);
                            }
                        }
                    } else {
                        break;
                    }
                    if sleep_until_closed(&weak, backoff) {
                        break;
                    }
                    backoff = (backoff * 2).min(Duration::from_secs(3));
                }
            })
            .ok();
    }
}

pub(super) fn sleep_until_closed(weak: &std::sync::Weak<UdsInner>, dur: Duration) -> bool {
    let deadline = Instant::now() + dur;
    while Instant::now() < deadline {
        let Some(inner) = weak.upgrade() else {
            return true;
        };
        if inner.closed.load(Ordering::SeqCst) {
            return true;
        }
        drop(inner);
        let rem = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(rem.min(Duration::from_millis(40)));
    }
    weak.upgrade()
        .is_none_or(|inner| inner.closed.load(Ordering::SeqCst))
}

impl Drop for UdsClient {
    fn drop(&mut self) {
        self.close();
    }
}

impl UdsInner {
    pub(super) fn handle_disconnect(self: &Arc<Self>, generation: u64) {
        if self.closed.load(Ordering::SeqCst) || self.conn_gen.load(Ordering::SeqCst) != generation
        {
            return;
        }
        self.connected.store(false, Ordering::SeqCst);
        if let Some(w) = self.writer.lock().unwrap().take() {
            let _ = w.shutdown();
        }
        let pend: Vec<_> = self
            .pending
            .lock()
            .unwrap()
            .drain()
            .map(|(_, ch)| ch)
            .collect();
        (self.on_lifecycle)(ConnectionEvent::Disconnected {
            reason: Some("UDS_DISCONNECTED".to_string()),
        });
        for ch in pend {
            let _ = ch.send(Err(RpcError::transport(
                "BRIDGE_EXIT",
                "CONNECTION_CLOSED",
                Value::Null,
            )));
        }
    }

    pub(super) fn attach_stream(self: &Arc<Self>, stream: UnixStream) {
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        let read_stream = match stream.try_clone() {
            Ok(s) => s,
            Err(_) => return,
        };
        let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
        self.attach_io(read_stream, Box::new(stream));
    }

    fn attach_io<R: Read + Send + 'static>(
        self: &Arc<Self>,
        read_stream: R,
        write_stream: Box<dyn UdsWriteStream>,
    ) {
        self.attach_io_with_limit(read_stream, write_stream, MAX_LINE_BYTES);
    }

    pub(super) fn attach_io_with_limit<R: Read + Send + 'static>(
        self: &Arc<Self>,
        read_stream: R,
        write_stream: Box<dyn UdsWriteStream>,
        max_line_bytes: usize,
    ) {
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        let generation = self.conn_gen.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(old_w) = self.writer.lock().unwrap().replace(write_stream) {
            let _ = old_w.shutdown();
        }
        self.connected.store(true, Ordering::SeqCst);
        self.last_error.lock().unwrap().clear();

        let me = Arc::clone(self);
        std::thread::Builder::new()
            .name("workstation-uds-reader".into())
            .spawn(move || {
                let mut reader = BufReader::with_capacity(64 * 1024, read_stream);
                loop {
                    let mut line = Vec::with_capacity(4096);
                    match reader.read_until(b'\n', &mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if line.len() > max_line_bytes {
                                break;
                            }
                            let mut s = &line[..];
                            while let Some((first, rest)) = s.split_first() {
                                if first.is_ascii_whitespace() {
                                    s = rest;
                                } else {
                                    break;
                                }
                            }
                            if s.is_empty() {
                                continue;
                            }
                            let raw: Value = match serde_json::from_slice(s) {
                                Ok(v) => v,
                                Err(_) => continue,
                            };
                            me.dispatch_value(raw);
                        }
                    }
                }
                me.handle_disconnect(generation);
            })
            .ok();

        if !self.closed.load(Ordering::SeqCst) {
            (self.on_lifecycle)(ConnectionEvent::Connected { scopes: Vec::new() });
        }
    }

    pub(super) fn dispatch_value(&self, raw: Value) {
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        match parse_incoming_frame(&raw) {
            Some(IncomingFrame::Response { id, outcome }) => {
                if let Some(ch) = self.pending.lock().unwrap().remove(&id) {
                    let _ = ch.send(outcome);
                }
            }
            Some(IncomingFrame::Push { channel, data }) => {
                (self.on_push)(channel, data);
            }
            None => {}
        }
    }

    fn call(
        self: &Arc<Self>,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(RpcError::transport("CLOSED", "CLIENT_CLOSED", Value::Null));
        }
        if !self.connected.load(Ordering::SeqCst) {
            return Err(RpcError::transport(
                "BRIDGE_UNAVAILABLE",
                "UDS_NOT_CONNECTED",
                json!({ "socket": self.socket_path }),
            ));
        }
        let id = format!("nsh-{}", self.seq.fetch_add(1, Ordering::SeqCst));
        let (tx, rx) = mpsc::sync_channel(1);
        self.pending.lock().unwrap().insert(id.clone(), tx);

        let frame = json!({ "id": id, "method": method, "params": params }).to_string() + "\n";
        let mut writer_guard = self.writer.lock().unwrap();
        if let Some(w) = writer_guard.as_mut() {
            if let Err(e) = w.write_all(frame.as_bytes()).and_then(|_| w.flush()) {
                let g = self.conn_gen.load(Ordering::SeqCst);
                drop(writer_guard);
                self.handle_disconnect(g);
                return Err(RpcError::new("BRIDGE_WRITE_FAILED", e.to_string()));
            }
        } else {
            drop(writer_guard);
            self.pending.lock().unwrap().remove(&id);
            return Err(RpcError::transport(
                "BRIDGE_UNAVAILABLE",
                "SERVER_NOT_CONNECTED",
                Value::Null,
            ));
        }
        drop(writer_guard);

        match rx.recv_timeout(timeout) {
            Ok(res) => res,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.pending.lock().unwrap().remove(&id);
                Err(RpcError::transport(
                    "TIMEOUT",
                    "REQUEST_TIMEOUT",
                    json!({ "method": method }),
                ))
            }
            Err(_) => Err(RpcError::transport(
                "BRIDGE_EXIT",
                "CONNECTION_CLOSED",
                Value::Null,
            )),
        }
    }
}

impl UdsClient {
    pub fn close(&self) {
        self.close_inner();
    }

    pub(super) fn close_inner(&self) {
        if self.inner.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        self.inner.conn_gen.fetch_add(1, Ordering::SeqCst);
        let was_conn = self.inner.connected.swap(false, Ordering::SeqCst);
        if let Some(w) = self.inner.writer.lock().unwrap().take() {
            let _ = w.shutdown();
        }
        let pend: Vec<_> = self
            .inner
            .pending
            .lock()
            .unwrap()
            .drain()
            .map(|(_, ch)| ch)
            .collect();
        for ch in pend {
            let _ = ch.send(Err(RpcError::transport(
                "CLOSED",
                "CLIENT_CLOSED",
                Value::Null,
            )));
        }
        if was_conn {
            (self.inner.on_lifecycle)(ConnectionEvent::Disconnected {
                reason: Some("CLIENT_CLOSED".to_string()),
            });
        }
    }
}

impl RpcTransport for UdsClient {
    fn call(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, RpcError> {
        self.inner.call(method, params, timeout)
    }

    fn is_connected(&self) -> bool {
        self.inner.connected.load(Ordering::SeqCst)
    }

    fn kind_label(&self) -> String {
        crate::ui_copy::transport_kind_label("uds").to_string()
    }

    fn endpoint_label(&self) -> String {
        self.inner.socket_path.clone()
    }

    fn last_error(&self) -> Option<String> {
        let e = self.inner.last_error.lock().unwrap().clone();
        if e.is_empty() { None } else { Some(e) }
    }

    fn close(&self) {
        self.close_inner();
    }
}
