use formation_store::contract::{GENERAL, rfc3339};
use formation_store::{GroupId, HomeStore};

use super::{ADMIRAL, Error, Outcome, SeatRef, SeatStatus, Store, touch, touch_group};
use crate::runtime;

pub(super) fn run(store: &Store, caller: SeatRef<'_>, now: i64) -> Result<Outcome, Error> {
    store.write(|tx| {
        touch(tx, caller, now)?;
        let seats = statuses(tx.seats().mailboxes()?, now);
        Ok(Outcome::Seats(seats))
    })
}

pub(super) fn run_group(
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
        let seats = statuses(mailboxes, now);
        Ok(Outcome::Seats(seats))
    })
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
                seen: if mailbox.seen > 0 {
                    rfc3339(mailbox.seen)
                } else {
                    None
                },
            }
        })
        .collect()
}
