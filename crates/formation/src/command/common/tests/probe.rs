#[cfg(unix)]
use formation_core::app::watch::{ProbeLimits, ProbeOutput};
use std::io;
#[cfg(unix)]
use std::process::Command as ProcessCommand;
use std::sync::mpsc;
#[cfg(unix)]
use std::time::Duration;

use crate::command::common::probe::collect_readers;
#[cfg(unix)]
use crate::command::common::probe::run_with_policy;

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
        match run_with_policy(process, limits, &|| false, scribe) {
            ProbeOutput::Failed(message) => assert_eq!(message, expected),
            ProbeOutput::Success { .. } | ProbeOutput::Cancelled => {
                panic!("expected a deadline failure")
            }
        }
    }
}

#[test]
fn drain_failure_names_the_lookup_without_changing_probe_errors() {
    for (scribe, expected) in [
        (true, "timed out draining scribe lookup output"),
        (false, "timed out draining probe output"),
    ] {
        let (sender, receiver) = mpsc::channel();
        drop(sender);
        match collect_readers(&receiver, scribe) {
            Err(message) => assert_eq!(message, expected),
            Ok(_) => panic!("expected a drain failure"),
        }
    }
}

#[test]
fn reader_error_names_scribe_and_preserves_the_cause() {
    for (scribe, expected) in [
        (true, "failed to read scribe lookup output: broken pipe"),
        (false, "broken pipe"),
    ] {
        let (sender, receiver) = mpsc::channel();
        assert!(
            sender
                .send((0, Err(io::Error::other("broken pipe"))))
                .is_ok()
        );
        match collect_readers(&receiver, scribe) {
            Err(message) => assert_eq!(message, expected),
            Ok(_) => panic!("expected a reader failure"),
        }
    }
}
