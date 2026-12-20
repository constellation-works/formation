//! Sender-scoped envelope identifier reservation.

use cw_base::{Error, Kind};
use formation_store::{GroupTx, Tx};

/// Reserve the first unoccupied `{prefix}-{n}` id for `sender`, starting at `sequence`.
///
/// The returned id keeps `sequence` where it is. A caller inserts the envelope before it
/// reserves again, so the next call finds that id occupied and steps past it. The sequence
/// therefore moves only when another id is needed; reserving the last free `i64::MAX` id is
/// not an error by itself.
pub(crate) fn reserve_envelope_id(
    tx: &Tx<'_>,
    sender: &str,
    sequence: &mut i64,
    prefix: &str,
) -> Result<String, Error> {
    loop {
        let id = format!("{prefix}-{sequence}");
        if tx.messages().prior_delivery(sender, &id)?.is_none() {
            return Ok(id);
        }
        advance_sequence(sequence)?;
    }
}

/// Reserve the first unoccupied `{prefix}-{n}` id for `sender` strictly within a group
/// transaction, starting at `sequence`.
pub(crate) fn reserve_group_envelope_id(
    tx: &GroupTx<'_>,
    sender: &str,
    sequence: &mut i64,
    prefix: &str,
) -> Result<String, Error> {
    loop {
        let id = format!("{prefix}-{sequence}");
        if tx.messages().prior_delivery(sender, &id)?.is_none() {
            return Ok(id);
        }
        advance_sequence(sequence)?;
    }
}

fn advance_sequence(sequence: &mut i64) -> Result<(), Error> {
    *sequence = sequence.checked_add(1).ok_or_else(|| {
        Error::new(
            Kind::Internal,
            "mail_identifier_exhausted",
            std::io::Error::other("could not reserve an envelope identifier"),
        )
    })?;
    Ok(())
}
