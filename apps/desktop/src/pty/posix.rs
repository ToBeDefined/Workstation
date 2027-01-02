use super::{PtyBackend, PtyExitStatus, PtyPollEvent};
use std::ffi::CString;
use std::io;
use std::os::raw::c_int;
use std::sync::Mutex;

pub(super) struct PosixPtyBackend {
    master: Mutex<c_int>,
    poll_master_fd: c_int,
    wake_read: Mutex<c_int>,
    poll_wake_read_fd: c_int,
    wake_write: Mutex<c_int>,
    child: libc::pid_t,
}

impl PosixPtyBackend {
    pub(super) fn spawn_shell(cwd_c: &CString, init_cols: u16, init_rows: u16) -> io::Result<Self> {
        let mut master: c_int = -1;
        #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
        let mut ws = libc::winsize {
            ws_row: init_rows,
            ws_col: init_cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let (wake_read, wake_write) = create_wake_pipe()?;

        unsafe {
            #[cfg(target_os = "macos")]
            let winp: *mut libc::winsize = &mut ws;
            #[cfg(not(target_os = "macos"))]
            let winp: *const libc::winsize = &ws;
            let pid = libc::forkpty(
                &mut master,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                winp,
            );
            if pid < 0 {
                let err = io::Error::last_os_error();
                libc::close(wake_read);
                libc::close(wake_write);
                return Err(err);
            }
            if pid == 0 {
                libc::close(wake_read);
                libc::close(wake_write);
                libc::chdir(cwd_c.as_ptr());
                let term = CString::new("TERM=xterm-256color").unwrap();
                let color = CString::new("COLORTERM=truecolor").unwrap();
                libc::putenv(term.into_raw());
                libc::putenv(color.into_raw());
                let zsh = CString::new("/bin/zsh").unwrap();
                let sh = CString::new("/bin/sh").unwrap();
                let argv = [zsh.as_ptr(), c"-i".as_ptr(), std::ptr::null()];
                if libc::access(zsh.as_ptr(), libc::X_OK) == 0 {
                    libc::execv(zsh.as_ptr(), argv.as_ptr());
                }
                let argv_sh = [sh.as_ptr(), std::ptr::null()];
                libc::execv(sh.as_ptr(), argv_sh.as_ptr());
                libc::_exit(127);
            }

            let _ = set_fd_nonblock_and_cloexec(master);
            Ok(Self {
                master: Mutex::new(master),
                poll_master_fd: master,
                wake_read: Mutex::new(wake_read),
                poll_wake_read_fd: wake_read,
                wake_write: Mutex::new(wake_write),
                child: pid,
            })
        }
    }
}

impl PtyBackend for PosixPtyBackend {
    fn child_pid(&self) -> libc::pid_t {
        self.child
    }

    fn wait_ready(&self) -> io::Result<PtyPollEvent> {
        let mut fds = [
            libc::pollfd {
                fd: self.poll_master_fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: self.poll_wake_read_fd,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let poll_res = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
        if poll_res < 0 {
            return Err(io::Error::last_os_error());
        }
        if (fds[1].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0 {
            return Ok(PtyPollEvent::Wake);
        }
        let master_revents = fds[0].revents;
        let hangup = (master_revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0;
        if (master_revents & libc::POLLIN) != 0 || hangup {
            return Ok(PtyPollEvent::Readable { hangup });
        }
        Ok(PtyPollEvent::Readable { hangup: false })
    }

    fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        let n = unsafe { libc::read(self.poll_master_fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }

    fn write(&self, bytes: &[u8]) -> io::Result<usize> {
        let guard = self.master.lock().unwrap();
        let fd = *guard;
        if fd < 0 {
            return Ok(0);
        }
        let n = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
        if n < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }

    fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let guard = self.master.lock().unwrap();
        let fd = *guard;
        if fd < 0 {
            return Err(io::Error::from_raw_os_error(libc::EBADF));
        }
        let ws = libc::winsize {
            ws_row: rows,
            ws_col: cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let rc = unsafe { libc::ioctl(fd, libc::TIOCSWINSZ as _, &ws as *const libc::winsize) };
        if rc < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn kill(&self, sig: c_int) -> io::Result<()> {
        let rc = unsafe { libc::kill(self.child, sig) };
        if rc < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn wait_nohang(&self) -> io::Result<Option<PtyExitStatus>> {
        let mut status: c_int = 0;
        let res = unsafe { libc::waitpid(self.child, &mut status, libc::WNOHANG) };
        if res == self.child {
            Ok(Some(exit_status_from_wait(status)))
        } else if res == 0 {
            Ok(None)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn wait_blocking(&self) -> io::Result<Option<PtyExitStatus>> {
        let mut status: c_int = 0;
        let res = unsafe { libc::waitpid(self.child, &mut status, 0) };
        if res == self.child {
            Ok(Some(exit_status_from_wait(status)))
        } else if res == 0 {
            Ok(None)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    fn wake(&self) {
        let wake_fd = *self.wake_write.lock().unwrap();
        if wake_fd >= 0 {
            let byte = [1u8; 1];
            unsafe {
                let _ = libc::write(wake_fd, byte.as_ptr().cast(), byte.len());
            }
        }
    }

    fn close_master(&self) {
        let mut fd = self.master.lock().unwrap();
        if *fd >= 0 {
            unsafe {
                libc::close(*fd);
            }
            *fd = -1;
        }
    }

    fn close_wake_read(&self) {
        let mut fd = self.wake_read.lock().unwrap();
        if *fd >= 0 {
            unsafe {
                libc::close(*fd);
            }
            *fd = -1;
        }
    }

    fn close_wake_write(&self) {
        let mut fd = self.wake_write.lock().unwrap();
        if *fd >= 0 {
            unsafe {
                libc::close(*fd);
            }
            *fd = -1;
        }
    }
}

fn set_fd_nonblock_and_cloexec(fd: c_int) -> io::Result<()> {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL, 0);
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd_flags = libc::fcntl(fd, libc::F_GETFD, 0);
        if fd_flags < 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::fcntl(fd, libc::F_SETFD, fd_flags | libc::FD_CLOEXEC) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn create_wake_pipe() -> io::Result<(c_int, c_int)> {
    let mut fds: [c_int; 2] = [-1, -1];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } < 0 {
        return Err(io::Error::last_os_error());
    }
    if let Err(err) =
        set_fd_nonblock_and_cloexec(fds[0]).and_then(|()| set_fd_nonblock_and_cloexec(fds[1]))
    {
        unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        }
        return Err(err);
    }
    Ok((fds[0], fds[1]))
}

fn exit_status_from_wait(status: c_int) -> PtyExitStatus {
    if libc::WIFEXITED(status) {
        return PtyExitStatus::Exited(libc::WEXITSTATUS(status));
    }
    if libc::WIFSIGNALED(status) {
        return PtyExitStatus::Signaled(libc::WTERMSIG(status));
    }
    PtyExitStatus::Exited(0)
}
