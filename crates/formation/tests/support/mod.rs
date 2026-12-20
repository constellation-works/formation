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
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

/// Maximum bytes retained from each pipe by the Unix child wait helper.
#[cfg(unix)]
pub(crate) const MAX_CAPTURED_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

/// How long a fixture child may run before the test fails it as hung.
///
/// A loaded runner stretched a child that takes seconds alone past the old 10 s bound, so this
/// leaves room for that. It stays below nextest's 120 s test kill, so a hung child still fails
/// with its own message rather than a killed test.
#[allow(dead_code, reason = "only the update suite waits under this bound")]
pub(crate) const CHILD_DEADLINE: Duration = Duration::from_secs(60);

/// Held shared across every fork this crate's tests start, and exclusively while a fixture
/// executable is open for writing.
///
/// A forked child keeps every descriptor it inherited until its own `exec`. A fork that lands
/// while a fixture is open for writing therefore holds a writable descriptor to that inode after
/// the writer closes it, and executing the fixture fails with `ExecutableFileBusy` until the
/// child execs. Renaming the finished file does not help, because the check is per inode. Keeping
/// forks and writes apart removes the overlap.
static FORK_LOCK: RwLock<()> = RwLock::new(());

/// A forked child held before its `exec`, so it keeps every descriptor it inherited until
/// [`StalledFork::release`]. It is the deterministic form of a sibling test thread's fork.
#[cfg(unix)]
#[allow(dead_code, reason = "only the fork-lock check forks a stalled child")]
pub(crate) struct StalledFork {
    pid: libc::pid_t,
    release: std::fs::File,
    forked: std::fs::File,
}

#[cfg(unix)]
#[allow(dead_code, reason = "only the fork-lock check forks a stalled child")]
impl StalledFork {
    /// Fork a child that stops until released. It forks under the fork lock, as every
    /// [`SpawnedChild`] does, so it waits for a fixture write in progress.
    pub(crate) fn start_locked() -> Self {
        Self::start(true)
    }

    /// Fork the same child without taking the fork lock, as a thread outside this crate's
    /// helpers would.
    pub(crate) fn start_unlocked() -> Self {
        Self::start(false)
    }

    fn start(locked: bool) -> Self {
        use std::os::fd::{AsRawFd, OwnedFd};

        // `std::io::pipe` opens both ends close-on-exec on Linux and macOS alike.
        let pipe = || {
            let (read, write) = std::io::pipe().unwrap();
            (
                std::fs::File::from(OwnedFd::from(read)),
                std::fs::File::from(OwnedFd::from(write)),
            )
        };
        let (forked_read, forked_write) = pipe();
        let (release_read, release_write) = pipe();
        let (forked_fd, release_fd) = (forked_write.as_raw_fd(), release_read.as_raw_fd());
        let _forking = locked.then(forking);
        // SAFETY: the child calls only `write`, `read` and `_exit`, which are
        // async-signal-safe, on descriptors it inherited, then exits.
        let pid = unsafe {
            let pid = libc::fork();
            if pid == 0 {
                let mut byte = 1u8;
                libc::write(forked_fd, (&raw mut byte).cast(), 1);
                libc::read(release_fd, (&raw mut byte).cast(), 1);
                libc::_exit(0);
            }
            pid
        };
        assert!(pid > 0, "fork: {}", std::io::Error::last_os_error());
        Self {
            pid,
            release: release_write,
            forked: forked_read,
        }
    }

    /// Block until the child has forked and holds its descriptors.
    pub(crate) fn wait_forked(&mut self) {
        use std::io::Read;

        let mut byte = [0u8; 1];
        self.forked.read_exact(&mut byte).unwrap();
    }

    /// Let the child exit, closing everything it inherited, and reap it.
    pub(crate) fn release(self) {
        drop(self);
    }
}

#[cfg(unix)]
impl Drop for StalledFork {
    fn drop(&mut self) {
        use std::io::Write;

        // The child reads this byte, or sees the pipe close if the write fails.
        let _ = self.release.write_all(&[1]);
        let mut status = 0;
        // SAFETY: `pid` is this fixture's own child, and `status` is a valid out-pointer.
        unsafe { libc::waitpid(self.pid, &raw mut status, 0) };
    }
}

pub(crate) struct SpawnedChild(Option<Child>);

impl SpawnedChild {
    pub(crate) fn spawn(cmd: &mut Command) -> Self {
        Self::spawn_with_stdin(cmd, Stdio::null())
    }

