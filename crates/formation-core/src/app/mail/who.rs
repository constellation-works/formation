use formation_store::contract::{GENERAL, rfc3339};
use formation_store::{GroupId, HomeStore};

use super::{ADMIRAL, Error, Outcome, SeatMailbox, SeatRef, SeatStatus, reach, touch_group};
use crate::runtime;

pub(super) fn run(
    home: &HomeStore,
    group: &GroupId,
    caller: SeatRef<'_>,
    now: i64,
) -> Result<Outcome, Error> {
    home.write_group(group, |tx| {
        touch_group(tx, caller, now)?;
        let mut mailboxes = tx.seats().mailboxes()?;
        if !mailboxes.iter().any(|mailbox| mailbox.name == GENERAL) {
            mailboxes.push(tx.messages().operator_mailbox(GENERAL)?);
            mailboxes.sort_by(|left, right| left.name.cmp(&right.name));
        }
        let seats = statuses(mailboxes, now)
            .into_iter()
            .map(|status| {
                let reach = reach::read(tx, &status.name, now)?;
                Ok(SeatMailbox {
                    status,
                    recipient_state: reach.map(|(_, state)| state),
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Outcome::Seats(seats))
    })
}

/// When a seat was last active, or `None` when it never was.
pub(super) fn active_at(seen: i64) -> Option<String> {
    (seen > 0).then(|| rfc3339(seen)).flatten()
}

pub(crate) fn statuses(
    mailboxes: Vec<formation_store::contract::Mailbox>,
    now: i64,
) -> Vec<SeatStatus> {
    mailboxes
        .into_iter()
        .map(|mailbox| {
            let held = (!matches!(mailbox.name.as_str(), ADMIRAL | GENERAL))
                .then(|| runtime::held(mailbox.seen, now));
            SeatStatus {
                name: mailbox.name,
                undelivered: mailbox.undelivered,
                unacknowledged: mailbox.unacknowledged,
                held,
                seen: active_at(mailbox.seen),
            }
        })
        .collect()
}
