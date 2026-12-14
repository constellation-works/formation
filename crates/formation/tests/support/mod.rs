//! Own and reap processes started by CLI test fixtures.
//!
//! [`process_guard`] holds the Scribe and Python fixture helpers that `mail.rs` and `fixture.rs`
//! use.
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test helper runs the built binary and a pty; production code may not"
)]

#[cfg(unix)]
pub(crate) mod admiral;
pub(crate) mod process_guard;

use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

/// Maximum bytes retained from each pipe by the Unix child wait helper.
#[cfg(unix)]
pub(crate) const MAX_CAPTURED_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

pub(crate) struct SpawnedChild(Option<Child>);

impl SpawnedChild {
    pub(crate) fn spawn(cmd: &mut Command) -> Self {
        Self::spawn_with_stdin(cmd, Stdio::null())
    }

    fn spawn_with_stdin(cmd: &mut Command, stdin: Stdio) -> Self {
        let child = cmd
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        Self(Some(child))
    }

    pub(crate) fn pid(&self) -> u32 {
        self.0.as_ref().unwrap().id()
    }

    #[cfg(unix)]
    pub(crate) fn terminate(&self) -> std::io::Result<()> {
        let pid = libc::pid_t::try_from(self.pid())
            .ok()
            .filter(|pid| *pid > 0)
            .ok_or_else(|| std::io::Error::other("invalid child PID"))?;
        // SAFETY: The fixture spawned the child and has not reaped it.
        if unsafe { libc::kill(pid, libc::SIGTERM) } == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }

