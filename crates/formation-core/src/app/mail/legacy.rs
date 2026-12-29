//! Mail reads of a legacy room, which record no presence, delivery or audit event.

use formation_store::Snapshot;

use super::{Error, Outcome, Reach, SeatMailbox, SeatRef, inbox, read_seat};
use crate::runtime::presence::mailbox_statuses;

/// Every joined seat as the room last recorded it. Nobody waits on a legacy room's mailboxes.
pub(super) fn who(snapshot: &Snapshot, caller: SeatRef<'_>, now: i64) -> Result<Outcome, Error> {
    let _ = read_seat(snapshot, caller)?;
    let seats = mailbox_statuses(snapshot.seats().mailboxes()?, now)
        .into_iter()
        .map(|mut status| {
            status.held = status.held.map(|_| false);
            let recipient_state = status.held.map(|_| Reach::Away);
            SeatMailbox {
                codex: false,
                status,
                recipient_state,
            }
        })
        .collect();
    Ok(Outcome::Seats(seats))
}

/// The mail the seat never acknowledged. No more can arrive, so a wait ends at once.
pub(super) fn inbox(snapshot: &Snapshot, caller: SeatRef<'_>) -> Result<Outcome, Error> {
    let seat = read_seat(snapshot, caller)?;
    let messages = inbox::read_snapshot(snapshot, &seat)?;
    Ok(Outcome::Inbox { seat, messages })
}
