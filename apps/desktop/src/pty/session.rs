use super::posix::PosixPtyBackend;
use super::{PtyBackend, PtyEvent, PtyExitStatus, PtyPollEvent, clamp_pty_size};
use std::ffi::CString;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

pub struct PtySession {
    backend: Arc<dyn PtyBackend>,
    closed: Arc<AtomicBool>,
    last_size: Mutex<(u16, u16)>,
    exit_status: Arc<Mutex<Option<PtyExitStatus>>>,
    rx: Mutex<Option<mpsc::UnboundedReceiver<PtyEvent>>>,
}

fn validate_spawn_cwd(cwd: &str) -> io::Result<CString> {
    let resolved_cwd = if cwd.trim().is_empty() {
        "/"
    } else {
        if cwd.as_bytes().contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "working directory contains interior NUL byte",
            ));
        }
        let path = Path::new(cwd);
        let meta = std::fs::metadata(path).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("working directory '{cwd}' unavailable: {e}"),
            )
        })?;
        if !meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("working directory '{cwd}' is not a directory"),
            ));
        }
        cwd
    };
    CString::new(resolved_cwd).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "working directory contains interior NUL byte",
        )
    })
}
fn reap_child(
    backend: &dyn PtyBackend,
    reaped: &AtomicBool,
    max_wait_ms: u64,
    step_sleep: Duration,
) -> Option<PtyExitStatus> {
    if reaped.load(Ordering::SeqCst) {
        return None;
    }
    let step_ms = step_sleep.as_millis().max(1) as u64;
    let attempts = (max_wait_ms / step_ms).max(1);
    for idx in 0..attempts {
        match backend.wait_nohang() {
            Ok(Some(status)) => {
                reaped.store(true, Ordering::SeqCst);
                return Some(status);
            }
            Ok(None) => {
                if idx + 1 < attempts {
                    std::thread::sleep(step_sleep);
                }
            }
            Err(err) => {
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                reaped.store(true, Ordering::SeqCst);
                return None;
            }
        }
    }
    None
}

fn reap_child_blocking(backend: &dyn PtyBackend, reaped: &AtomicBool) -> Option<PtyExitStatus> {
    if reaped.load(Ordering::SeqCst) {
        return None;
    }
    loop {
        match backend.wait_blocking() {
            Ok(Some(status)) => {
                reaped.store(true, Ordering::SeqCst);
                return Some(status);
            }
            Ok(None) => {
                reaped.store(true, Ordering::SeqCst);
                return None;
            }
            Err(err) => {
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                reaped.store(true, Ordering::SeqCst);
                return None;
            }
        }
    }
}

impl PtySession {
    pub fn spawn_shell(cwd: &str, cols: u16, rows: u16) -> io::Result<Arc<Self>> {
        let cwd_c = validate_spawn_cwd(cwd)?;
        let (init_cols, init_rows) = clamp_pty_size(cols, rows);
        let backend: Arc<dyn PtyBackend> =
            Arc::new(PosixPtyBackend::spawn_shell(&cwd_c, init_cols, init_rows)?);
        Self::from_backend_with_reap(
            backend,
            init_cols,
            init_rows,
            200,
            100,
            Duration::from_millis(10),
        )
    }

    #[cfg(test)]
    pub(crate) fn from_backend(
        backend: Arc<dyn PtyBackend>,
        cols: u16,
        rows: u16,
    ) -> io::Result<Arc<Self>> {
        let (init_cols, init_rows) = clamp_pty_size(cols, rows);
        Self::from_backend_with_reap(
            backend,
            init_cols,
            init_rows,
            5,
            5,
            Duration::from_millis(1),
        )
    }

