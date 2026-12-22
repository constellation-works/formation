//! Mail reads of a legacy room, which record no presence, delivery or audit event.

use formation_store::Snapshot;

use super::{Error, Outcome, SeatRef, inbox, read_seat, who};

/// Every joined seat as the room last recorded it. Nobody waits on a legacy room's mailboxes.
pub(super) fn who(snapshot: &Snapshot, caller: SeatRef<'_>, now: i64) -> Result<Outcome, Error> {
    let _ = read_seat(snapshot, caller)?;
    let mut seats = who::statuses(snapshot.seats().mailboxes()?, now);
    for seat in &mut seats {
        seat.held = seat.held.map(|_| false);
    }
    Ok(Outcome::Seats(seats))
}

/// The mail the seat never acknowledged. No more can arrive, so a wait ends at once.
pub(super) fn inbox(snapshot: &Snapshot, caller: SeatRef<'_>) -> Result<Outcome, Error> {
    let seat = read_seat(snapshot, caller)?;
    let messages = inbox::read_snapshot(snapshot, &seat)?;
    Ok(Outcome::Inbox { seat, messages })
}
