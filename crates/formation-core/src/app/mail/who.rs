use formation_store::contract::GENERAL;
use formation_store::{GroupId, HomeStore};

use super::{Error, Outcome, SeatMailbox, SeatRef, reach, touch_group};
use crate::runtime::presence::mailbox_statuses;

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
        let seats = mailbox_statuses(mailboxes, now)
            .into_iter()
            .map(|status| {
                let reach = reach::read(tx, &status.name, now)?;
                Ok(SeatMailbox {
                    codex: reach
                        .as_ref()
                        .is_some_and(|(seat, _)| super::codex::observed(seat)),
                    status,
                    recipient_state: reach.map(|(_, state)| state),
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Outcome::Seats(seats))
    })
}
