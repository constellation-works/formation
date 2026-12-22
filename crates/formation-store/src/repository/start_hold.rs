//! Per-seat start locks under `<home>/starts/<group id>/`.
//!
//! A host request runs outside any database transaction, so two `group start` runs could each
//! find one seat's start missing and launch it. The run that sends a seat's host requests holds
//! the advisory lock on `<seat>.lock` from before it reads the start until its last host reply is
//! recorded. The kernel releases the lock when that process dies, so an interrupted request can be
//! reconciled by the next run, and only by one. The lock file is never deleted; group and seat IDs
//! preserve case even on a case-insensitive volume.

use cw_base::Error;
use std::path::Path;
use std::time::Duration;

use crate::contract::{GroupId, bounded_identifier};
use crate::error::Failure;

/// A live holder is sending host requests that may take minutes, so a second run reports the seat
/// at once instead of queueing behind it.
const LOCK_WAIT: Duration = Duration::ZERO;

/// Identifiers exclude `~`, so an escaped capital cannot alias a literal sequence.
/// Even a 96-byte all-uppercase identifier fits in a single filename with its suffix.
fn lock_name(id: &str) -> String {
    let mut name = String::with_capacity(id.len());
    for ch in id.chars() {
        if ch.is_ascii_uppercase() {
            name.push('~');
        }
        name.push(ch.to_ascii_lowercase());
    }
    name
}

/// Run `apply` while holding the start lock of `seat` in `group`.
pub(crate) fn hold<T>(
    home: &Path,
    group: &GroupId,
    seat: &str,
    apply: impl FnOnce() -> Result<T, Error>,
) -> Result<T, Error> {
    if !bounded_identifier(seat) {
        return Err(Failure::InvalidGroupInput("seat name must be a bounded identifier").into());
    }
    let starts = home.join("starts");
    let dir = starts.join(lock_name(group.as_str()));
    for dir in [&starts, &dir] {
        if !cw_fs::inspect_dir(dir).map_err(Failure::from)? {
            cw_fs::create_private_dir(dir).map_err(Failure::from)?;
            let _ = cw_fs::inspect_dir(dir).map_err(Failure::from)?;
        }
    }
    let label = format!("group start {group} --seat {seat}");
    let path = dir.join(format!("{}.lock", lock_name(seat)));
    let _lock = match cw_fs::Lock::acquire(&path, &label, LOCK_WAIT) {
        Ok(lock) => lock,
        Err(error @ cw_fs::Error::Locked { .. }) => {
            return Err(Failure::SeatStartInFlight {
                seat: seat.to_owned(),
                detail: error.to_string(),
            }
            .into());
        }
        Err(error) => return Err(Failure::from(error).into()),
    };
    apply()
}
