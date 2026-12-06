//! Own and reap processes started by CLI test fixtures.
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test helper runs the built binary and a pty; production code may not"
)]

#[cfg(unix)]
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

#[cfg(unix)]
pub(crate) const PYTHON3_ENV: &str = "FORMATION_TEST_PYTHON3";

/// Maximum bytes retained from each pipe by the Unix child wait helper.
#[cfg(unix)]
pub(crate) const MAX_CAPTURED_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

/// Python that records the calling process's identity, for a fixture to run as
/// `record_identity(path)`.
///
/// The file holds `<pid> <start token>` and appears whole, so a reader never sees half a record.
/// The recorder needs nothing from `PATH`: without `/proc` it runs `ps` by absolute path.
#[cfg(unix)]
#[allow(dead_code, reason = "only fixtures that fork helpers need this")]
pub(crate) const RECORD_IDENTITY_PY: &str = r#"
def record_identity(path):
    pid = os.getpid()
    try:
        with open('/proc/self/stat') as f:
            token = f.read().rsplit(')', 1)[1].split()[19]
    except OSError:
        import subprocess
        # A fixture may confine PATH to its own directory, so name `ps` by absolute path.
        shown = ''
        for ps in ('/bin/ps', '/usr/bin/ps'):
            if os.path.exists(ps):
                shown = subprocess.run([ps, '-o', 'lstart=', '-p', str(pid)],
                                       capture_output=True, text=True).stdout
                break
        token = ' '.join(shown.split())
        if not token:
            raise RuntimeError('no start token for process ' + str(pid))
    with open(path + '.tmp', 'w') as f:
        f.write(f'{pid} {token}')
    os.replace(path + '.tmp', path)
"#;

/// What a probe could say about a process identity.
#[cfg(unix)]
#[allow(dead_code, reason = "only fixtures that fork helpers need this")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProcessState {
    /// The recorded process is alive and not yet exited.
    Running,
    /// The process is gone, exited and awaiting its parent's wait, or now belongs to another
    /// process.
    Exited,
    /// The identity or the probe could not answer. Unknown is never proof the process is gone.
    Unknown,
}

/// A process named by its PID and its start token.
#[cfg(unix)]
struct Identity {
    pid: libc::pid_t,
    token: String,
}

/// What the host reports for a PID right now.
#[cfg(unix)]
enum Probe {
    Gone,
    Present { token: String, zombie: bool },
    Unknown,
}

/// Owns the process a fixture recorded, when the test ends or panics.
///
/// A fixture helper can outlive the command that started it, and nothing but the product under
/// test would otherwise reap it. The fixture writes its PID and start token to `path`, using
/// [`RECORD_IDENTITY_PY`]. Every decision compares both: a live PID with another start token reads
/// as exited, and dropping the guard signals only a process whose identity still matches and has
/// not exited. A helper that is not the test's child has its parent or init reap it, and the
/// fixtures bound its life with an alarm; the guard signals it and waits until it has exited.
#[cfg(unix)]
#[allow(dead_code, reason = "only fixtures that fork helpers need this")]
pub(crate) struct ProcessGuard(PathBuf);

