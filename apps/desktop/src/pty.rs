mod posix;
mod session;
#[cfg(test)]
mod tests;

use std::io;
use std::os::raw::c_int;

pub use session::PtySession;

pub const MIN_PTY_COLS: u16 = 20;
pub const MIN_PTY_ROWS: u16 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PtyExitStatus {
    Exited(i32),
    Signaled(i32),
    Stopped,
    IoError(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PtyEvent {
    Output(Vec<u8>),
    Exited(PtyExitStatus),
}

impl PtyExitStatus {
    pub fn summary(&self) -> String {
        match self {
            Self::Exited(code) => format!("Shell 已退出（退出码 {code}）"),
            Self::Signaled(sig) => format!("Shell 已终止（信号 {sig}）"),
            Self::Stopped => "Shell 会话已停止".to_string(),
            Self::IoError(err) => format!("Shell 通道异常关闭（{err}）"),
        }
    }

    pub fn is_clean_exit(&self) -> bool {
        matches!(self, Self::Exited(0) | Self::Stopped)
    }
}

pub fn clamp_pty_size(cols: u16, rows: u16) -> (u16, u16) {
    (cols.max(MIN_PTY_COLS), rows.max(MIN_PTY_ROWS))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PtyPollEvent {
    Wake,
    Readable { hangup: bool },
}

pub(crate) trait PtyBackend: Send + Sync {
    fn child_pid(&self) -> libc::pid_t;
    fn wait_ready(&self) -> io::Result<PtyPollEvent>;
    fn read(&self, buf: &mut [u8]) -> io::Result<usize>;
    fn write(&self, bytes: &[u8]) -> io::Result<usize>;
    fn resize(&self, cols: u16, rows: u16) -> io::Result<()>;
    fn kill(&self, sig: c_int) -> io::Result<()>;
    fn wait_nohang(&self) -> io::Result<Option<PtyExitStatus>>;
    fn wait_blocking(&self) -> io::Result<Option<PtyExitStatus>>;
    fn wake(&self);
    fn close_master(&self);
    fn close_wake_read(&self);
    fn close_wake_write(&self);
}
