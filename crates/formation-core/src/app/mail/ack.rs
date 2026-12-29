use formation_store::{GroupId, HomeStore};

use super::{Error, Outcome, SeatRef, refused, touch_group_with_generation};

pub(super) fn run(
    home: &HomeStore,
    group: &GroupId,
    caller: SeatRef<'_>,
    now: i64,
    receipts: Vec<i64>,
) -> Result<Outcome, Error> {
    home.write_group(group, |tx| {
        let (seat, generation) = touch_group_with_generation(tx, caller, now)?;
        for &receipt in &receipts {
            let acked = match generation {
                Some(expected_generation) => {
                    tx.messages()
                        .ack_for_generation(&seat, expected_generation, receipt)?
                }
                None => tx.messages().ack(&seat, receipt)?,
            };
            if !acked {
                return Err(refused(
                    "unknown_receipt",
                    format!("receipt {receipt} not found in this inbox; nothing was acknowledged"),
                ));
            }
        }
        Ok(Outcome::Ack(receipts))
    })
}