    #[cfg(unix)]
    #[allow(dead_code, reason = "only fixture tests stream stderr to a file")]
    pub(crate) fn spawn_with_stderr_file(cmd: &mut Command, stderr: std::fs::File) -> Self {
        Self::spawn_with_all_stdio(cmd, Stdio::null(), Stdio::piped(), Stdio::from(stderr))
    }

    #[cfg(unix)]
    #[allow(dead_code, reason = "only fixture tests own a terminal writer")]
    pub(crate) fn spawn_with_terminal_stdout(cmd: &mut Command, stdout: std::fs::File) -> Self {
        Self::spawn_with_stdio(cmd, Stdio::null(), Stdio::from(stdout))
    }

    #[allow(dead_code, reason = "only roster parser tests keep stdin open")]
    pub(crate) fn spawn_with_stdin(cmd: &mut Command, stdin: Stdio) -> Self {
        Self::spawn_with_stdio(cmd, stdin, Stdio::piped())
    }

    fn spawn_with_stdio(cmd: &mut Command, stdin: Stdio, stdout: Stdio) -> Self {
        Self::spawn_with_all_stdio(cmd, stdin, stdout, Stdio::piped())
    }

    fn spawn_with_all_stdio(cmd: &mut Command, stdin: Stdio, stdout: Stdio, stderr: Stdio) -> Self {
        cmd.stdin(stdin).stdout(stdout).stderr(stderr);
        // The program may be a fixture the test just wrote, which a fork elsewhere can briefly
        // hold open for writing. The fork lock keeps such forks out of a write, and the retry
        // covers a holder outside this crate's helpers.
        let child = retry_busy(|| {
            let _forking = forking();
            cmd.spawn()
        })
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

    #[cfg(unix)]
    #[allow(dead_code, reason = "only fixture tests inspect a terminal writer")]
    pub(crate) fn is_running(&mut self) -> bool {
        self.0.as_mut().unwrap().try_wait().unwrap().is_none()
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
    pub(crate) fn wait_within(self, timeout: Duration) -> Output {
        self.collect(None, timeout)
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

    /// Wait for the child and drain its pipes until `timeout`, reaping it on any failure.
    ///
    /// `terminal` carries the controlling side of a pseudo-terminal the child's stdout was set to,
    /// along with a keep-alive handle to the child side. It is read in place of the stdout pipe;
    /// once the child has exited and buffered output drains, the keep-alive handle is dropped so
    /// the stream still waits for any other open writers and ends only on EOF or `EIO`.
    #[cfg(unix)]
    fn collect(self, terminal: Option<Terminal>, timeout: Duration) -> Output {
        self.collect_with(terminal, timeout, |_| {}, |_, _, _| {})
    }

    #[cfg(unix)]
    fn collect_with(
        mut self,
        terminal: Option<Terminal>,
        timeout: Duration,
        mut on_terminal_drained: impl FnMut(&[u8]),
        mut on_timeout: impl FnMut(bool, bool, bool),
    ) -> Output {
        use std::io::Read;
        use std::os::fd::AsRawFd;

        let child = self.0.as_mut().unwrap();
        let on_terminal = terminal.is_some();
        let (mut stdout, mut terminal_slave) = match terminal {
            Some(terminal) => (terminal.master, Some(terminal.slave)),
            None => (
                std::fs::File::from(std::os::fd::OwnedFd::from(child.stdout.take().unwrap())),
                None,
            ),
        };
        let mut stderr = child.stderr.take();
        let fds: Vec<libc::c_int> = std::iter::once(stdout.as_raw_fd())
            .chain(stderr.as_ref().map(AsRawFd::as_raw_fd))
            .collect();
        for fd in fds {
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
        let mut stderr_open = stderr.is_some();
        let mut status = None;
        let start = Instant::now();
        loop {
            // Observe the exit before reading: the direct child's output is all written by then,
            // so draining to `WouldBlock` finishes what that child wrote before releasing the
            // parent's keep-alive handle.
            if status.is_none() {
                status = self.0.as_mut().unwrap().try_wait().unwrap();
            }
            let exited = status.is_some();
            let mut progressed = false;
            let mut streams = [
                (
                    "stdout",
                    Some(&mut stdout as &mut dyn Read),
                    &mut out,
                    &mut stdout_open,
                ),
                (
                    "stderr",
                    stderr.as_mut().map(|pipe| pipe as &mut dyn Read),
                    &mut err,
                    &mut stderr_open,
                ),
            ];
            for (name, pipe, bytes, open) in &mut streams {
                if **open && let Some(pipe) = pipe.as_mut() {
                    let mut buffer = [0; 8192];
                    match pipe.read(&mut buffer) {
                        // A terminal reads nothing, not end of file, while its child still runs.
                        Ok(0) if on_terminal && *name == "stdout" && !exited => {}
                        // Releasing the keep-alive handle after the leader exits lets a follow-up
                        // read observe whether any remaining writer keeps the terminal open.
                        Ok(0) if on_terminal && *name == "stdout" && terminal_slave.is_some() => {
                            terminal_slave.take();
                            progressed = true;
                            on_terminal_drained(bytes);
                        }
                        Ok(0) => **open = false,
                        Ok(count) => {
                            if count > MAX_CAPTURED_OUTPUT_BYTES - bytes.len() {
                                panic!(
                                    "child {name} output exceeded the {MAX_CAPTURED_OUTPUT_BYTES}-byte capture limit"
                                );
                            }
                            bytes.extend_from_slice(&buffer[..count]);
                            progressed = true;
                        }
                        // After the leader exits and buffered output drains, drop the parent's
                        // keep-alive handle instead of closing stdout; EOF or `EIO` ends the
                        // stream once every remaining writer has closed its side too.
                        Err(error)
                            if on_terminal
                                && *name == "stdout"
                                && exited
                                && error.kind() == std::io::ErrorKind::WouldBlock =>
                        {
                            if terminal_slave.take().is_some() {
                                progressed = true;
                            }
                            on_terminal_drained(bytes);
                        }
                        // A terminal reports a closed child side as `EIO` (Linux) or `Ok(0)`
                        // (macOS) once no writer holds the slave side open.
                        Err(error)
                            if on_terminal
                                && *name == "stdout"
                                && exited
                                && error.raw_os_error() == Some(libc::EIO) =>
                        {
                            **open = false;
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(error) => panic!("read child output: {error}"),
                    }
                }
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
            if start.elapsed() >= timeout {
                on_timeout(exited, stdout_open, stderr_open);
                panic!("child or output did not finish within {timeout:?}");
            }
            if !progressed {
                std::thread::sleep(Duration::from_millis(2));
            }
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

/// Controlling and child sides of an open pseudo-terminal passed into [`SpawnedChild::collect`].
#[cfg(unix)]
struct Terminal {
    master: std::fs::File,
    // Keep the parent's copy of the child side open until the leader exits and buffered output
    // drains, because macOS discards unread terminal output when the last child descriptor closes.
    slave: std::fs::File,
}

fn forking() -> RwLockReadGuard<'static, ()> {
    FORK_LOCK
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn writing() -> RwLockWriteGuard<'static, ()> {
    FORK_LOCK
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Run `operation`, repeating it while it fails with `ExecutableFileBusy`.
///
/// This backs up [`write_executable`] for a writer outside this crate's fork lock, such as a
/// descriptor another process holds. The file frees as soon as that holder execs.
#[allow(
    dead_code,
    reason = "test crates that run no fixture executable skip this"
)]
pub(crate) fn retry_busy<T>(
    mut operation: impl FnMut() -> std::io::Result<T>,
) -> std::io::Result<T> {
    for _ in 0..20 {
        match operation() {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(25));
            }
            result => return result,
        }
    }
    operation()
}

/// Write `bytes` to `path` as an executable, creating its parent directories.
///
/// No fork starts while the file is open, so no child can hold it for writing once this returns.
#[allow(
    dead_code,
    reason = "only suites that write fixture executables use this"
)]
pub(crate) fn write_executable(path: &std::path::Path, bytes: &[u8]) {
    write_executable_while_open(path, bytes, || {});
}

/// [`write_executable`], calling `while_open` once the bytes are written and before the file is
/// closed, so a test can act at the moment a fork would be unsafe.
#[allow(dead_code, reason = "only the fork-lock check needs the open window")]
pub(crate) fn write_executable_while_open(
    path: &std::path::Path,
    bytes: &[u8],
    while_open: impl FnOnce(),
) {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let _exclusive = writing();
    let mut file = std::fs::File::create(path).unwrap();
    file.write_all(bytes).unwrap();
    while_open();
    drop(file);
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Whether a fork would have to wait, as it does while a fixture executable is open for writing.
#[allow(dead_code, reason = "only the fork-lock check reads this")]
pub(crate) fn forks_excluded() -> bool {
    FORK_LOCK.try_read().is_err()
}

/// Run `path` once, reporting a failed `exec` instead of retrying it.
#[allow(dead_code, reason = "only the fork-lock check execs without a retry")]
pub(crate) fn exec_once(path: &std::path::Path) -> std::io::Result<ExitStatus> {
    let _forking = forking();
    Command::new(path).status()
}

/// Feed a prepared file to the child so a stalled reader cannot block input delivery.
#[allow(
    dead_code,
    reason = "fixtures with prepared input need bounded child ownership"
)]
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

/// Run `cmd` on a 120-column pseudo-terminal while holding an extra writer handle to the slave
/// side, calling `on_drained` on empty master reads after the direct child exits.
#[cfg(unix)]
#[allow(
    dead_code,
    reason = "only fixture tests simulate a remaining PTY writer"
)]
pub(crate) fn on_terminal_with_extra_writer(
    cmd: Command,
    timeout: Duration,
    on_drained: impl FnMut(&[u8], &mut Option<std::fs::File>),
) -> OnTerminal {
    run_on_terminal(cmd, 120, Stdio::null(), timeout, true, on_drained)
}

