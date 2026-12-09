//! Track the processes a fixture's helper leaves behind, and start Python fixtures.
//!
//! Two test binaries use these helpers: `mail.rs` runs its Scribe integration fixtures with them,
//! and `fixture.rs` tests the helpers themselves. Other binaries that include `support` compile
//! this module without using these items.
#![allow(dead_code, reason = "only some test binaries use these fixtures")]

use std::path::{Path, PathBuf};
#[cfg(not(target_os = "linux"))]
use std::process::Command;
use std::time::{Duration, Instant};

#[cfg(unix)]
pub(crate) const PYTHON3_ENV: &str = "FORMATION_TEST_PYTHON3";

/// Python that records the calling process's identity, for a fixture to run as
/// `record_identity(path)`.
///
/// The file holds `<pid> <start token>` and appears whole, so a reader never sees half a record.
/// The recorder needs nothing from `PATH`: without `/proc` it runs `ps` by absolute path.
#[cfg(unix)]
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
pub(crate) struct ProcessGuard(PathBuf);

#[cfg(unix)]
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
pub(crate) fn python3() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    python3_from_path(&path)
}

/// The first executable `python3` in the supplied `PATH`.
#[cfg(unix)]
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