    fn from_backend_with_reap(
        backend: Arc<dyn PtyBackend>,
        init_cols: u16,
        init_rows: u16,
        initial_reap_ms: u64,
        sighup_reap_ms: u64,
        reap_step: Duration,
    ) -> io::Result<Arc<Self>> {
        let (tx, rx) = mpsc::unbounded_channel::<PtyEvent>();
        let closed = Arc::new(AtomicBool::new(false));
        let reaped = Arc::new(AtomicBool::new(false));
        let exit_status = Arc::new(Mutex::new(None::<PtyExitStatus>));

        let reader_backend = Arc::clone(&backend);
        let reader_closed = Arc::clone(&closed);
        let reader_reaped = Arc::clone(&reaped);
        let reader_exit = Arc::clone(&exit_status);

        let spawn_res = std::thread::Builder::new()
            .name("workstation-pty-reader".into())
            .spawn(move || {
                let mut buf = [0u8; 16384];
                let mut read_err_msg: Option<String> = None;

                'read_loop: while !reader_closed.load(Ordering::SeqCst) {
                    let poll_event = match reader_backend.wait_ready() {
                        Ok(ev) => ev,
                        Err(err) => {
                            if err.raw_os_error() == Some(libc::EINTR) {
                                continue;
                            }
                            read_err_msg = Some(err.to_string());
                            break;
                        }
                    };

                    if reader_closed.load(Ordering::SeqCst)
                        || matches!(poll_event, PtyPollEvent::Wake)
                    {
                        break;
                    }

                    let master_hangup =
                        matches!(poll_event, PtyPollEvent::Readable { hangup: true });
                    loop {
                        if reader_closed.load(Ordering::SeqCst) {
                            break 'read_loop;
                        }
                        match reader_backend.read(&mut buf) {
                            Ok(n) if n > 0 => {
                                if tx.send(PtyEvent::Output(buf[..n].to_vec())).is_err() {
                                    break 'read_loop;
                                }
                            }
                            Ok(_) => {
                                break 'read_loop;
                            }
                            Err(err) => {
                                let raw = err.raw_os_error();
                                if raw == Some(libc::EINTR) {
                                    continue;
                                }
                                if raw == Some(libc::EAGAIN)
                                    || raw == Some(libc::EWOULDBLOCK)
                                    || err.kind() == io::ErrorKind::WouldBlock
                                {
                                    if master_hangup {
                                        break 'read_loop;
                                    }
                                    break;
                                }
                                if raw != Some(libc::EIO) && raw != Some(libc::EBADF) {
                                    read_err_msg = Some(err.to_string());
                                }
                                break 'read_loop;
                            }
                        }
                    }
                }

                reader_backend.close_master();

                let mut reaped_status = reap_child(
                    reader_backend.as_ref(),
                    &reader_reaped,
                    initial_reap_ms,
                    reap_step,
                );
                if !reader_reaped.load(Ordering::SeqCst) {
                    if !reader_closed.load(Ordering::SeqCst) {
                        let _ = reader_backend.kill(libc::SIGHUP);
                        reaped_status = reaped_status.or_else(|| {
                            reap_child(
                                reader_backend.as_ref(),
                                &reader_reaped,
                                sighup_reap_ms,
                                reap_step,
                            )
                        });
                    }
                    if !reader_reaped.load(Ordering::SeqCst) {
                        let _ = reader_backend.kill(libc::SIGKILL);
                        reaped_status = reaped_status.or_else(|| {
                            reap_child_blocking(reader_backend.as_ref(), &reader_reaped)
                        });
                    }
                }

                let final_status = {
                    let mut slot = reader_exit.lock().unwrap();
                    if slot.is_none() {
                        *slot = reaped_status.or_else(|| {
                            read_err_msg
                                .map(PtyExitStatus::IoError)
                                .or(Some(PtyExitStatus::Exited(0)))
                        });
                    }
                    slot.clone().unwrap_or(PtyExitStatus::Exited(0))
                };

                reader_closed.store(true, Ordering::SeqCst);
                let _ = tx.send(PtyEvent::Exited(final_status));
                reader_backend.close_wake_read();
            });

        if let Err(err) = spawn_res {
            backend.close_master();
            backend.close_wake_read();
            backend.close_wake_write();
            let _ = backend.kill(libc::SIGKILL);
            let _ = reap_child_blocking(backend.as_ref(), &reaped);
            return Err(err);
        }

        Ok(Arc::new(Self {
            backend,
            closed,
            last_size: Mutex::new((init_cols, init_rows)),
            exit_status,
            rx: Mutex::new(Some(rx)),
        }))
    }

    pub fn write(&self, bytes: &[u8]) {
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        let mut written = 0usize;
        while written < bytes.len() {
            match self.backend.write(&bytes[written..]) {
                Ok(n) if n > 0 => written += n,
                _ => break,
            }
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) -> bool {
        if cols == 0 || rows == 0 || self.closed.load(Ordering::SeqCst) {
            return false;
        }
        let next = clamp_pty_size(cols, rows);
        {
            let mut last = self.last_size.lock().unwrap();
            if *last == next {
                return false;
            }
            *last = next;
        }
        self.backend.resize(next.0, next.1).is_ok()
    }

    pub fn size(&self) -> (u16, u16) {
        *self.last_size.lock().unwrap()
    }

    pub fn child_pid(&self) -> libc::pid_t {
        self.backend.child_pid()
    }

    pub fn exit_status(&self) -> Option<PtyExitStatus> {
        self.exit_status.lock().unwrap().clone()
    }

    pub fn take_event_rx(&self) -> Option<mpsc::UnboundedReceiver<PtyEvent>> {
        self.rx.lock().unwrap().take()
    }

    pub fn drain_output(&self, max_chunks: usize) -> Vec<u8> {
        let mut guard = self.rx.lock().unwrap();
        let Some(rx) = guard.as_mut() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut chunks = 0usize;
        while chunks < max_chunks {
            match rx.try_recv() {
                Ok(PtyEvent::Output(chunk)) => {
                    out.extend_from_slice(&chunk);
                    chunks += 1;
                }
                Ok(PtyEvent::Exited(_)) => {}
                Err(_) => break,
            }
        }
        out
    }

    pub fn is_running(&self) -> bool {
        !self.closed.load(Ordering::SeqCst)
    }

    pub fn stop(&self) {
        let was_closed = self.closed.swap(true, Ordering::SeqCst);
        if !was_closed {
            {
                let mut slot = self.exit_status.lock().unwrap();
                if slot.is_none() {
                    *slot = Some(PtyExitStatus::Stopped);
                }
            }
            let _ = self.backend.kill(libc::SIGHUP);
            self.backend.wake();
        }
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        self.stop();
        self.backend.close_wake_write();
    }
}