    #[allow(
        dead_code,
        reason = "only watch fixtures wait on a live reader condition"
    )]
    pub(crate) fn until<T>(
        &mut self,
        timeout: Duration,
        mut condition: impl FnMut() -> Option<T>,
    ) -> T {
        let deadline = Instant::now() + timeout;
        loop {
            let status = self.0.as_mut().unwrap().try_wait().unwrap();
            assert!(status.is_none(), "child exited while waiting: {status:?}");
            if let Some(value) = condition() {
                return value;
            }
            assert!(
                Instant::now() < deadline,
                "condition not met within {timeout:?}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub(crate) fn kill(&mut self) -> std::io::Result<()> {
        self.0.as_mut().unwrap().kill()
    }

    #[cfg(unix)]
    pub(crate) fn wait_within(mut self, timeout: Duration) -> Output {
        use std::io::Read;
        use std::os::fd::AsRawFd;

        let child = self.0.as_mut().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        for fd in [stdout.as_raw_fd(), stderr.as_raw_fd()] {
            // SAFETY: these descriptors belong to the live child pipes.
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
            assert!(
                flags >= 0,
                "get pipe flags: {}",
                std::io::Error::last_os_error()
            );
            // SAFETY: setting nonblocking mode does not invalidate the descriptor.
            let result = unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) };
            assert!(
                result >= 0,
                "set pipe flags: {}",
                std::io::Error::last_os_error()
            );
        }
        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut stdout_open = true;
        let mut stderr_open = true;
        let mut status = None;
        let start = Instant::now();
        loop {
            let mut progressed = false;
            for (name, pipe, bytes, open) in [
                (
                    "stdout",
                    &mut stdout as &mut dyn Read,
                    &mut out,
                    &mut stdout_open,
                ),
                (
                    "stderr",
                    &mut stderr as &mut dyn Read,
                    &mut err,
                    &mut stderr_open,
                ),
            ] {
                if *open {
                    let mut buffer = [0; 8192];
                    match pipe.read(&mut buffer) {
                        Ok(0) => *open = false,
                        Ok(count) => {
                            if count > MAX_CAPTURED_OUTPUT_BYTES - bytes.len() {
                                panic!(
                                    "child {name} output exceeded the {MAX_CAPTURED_OUTPUT_BYTES}-byte capture limit"
                                );
                            }
                            bytes.extend_from_slice(&buffer[..count]);
                            progressed = true;
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(error) => panic!("read child output: {error}"),
                    }
                }
            }
            if status.is_none() {
                status = self.0.as_mut().unwrap().try_wait().unwrap();
            }
            if let Some(status) = status
                && !stdout_open
                && !stderr_open
            {
                self.0.take();
                return Output {
                    status,
                    stdout: out,
                    stderr: err,
                };
            }
            assert!(
                start.elapsed() < timeout,
                "child or output did not finish within {timeout:?}"
            );
            if !progressed {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    #[cfg(not(unix))]
    pub(crate) fn wait_within(mut self, timeout: Duration) -> Output {
        let start = Instant::now();
        loop {
            if self.0.as_mut().unwrap().try_wait().unwrap().is_some() {
                return self.0.take().unwrap().wait_with_output().unwrap();
            }
            assert!(
                start.elapsed() < timeout,
                "child did not exit within {timeout:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for SpawnedChild {
    fn drop(&mut self) {
        if self.0.is_some() {
            #[cfg(unix)]
            if matches!(
                self.0.as_mut().and_then(|child| child.try_wait().ok()),
                Some(None)
            ) {
                let _ = self.terminate();
                let child = self.0.as_mut().unwrap();
                let deadline = Instant::now() + Duration::from_secs(3);
                while Instant::now() < deadline {
                    if matches!(child.try_wait(), Ok(Some(_))) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            let _ = self.kill();
            if let Some(mut child) = self.0.take() {
                let _ = child.wait();
            }
        }
    }
}

/// A command's result when its stdout was a real terminal.
#[cfg(unix)]
#[allow(dead_code, reason = "test crates that never use a terminal skip this")]
pub(crate) struct OnTerminal {
    pub(crate) status: ExitStatus,
    /// What the command wrote to the terminal, with line endings as `\n`.
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

/// Feed a prepared file to the child so a stalled reader cannot block input delivery.
#[allow(dead_code, reason = "only stdin boundary tests need this fixture")]
pub(crate) fn output_with_input(cmd: &mut Command, dir: &std::path::Path, bytes: &[u8]) -> Output {
    use std::io::{Seek, Write};

    let mut input = tempfile::tempfile_in(dir).unwrap();
    input.write_all(bytes).unwrap();
    input.rewind().unwrap();
    SpawnedChild::spawn_with_stdin(cmd, Stdio::from(input)).wait_within(Duration::from_secs(10))
}

/// Run `cmd` with stdout on a 120-column pseudo-terminal, so `is_terminal` is true, and stderr
/// piped.
#[cfg(unix)]
#[allow(dead_code, reason = "test crates that never use a terminal skip this")]
pub(crate) fn on_terminal(cmd: Command) -> OnTerminal {
    on_terminal_sized(cmd, 120)
}

/// Run `cmd` with stdout on a pseudo-terminal `columns` wide and 24 rows, so `is_terminal` is true
/// and the command reads that width, and stderr piped.
#[cfg(unix)]
#[allow(dead_code, reason = "test crates that never use a terminal skip this")]
pub(crate) fn on_terminal_sized(cmd: Command, columns: u16) -> OnTerminal {
    on_terminal_from(cmd, columns, Stdio::null())
}

/// Run `cmd` with stdout on a 120-column pseudo-terminal and `bytes` on stdin from a prepared
/// file in `dir`.
#[cfg(unix)]
#[allow(dead_code, reason = "only terminal calls that read stdin need this")]
pub(crate) fn on_terminal_with_input(
    cmd: Command,
    dir: &std::path::Path,
    bytes: &[u8],
) -> OnTerminal {
    use std::io::{Seek, Write};

    let mut input = tempfile::tempfile_in(dir).unwrap();
    input.write_all(bytes).unwrap();
    input.rewind().unwrap();
    on_terminal_from(cmd, 120, Stdio::from(input))
}

#[cfg(unix)]
fn on_terminal_from(mut cmd: Command, columns: u16, stdin: Stdio) -> OnTerminal {
    use std::io::Read;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: both out-pointers are valid and the optional arguments may be null.
    let opened = unsafe {
        libc::openpty(
            &raw mut master,
            &raw mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0, "{}", std::io::Error::last_os_error());
    // SAFETY: `openpty` returned two open descriptors that nothing else owns.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    let size = libc::winsize {
        ws_row: 24,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: `slave` is an open terminal, and `size` outlives the call that reads it.
    let resized = unsafe { libc::ioctl(slave.as_raw_fd(), libc::TIOCSWINSZ, &raw const size) };
    assert_eq!(resized, 0, "{}", std::io::Error::last_os_error());
    let child = cmd
        .stdin(stdin)
        .stdout(Stdio::from(slave))
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The command still holds the child's end of the terminal. Dropping it lets the read below end.
    drop(cmd);
    let mut terminal = std::fs::File::from(master);
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        match terminal.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(count) => bytes.extend_from_slice(&chunk[..count]),
        }
    }
    let output = child.wait_with_output().unwrap();
    OnTerminal {
        status: output.status,
        stdout: String::from_utf8(bytes).unwrap().replace("\r\n", "\n"),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}