/// Exercise a PTY with an independently owned process holding its slave side.
#[cfg(unix)]
#[allow(
    dead_code,
    reason = "only the fixture timeout test needs this checkpoint"
)]
pub(crate) fn terminal_with_owned_writer(
    mut leader: Command,
    setup: impl FnOnce(std::fs::File),
    on_timeout: impl FnMut(bool, bool, bool),
) {
    let (master, slave) = open_terminal(120);
    setup(slave.try_clone().unwrap());
    let child = SpawnedChild::spawn_with_stdio(
        &mut leader,
        Stdio::null(),
        Stdio::from(slave.try_clone().unwrap()),
    );
    drop(leader);
    child.collect_with(
        Some(Terminal { master, slave }),
        Duration::from_secs(1),
        |_| {},
        on_timeout,
    );
}

#[cfg(unix)]
fn on_terminal_from(cmd: Command, columns: u16, stdin: Stdio) -> OnTerminal {
    run_on_terminal(
        cmd,
        columns,
        stdin,
        Duration::from_secs(10),
        false,
        |_, _| {},
    )
}

#[cfg(unix)]
fn run_on_terminal(
    mut cmd: Command,
    columns: u16,
    stdin: Stdio,
    timeout: Duration,
    hold_extra_writer: bool,
    mut on_drained: impl FnMut(&[u8], &mut Option<std::fs::File>),
) -> OnTerminal {
    let (master, slave) = open_terminal(columns);
    let mut extra_writer = hold_extra_writer.then(|| slave.try_clone().unwrap());
    // The child gets a copy of its end, and `Terminal` keeps `slave` until the leader exits and
    // buffered output drains. macOS discards a terminal's unread output when its last end closes,
    // and releasing `slave` only after draining still lets any other writer continue until EOF.
    let child_end = slave.try_clone().unwrap();
    let child = SpawnedChild::spawn_with_stdio(&mut cmd, stdin, Stdio::from(child_end));
    // The command still holds the child's copy of its end. Dropping it leaves only `slave` open.
    drop(cmd);
    let output = child.collect_with(
        Some(Terminal { master, slave }),
        timeout,
        |captured| {
            on_drained(captured, &mut extra_writer);
        },
        |_, _, _| {},
    );
    OnTerminal {
        status: output.status,
        stdout: String::from_utf8(output.stdout)
            .unwrap()
            .replace("\r\n", "\n"),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

#[cfg(unix)]
fn open_terminal(columns: u16) -> (std::fs::File, std::fs::File) {
    use std::os::fd::AsRawFd;

    let (master, slave) = open_terminal_fds();
    let size = libc::winsize {
        ws_row: 24,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: `slave` is an open terminal, and `size` outlives the call that reads it.
    let resized = unsafe { libc::ioctl(slave.as_raw_fd(), libc::TIOCSWINSZ, &raw const size) };
    assert_eq!(resized, 0, "{}", std::io::Error::last_os_error());
    (std::fs::File::from(master), std::fs::File::from(slave))
}

#[cfg(target_os = "linux")]
fn open_terminal_fds() -> (std::os::fd::OwnedFd, std::os::fd::OwnedFd) {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    // Open both ends with `O_CLOEXEC` so parallel test threads that spawn long-lived children
    // cannot inherit the terminal descriptors across `exec` and hold EOF open past the timeout.
    // SAFETY: `posix_openpt` takes only flag bits and returns a new descriptor or -1.
    let master_fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
    assert!(
        master_fd >= 0,
        "posix_openpt: {}",
        std::io::Error::last_os_error()
    );
    // SAFETY: `master_fd` is a newly opened descriptor owned only here.
    let master = unsafe { OwnedFd::from_raw_fd(master_fd) };
    // SAFETY: `master` is a valid unlocked PTY primary descriptor.
    assert_eq!(
        unsafe { libc::grantpt(master.as_raw_fd()) },
        0,
        "grantpt: {}",
        std::io::Error::last_os_error()
    );
    // SAFETY: `master` is a valid PTY primary descriptor.
    assert_eq!(
        unsafe { libc::unlockpt(master.as_raw_fd()) },
        0,
        "unlockpt: {}",
        std::io::Error::last_os_error()
    );
    let mut name = [0 as libc::c_char; 128];
    // SAFETY: `master` is a valid PTY primary descriptor and `name` is a writable buffer of `len`.
    let named = unsafe { libc::ptsname_r(master.as_raw_fd(), name.as_mut_ptr(), name.len()) };
    assert_eq!(named, 0, "ptsname_r: {}", std::io::Error::last_os_error());
    // SAFETY: `ptsname_r` NUL-terminates `name` on success.
    let slave_fd = unsafe {
        libc::open(
            name.as_ptr(),
            libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC,
        )
    };
    assert!(
        slave_fd >= 0,
        "open pty slave: {}",
        std::io::Error::last_os_error()
    );
    // SAFETY: `slave_fd` is a newly opened descriptor owned only here.
    let slave = unsafe { OwnedFd::from_raw_fd(slave_fd) };
    (master, slave)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn open_terminal_fds() -> (std::os::fd::OwnedFd, std::os::fd::OwnedFd) {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    let _exclusive = writing();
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
    for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
        // SAFETY: `fd` is a live descriptor opened above.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        assert!(
            flags >= 0,
            "get fd flags: {}",
            std::io::Error::last_os_error()
        );
        // SAFETY: setting `FD_CLOEXEC` does not invalidate `fd`.
        let set = unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) };
        assert!(
            set >= 0,
            "set fd flags: {}",
            std::io::Error::last_os_error()
        );
    }
    (master, slave)
}

