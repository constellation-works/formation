use formation_store::{GroupId, HomeStore};

use super::{Error, Outcome, SeatRef, Store, refused, touch, touch_group_with_generation};

pub(super) fn run(
    store: &Store,
    caller: SeatRef<'_>,
    now: i64,
    receipt: i64,
) -> Result<Outcome, Error> {
    store.write(|tx| {
        let seat = touch(tx, caller, now)?;
        if tx.messages().ack(&seat, receipt)? {
            Ok(Outcome::Ack(receipt))
        } else {
            Err(refused(
                "unknown_receipt",
                "receipt not found in this inbox",
            ))
        }
    })
}

pub(super) fn run_group(
    home: &HomeStore,
    group: &GroupId,
    caller: SeatRef<'_>,
    now: i64,
    receipt: i64,
) -> Result<Outcome, Error> {
    home.write_group(group, |tx| {
        let (seat, generation) = touch_group_with_generation(tx, caller, now)?;
        let acked = match generation {
            Some(expected_generation) => {
                tx.messages()
                    .ack_for_generation(&seat, expected_generation, receipt)?
            }
            None => tx.messages().ack(&seat, receipt)?,
        };
        if acked {
            Ok(Outcome::Ack(receipt))
        } else {
            Err(refused(
                "unknown_receipt",
                "receipt not found in this inbox",
            ))
        }
    })
}
