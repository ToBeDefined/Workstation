use super::*;
use std::collections::VecDeque;
use std::io;
use std::os::raw::c_int;
use std::sync::Condvar;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

enum FakeReadStep {
    Data(Vec<u8>),
    Eof,
    Err(io::Error),
}

struct FakeBackendState {
    poll_queue: VecDeque<io::Result<PtyPollEvent>>,
    read_queue: VecDeque<FakeReadStep>,
    woken: bool,
    writes: Vec<Vec<u8>>,
    max_write_chunk: usize,
    resizes: Vec<(u16, u16)>,
    resize_fail: bool,
    kills: Vec<c_int>,
    wait_nohang_results: VecDeque<io::Result<Option<PtyExitStatus>>>,
    wait_blocking_result: Option<io::Result<Option<PtyExitStatus>>>,
    master_closed: bool,
    wake_read_closed: bool,
    wake_write_closed: bool,
}

impl Default for FakeBackendState {
    fn default() -> Self {
        Self {
            poll_queue: VecDeque::new(),
            read_queue: VecDeque::new(),
            woken: false,
            writes: Vec::new(),
            max_write_chunk: usize::MAX,
            resizes: Vec::new(),
            resize_fail: false,
            kills: Vec::new(),
            wait_nohang_results: VecDeque::new(),
            wait_blocking_result: None,
            master_closed: false,
            wake_read_closed: false,
            wake_write_closed: false,
        }
    }
}

struct FakePtyBackend {
    pid: libc::pid_t,
    state: Mutex<FakeBackendState>,
    cv: Condvar,
}

impl FakePtyBackend {
    fn new(pid: libc::pid_t, state: FakeBackendState) -> Arc<Self> {
        Arc::new(Self {
            pid,
            state: Mutex::new(state),
            cv: Condvar::new(),
        })
    }
}

impl PtyBackend for FakePtyBackend {
    fn child_pid(&self) -> libc::pid_t {
        self.pid
    }

    fn wait_ready(&self) -> io::Result<PtyPollEvent> {
        let mut st = self.state.lock().unwrap();
        loop {
            if let Some(ev) = st.poll_queue.pop_front() {
                return ev;
            }
            if st.woken {
                return Ok(PtyPollEvent::Wake);
            }
            st = self.cv.wait(st).unwrap();
        }
    }

    fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        let mut st = self.state.lock().unwrap();
        match st.read_queue.pop_front() {
            Some(FakeReadStep::Data(data)) => {
                let n = data.len().min(buf.len());
                buf[..n].copy_from_slice(&data[..n]);
                Ok(n)
            }
            Some(FakeReadStep::Eof) | None => Ok(0),
            Some(FakeReadStep::Err(err)) => Err(err),
        }
    }

    fn write(&self, bytes: &[u8]) -> io::Result<usize> {
        let mut st = self.state.lock().unwrap();
        if st.master_closed {
            return Ok(0);
        }
        let n = bytes.len().min(st.max_write_chunk);
        st.writes.push(bytes[..n].to_vec());
        Ok(n)
    }

    fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let mut st = self.state.lock().unwrap();
        if st.resize_fail || st.master_closed {
            return Err(io::Error::from_raw_os_error(libc::EBADF));
        }
        st.resizes.push((cols, rows));
        Ok(())
    }

    fn kill(&self, sig: c_int) -> io::Result<()> {
        let mut st = self.state.lock().unwrap();
        st.kills.push(sig);
        Ok(())
    }

    fn wait_nohang(&self) -> io::Result<Option<PtyExitStatus>> {
        let mut st = self.state.lock().unwrap();
        st.wait_nohang_results.pop_front().unwrap_or(Ok(None))
    }

    fn wait_blocking(&self) -> io::Result<Option<PtyExitStatus>> {
        let mut st = self.state.lock().unwrap();
        st.wait_blocking_result.take().unwrap_or(Ok(None))
    }

    fn wake(&self) {
        let mut st = self.state.lock().unwrap();
        st.woken = true;
        self.cv.notify_all();
    }

    fn close_master(&self) {
        self.state.lock().unwrap().master_closed = true;
    }

    fn close_wake_read(&self) {
        self.state.lock().unwrap().wake_read_closed = true;
    }

    fn close_wake_write(&self) {
        self.state.lock().unwrap().wake_write_closed = true;
    }
}

fn collect_events_until_exit(
    rx: &mut mpsc::UnboundedReceiver<PtyEvent>,
) -> (Vec<u8>, PtyExitStatus) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    rt.block_on(async {
        let mut output = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            let ev = tokio::time::timeout_at(deadline, rx.recv())
                .await
                .expect("timed out waiting for PtyEvent")
                .expect("pty event channel closed before Exited");
            match ev {
                PtyEvent::Output(chunk) => output.extend_from_slice(&chunk),
                PtyEvent::Exited(status) => return (output, status),
            }
        }
    })
}

