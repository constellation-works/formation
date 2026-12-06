#[cfg(unix)]
use formation_core::app::watch::{ProbeLimits, ProbeOutput};
#[cfg(unix)]
use std::process::Command as ProcessCommand;
#[cfg(unix)]
use std::time::Duration;

use crate::command::common::probe::test_collect_readers;
#[cfg(unix)]
use crate::command::common::probe::{run_process, run_scribe_process};

#[cfg(unix)]
#[test]
fn process_deadline_names_the_lookup_without_changing_probe_errors() {
    for (scribe, expected) in [
        (true, "scribe lookup timed out after 0 seconds"),
        (false, "probe timed out after 0 seconds"),
    ] {
        let mut process = ProcessCommand::new("/bin/sh");
        process.args(["-c", "exec sleep 10"]);
        let limits = ProbeLimits {
            probe_timeout: Duration::ZERO,
            command_remaining: None,
        };
        let outcome = if scribe {
            run_scribe_process(process, limits)
        } else {
            run_process(process, limits, &|| false)
        };
        match outcome {
            ProbeOutput::Failed(message) => assert_eq!(message, expected),
            ProbeOutput::Success { .. } | ProbeOutput::Cancelled => {
                panic!("expected a deadline failure")
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn spawn_failure_names_the_adapter_and_preserves_the_cause() {
    for (scribe, name) in [(true, "scribe lookup"), (false, "probe")] {
        let process = ProcessCommand::new("/nonexistent/formation-probe-test");
        let limits = ProbeLimits {
            probe_timeout: Duration::from_secs(1),
            command_remaining: None,
        };
        let outcome = if scribe {
            run_scribe_process(process, limits)
        } else {
            run_process(process, limits, &|| false)
        };
        match outcome {
            ProbeOutput::Failed(message) => assert_eq!(
                message,
                format!(
                    "failed to start {name}: {}",
                    std::io::Error::from_raw_os_error(libc::ENOENT)
                )
            ),
            ProbeOutput::Success { .. } | ProbeOutput::Cancelled => {
                panic!("expected a spawn failure")
            }
        }
    }
}

// The reader-error path of `collect_readers` has no test through `run_process` or
// `run_scribe_process`: a pipe read from a live child fails only on an I/O fault the OS gives no
// portable way to provoke, and the function stays private to the adapter. Its contract, for a
// reviewer to check against `probe.rs`: the Scribe lookup reports `failed to read scribe lookup
// output: <cause>` and the plain probe reports the bare cause.

#[test]
fn drain_timeout_names_the_lookup_without_changing_probe_errors() {
    for (scribe, expected) in [
        (true, "timed out draining scribe lookup output"),
        (false, "timed out draining probe output"),
    ] {
        // One reader completes while the other remains live and stalled. Holding the sender
        // makes timeout, rather than channel disconnection, the only possible outcome.
        let (sender, receiver) = std::sync::mpsc::sync_channel(2);
        assert!(sender.send((0, Ok(Vec::new()))).is_ok());
        let outcome = test_collect_readers(&receiver, scribe);
        drop(sender);
        assert_eq!(outcome, Err(expected.to_owned()));
    }
}