/// Give close commands a private installed executable for their host configuration.
#[allow(dead_code, reason = "only group close fixtures use this installation")]
pub(crate) fn close_binary(root: &cw_testkit::TempRoot) -> std::path::PathBuf {
    let directory = root.path().join("installed");
    std::fs::create_dir_all(&directory).unwrap();
    let tool = directory.join("formation");
    if !tool.exists() {
        let source = env!("CARGO_BIN_EXE_formation");
        if std::fs::hard_link(source, &tool).is_err() {
            std::fs::copy(source, &tool).unwrap();
        }
    }
    tool
}

/// Install a read-only fence provider and trusted owner declaration beside the executable.
#[allow(dead_code, reason = "only group close fixtures use this adapter")]
pub(crate) fn close_fence(root: &cw_testkit::TempRoot, active: bool, valid_until: i64) {
    let tool = close_binary(root);
    let directory = tool.parent().unwrap();
    let script = br#"#!/bin/sh
[ "$1" = status ] && [ "$2" = --group ] && [ "$3" = g-23 ] &&
[ "$4" = --revision ] && [ "$5" = 2 ] && [ "$6" = --fence ] &&
[ "$7" = close-fence ] || exit 1
cat "${0%/*}/fence-observation.json"
"#;
    if !directory.join("formation-close-fence").exists() {
        write_executable(&directory.join("formation-close-fence"), script);
    }
    std::fs::write(
        directory.join("formation-close-fence-owner"),
        "external-owner\n",
    )
    .unwrap();
    let observation = serde_json::json!({
        "id": "close-fence", "owner": "external-owner", "group": "g-23",
        "revision": 2, "active": active, "valid_until": valid_until, "active_writers": []
    });
    std::fs::write(
        directory.join("fence-observation.json"),
        observation.to_string(),
    )
    .unwrap();
}