#[test]
fn pure_exit_status_summary_and_clean_exit_and_clamp() {
    assert_eq!(
        PtyExitStatus::Exited(0).summary(),
        "Shell 已退出（退出码 0）"
    );
    assert!(PtyExitStatus::Exited(0).is_clean_exit());

    assert_eq!(
        PtyExitStatus::Exited(127).summary(),
        "Shell 已退出（退出码 127）"
    );
    assert!(!PtyExitStatus::Exited(127).is_clean_exit());

    assert_eq!(
        PtyExitStatus::Signaled(9).summary(),
        "Shell 已终止（信号 9）"
    );
    assert!(!PtyExitStatus::Signaled(9).is_clean_exit());

    assert_eq!(PtyExitStatus::Stopped.summary(), "Shell 会话已停止");
    assert!(PtyExitStatus::Stopped.is_clean_exit());

    assert_eq!(
        PtyExitStatus::IoError("broken pipe".into()).summary(),
        "Shell 通道异常关闭（broken pipe）"
    );
    assert!(!PtyExitStatus::IoError("broken pipe".into()).is_clean_exit());

    assert_eq!(clamp_pty_size(0, 0), (MIN_PTY_COLS, MIN_PTY_ROWS));
    assert_eq!(clamp_pty_size(19, 3), (MIN_PTY_COLS, MIN_PTY_ROWS));
    assert_eq!(clamp_pty_size(80, 24), (80, 24));
}

#[test]
fn spawn_shell_rejects_non_directory_and_interior_nul_cwd() {
    let nul_err = PtySession::spawn_shell("/tmp/bad\0dir", 80, 24)
        .err()
        .expect("interior NUL must fail");
    assert_eq!(nul_err.kind(), io::ErrorKind::InvalidInput);
    assert!(nul_err.to_string().contains("NUL"));

    let tmp_file = std::env::temp_dir().join(format!(
        "workstation-pty-not-dir-{}.txt",
        std::process::id()
    ));
    std::fs::write(&tmp_file, b"file").unwrap();
    let err = PtySession::spawn_shell(tmp_file.to_str().unwrap(), 80, 24)
        .err()
        .expect("non-directory CWD must fail");
    let _ = std::fs::remove_file(&tmp_file);
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert!(err.to_string().contains("not a directory"));
}

#[test]
fn fake_backend_handles_partial_writes_and_resize_dedup_and_clamping() {
    let state = FakeBackendState {
        max_write_chunk: 3,
        wait_nohang_results: VecDeque::from([Ok(Some(PtyExitStatus::Exited(0)))]),
        ..Default::default()
    };
    let backend = FakePtyBackend::new(4242, state);
    let session = PtySession::from_backend(backend.clone(), 10, 2).unwrap();

    assert_eq!(session.child_pid(), 4242);
    assert_eq!(session.size(), (MIN_PTY_COLS, MIN_PTY_ROWS));

    // Partial write loop writes all 8 bytes in chunks of 3, 3, 2.
    session.write(b"abcdefgh");
    assert_eq!(
        backend.state.lock().unwrap().writes,
        vec![b"abc".to_vec(), b"def".to_vec(), b"gh".to_vec()]
    );

    // Zero dimensions rejected.
    assert!(!session.resize(0, 24));
    assert!(!session.resize(80, 0));

    // Clamped size equal to current size is deduplicated.
    assert!(!session.resize(5, 1));
    assert!(backend.state.lock().unwrap().resizes.is_empty());

    // New size applies and deduplicates on repeat.
    assert!(session.resize(120, 40));
    assert!(!session.resize(120, 40));
    assert_eq!(session.size(), (120, 40));
    assert_eq!(backend.state.lock().unwrap().resizes, vec![(120, 40)]);

    // Stop is idempotent and prevents subsequent writes/resizes.
    let mut rx = session.take_event_rx().unwrap();
    session.stop();
    session.stop();
    let (_, status) = collect_events_until_exit(&mut rx);
    assert_eq!(status, PtyExitStatus::Stopped);
    assert_eq!(session.exit_status(), Some(PtyExitStatus::Stopped));
    assert!(!session.is_running());

    let writes_before = backend.state.lock().unwrap().writes.len();
    session.write(b"ignored");
    assert_eq!(backend.state.lock().unwrap().writes.len(), writes_before);
    assert!(!session.resize(100, 30));
    assert_eq!(backend.state.lock().unwrap().kills, vec![libc::SIGHUP]);
}

