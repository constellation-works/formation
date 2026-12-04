//! Sender-scoped envelope identifier reservation.

#[cfg(test)]
mod tests;

use cw_base::{Error, Kind};
use formation_store::Tx;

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

pub(crate) fn advance_sequence(sequence: &mut i64) -> Result<(), Error> {
    *sequence = sequence.checked_add(1).ok_or_else(|| {
        Error::new(
            Kind::Internal,
            "mail_identifier_exhausted",
            std::io::Error::other("could not reserve an envelope identifier"),
        )
    })?;
    Ok(())
}