#[cfg(unix)]
#[allow(dead_code, reason = "only fixtures that fork helpers need this")]
impl ProcessGuard {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self(path)
    }

    /// Write the identity of `pid`, as read now, where the guard looks for it.
    pub(crate) fn record(&self, pid: u32) {
        let pid = libc::pid_t::try_from(pid).unwrap();
        let Probe::Present { token, .. } = probe(pid) else {
            panic!("process {pid} has no readable identity");
        };
        std::fs::write(&self.0, format!("{pid} {token}")).unwrap();
    }

    /// Write an identity whose start token is not the live process's.
    pub(crate) fn record_stale(&self, pid: u32) {
        let pid = libc::pid_t::try_from(pid).unwrap();
        std::fs::write(&self.0, format!("{pid} not-the-start-token")).unwrap();
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// The recorded PID, once the fixture has written it.
    pub(crate) fn pid(&self) -> Option<libc::pid_t> {
        self.identity().map(|identity| identity.pid)
    }

    /// Whether the recorded process is running, exited or unknown.
    pub(crate) fn state(&self) -> ProcessState {
        let Some(identity) = self.identity() else {
            return ProcessState::Unknown;
        };
        match probe(identity.pid) {
            Probe::Gone => ProcessState::Exited,
            Probe::Present { token, zombie } if token == identity.token => {
                if zombie {
                    ProcessState::Exited
                } else {
                    ProcessState::Running
                }
            }
            Probe::Present { .. } => ProcessState::Exited,
            Probe::Unknown => ProcessState::Unknown,
        }
    }

    /// Whether the recorded process has exited within `timeout`.
    ///
    /// A process that exited and awaits its parent's wait counts as exited. An unknown state
    /// does not.
    pub(crate) fn exited_within(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if self.state() == ProcessState::Exited {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn identity(&self) -> Option<Identity> {
        let text = std::fs::read_to_string(&self.0).ok()?;
        let (pid, token) = text.trim().split_once(' ')?;
        let pid = pid.parse().ok().filter(|pid| *pid > 1)?;
        Some(Identity {
            pid,
            token: token.to_owned(),
        })
    }
}

#[cfg(unix)]
impl Drop for ProcessGuard {
    fn drop(&mut self) {
        if self.state() == ProcessState::Running
            && let Some(identity) = self.identity()
        {
            kill_verified(&identity);
            self.exited_within(Duration::from_secs(3));
        }
    }
}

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

    /// Replace this child's captured stdout with another owned child's pipe.
    #[cfg(unix)]
    #[allow(dead_code, reason = "only the mail fixture needs this")]
    pub(crate) fn capture_stdout_from(&mut self, source: &mut Self) {
        self.0.as_mut().unwrap().stdout = source.0.as_mut().unwrap().stdout.take();
    }

    /// Observe the leader's exit before testing an independently held stream.
    #[cfg(unix)]
    #[allow(dead_code, reason = "only the mail fixture needs this")]
    pub(crate) fn wait_for_exit(&mut self, timeout: Duration) {
        let start = Instant::now();
        while self.0.as_mut().unwrap().try_wait().unwrap().is_none() {
            assert!(
                start.elapsed() < timeout,
                "child did not exit within {timeout:?}"
            );
            std::thread::sleep(Duration::from_millis(2));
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

/// Read a PID's start token and whether it has exited, from `/proc`.
#[cfg(target_os = "linux")]
fn probe(pid: libc::pid_t) -> Probe {
    let text = match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Probe::Gone,
        Err(_) => return Probe::Unknown,
    };
    // The command name is parenthesized and may hold spaces, so split after its closing one.
    let Some((_, rest)) = text.rsplit_once(')') else {
        return Probe::Unknown;
    };
    let fields: Vec<&str> = rest.split_whitespace().collect();
    match (fields.first(), fields.get(19)) {
        (Some(state), Some(token)) => Probe::Present {
            token: (*token).to_owned(),
            zombie: matches!(*state, "Z" | "X"),
        },
        _ => Probe::Unknown,
    }
}

/// Read a PID's start time and whether it has exited, from `ps`.
#[cfg(not(target_os = "linux"))]
fn probe(pid: libc::pid_t) -> Probe {
    let Ok(output) = Command::new("ps")
        .args(["-o", "stat=", "-o", "lstart=", "-p", &pid.to_string()])
        .output()
    else {
        return Probe::Unknown;
    };
    let shown = String::from_utf8_lossy(&output.stdout);
    let mut fields = shown.split_whitespace();
    match fields.next() {
        None if output.status.code() == Some(1) => Probe::Gone,
        None => Probe::Unknown,
        Some(state) => Probe::Present {
            zombie: state.starts_with('Z'),
            token: fields.collect::<Vec<_>>().join(" "),
        },
    }
}

/// Send SIGKILL to the process `identity` names, after checking that it still is that process.
///
/// On Linux a pidfd is opened first and the identity checked afterwards, so a PID reused in
/// between reads as another process and the signal goes to the pidfd's process only.
#[cfg(target_os = "linux")]
fn kill_verified(identity: &Identity) {
    // SAFETY: `pidfd_open` takes a PID and flags, and returns a descriptor this function owns.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, identity.pid, 0) };
    let Ok(fd) = libc::c_int::try_from(fd) else {
        return;
    };
    if fd < 0 {
        return;
    }
    if let Probe::Present {
        token,
        zombie: false,
    } = probe(identity.pid)
        && token == identity.token
    {
        // SAFETY: `fd` is an open pidfd, and a null `siginfo` asks for the default.
        let _ = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                fd,
                libc::SIGKILL,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        };
    }
    // SAFETY: `fd` came from `pidfd_open` above and is closed once.
    unsafe { libc::close(fd) };
}

/// Send SIGKILL to the process `identity` names, after checking that it still is that process.
///
/// This host has no pidfd, so a PID reused between the check and the signal is a remaining
/// window.
#[cfg(all(unix, not(target_os = "linux")))]
fn kill_verified(identity: &Identity) {
    if let Probe::Present {
        token,
        zombie: false,
    } = probe(identity.pid)
        && token == identity.token
    {
        // SAFETY: the identity was verified just now, and the process had not exited.
        let _ = unsafe { libc::kill(identity.pid, libc::SIGKILL) };
    }
}

/// The first executable `python3` on the host's `PATH`.
///
/// A fixture that narrows `PATH` to its own directory uses a shell launcher and passes this path
/// through `FORMATION_TEST_PYTHON3`. Without one, the bare name makes the fixture fail to start.
#[cfg(unix)]
#[allow(dead_code, reason = "only fixtures that script Python need this")]
pub(crate) fn python3() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    python3_from_path(&path)
}

/// The first executable `python3` in the supplied `PATH`.
#[cfg(unix)]
#[allow(
    dead_code,
    reason = "fixtures that script Python resolve an explicit PATH"
)]
pub(crate) fn python3_from_path(path: &std::ffi::OsStr) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    std::env::split_paths(path)
        .map(|dir| dir.join("python3"))
        .find(|candidate| {
            std::fs::metadata(candidate)
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
        .unwrap_or_else(|| PathBuf::from("python3"))
}

/// Write a Python fixture and an executable shell launcher for it.
#[cfg(unix)]
#[allow(
    dead_code,
    reason = "only Python-backed process fixtures need this launcher"
)]
pub(crate) fn write_python_fixture(launcher: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;

    let script = launcher.with_extension("py");
    std::fs::write(script, body).unwrap();
    std::fs::write(
        launcher,
        format!("#!/bin/sh\nexec \"${}\" \"$0.py\" \"$@\"\n", PYTHON3_ENV),
    )
    .unwrap();
    std::fs::set_permissions(launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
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
pub(crate) fn on_terminal_sized(mut cmd: Command, columns: u16) -> OnTerminal {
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
        .stdin(Stdio::null())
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