#[test]
fn fake_backend_retries_eagain_and_eintr_and_reports_exited_and_signaled() {
    // Exited(7) after EINTR + output + EAGAIN + second poll + EOF
    let state = FakeBackendState {
        poll_queue: VecDeque::from([
            Err(io::Error::from_raw_os_error(libc::EINTR)),
            Ok(PtyPollEvent::Readable { hangup: false }),
            Ok(PtyPollEvent::Readable { hangup: false }),
        ]),
        read_queue: VecDeque::from([
            FakeReadStep::Err(io::Error::from_raw_os_error(libc::EINTR)),
            FakeReadStep::Data(b"hello ".to_vec()),
            FakeReadStep::Err(io::Error::from_raw_os_error(libc::EAGAIN)),
            FakeReadStep::Data(b"world".to_vec()),
            FakeReadStep::Eof,
        ]),
        wait_nohang_results: VecDeque::from([Ok(Some(PtyExitStatus::Exited(7)))]),
        ..Default::default()
    };
    let backend = FakePtyBackend::new(1001, state);
    let session = PtySession::from_backend(backend.clone(), 80, 24).unwrap();
    let mut rx = session.take_event_rx().unwrap();
    let (out, status) = collect_events_until_exit(&mut rx);
    assert_eq!(out, b"hello world");
    assert_eq!(status, PtyExitStatus::Exited(7));
    assert!(backend.state.lock().unwrap().master_closed);
    assert!(backend.state.lock().unwrap().wake_read_closed);

    // Signaled(15) when EIO occurs on PTY slave close
    let state_sig = FakeBackendState {
        poll_queue: VecDeque::from([Ok(PtyPollEvent::Readable { hangup: true })]),
        read_queue: VecDeque::from([FakeReadStep::Err(io::Error::from_raw_os_error(libc::EIO))]),
        wait_nohang_results: VecDeque::from([Ok(Some(PtyExitStatus::Signaled(libc::SIGTERM)))]),
        ..Default::default()
    };
    let backend_sig = FakePtyBackend::new(1002, state_sig);
    let session_sig = PtySession::from_backend(backend_sig, 80, 24).unwrap();
    let mut rx_sig = session_sig.take_event_rx().unwrap();
    let (_, status_sig) = collect_events_until_exit(&mut rx_sig);
    assert_eq!(status_sig, PtyExitStatus::Signaled(libc::SIGTERM));
}

#[test]
fn fake_backend_distinguishes_eio_from_unexpected_io_error_and_escalates_kills() {
    // Unexpected read error (EPERM) with ECHILD on waitpid -> IoError
    let state_err = FakeBackendState {
        poll_queue: VecDeque::from([Ok(PtyPollEvent::Readable { hangup: false })]),
        read_queue: VecDeque::from([FakeReadStep::Err(io::Error::from_raw_os_error(libc::EPERM))]),
        wait_nohang_results: VecDeque::from([Err(io::Error::from_raw_os_error(libc::ECHILD))]),
        ..Default::default()
    };
    let backend_err = FakePtyBackend::new(1003, state_err);
    let session_err = PtySession::from_backend(backend_err, 80, 24).unwrap();
    let mut rx_err = session_err.take_event_rx().unwrap();
    let (_, status_err) = collect_events_until_exit(&mut rx_err);
    assert!(
        matches!(status_err, PtyExitStatus::IoError(_)),
        "expected IoError, got {status_err:?}"
    );

    // EIO with ECHILD -> clean Exited(0) fallback (EIO is normal PTY slave EOF on Linux)
    let state_eio = FakeBackendState {
        poll_queue: VecDeque::from([Ok(PtyPollEvent::Readable { hangup: true })]),
        read_queue: VecDeque::from([FakeReadStep::Err(io::Error::from_raw_os_error(libc::EIO))]),
        wait_nohang_results: VecDeque::from([Err(io::Error::from_raw_os_error(libc::ECHILD))]),
        ..Default::default()
    };
    let backend_eio = FakePtyBackend::new(1004, state_eio);
    let session_eio = PtySession::from_backend(backend_eio, 80, 24).unwrap();
    let mut rx_eio = session_eio.take_event_rx().unwrap();
    let (_, status_eio) = collect_events_until_exit(&mut rx_eio);
    assert_eq!(status_eio, PtyExitStatus::Exited(0));

    // Child refuses to exit on wait_nohang -> reader sends SIGHUP then SIGKILL and blocks
    let state_kill = FakeBackendState {
        poll_queue: VecDeque::from([Ok(PtyPollEvent::Readable { hangup: true })]),
        read_queue: VecDeque::from([FakeReadStep::Eof]),
        wait_blocking_result: Some(Ok(Some(PtyExitStatus::Signaled(libc::SIGKILL)))),
        ..Default::default()
    };
    let backend_kill = FakePtyBackend::new(1005, state_kill);
    let session_kill = PtySession::from_backend(backend_kill.clone(), 80, 24).unwrap();
    let mut rx_kill = session_kill.take_event_rx().unwrap();
    let (_, status_kill) = collect_events_until_exit(&mut rx_kill);
    assert_eq!(status_kill, PtyExitStatus::Signaled(libc::SIGKILL));
    assert_eq!(
        backend_kill.state.lock().unwrap().kills,
        vec![libc::SIGHUP, libc::SIGKILL]
    );
}
