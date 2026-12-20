//! Pure mail validation.

use formation_store::contract::roster::Rank;

use super::{ADMIRAL, Error, refused};
use crate::app::roster::catalog;

pub(super) fn name(name: &str) -> Result<(), Error> {
    if formation_store::contract::bounded_identifier(name) {
        Ok(())
    } else {
        Err(refused(
            "invalid_identifier",
            "invalid identifier (use 1-96 letters, digits, hyphens or underscores)",
        ))
    }
}

/// No session joins the admiral's seat: it is in every room already.
pub(super) fn unreserved(name: &str) -> Result<(), Error> {
    if name == ADMIRAL {
        return Err(refused(
            "reserved_seat",
            "`admiral` is the operator's reserved seat; join under another name",
        ));
    }
    Ok(())
}

/// Versioned groups reserve operator, unit-kind and removed-rank names and admit no private seat.
pub(super) fn unreserved_group(name: &str) -> Result<(), Error> {
    if name == Rank::Private.as_str() {
        return Err(refused(
            "private_no_seat",
            "private subagents hold no Formation seat, mailbox, grant or independent assignment",
        ));
    }
    if catalog::is_reserved_id(name) {
        return Err(refused(
            "reserved_seat",
            format!("`{name}` is reserved and cannot be joined as a seat in a versioned group"),
        ));
    }
    Ok(())
}

pub(super) fn body(text: &str) -> Result<(), Error> {
    if text.trim().is_empty() || text.len() > 8192 {
        return Err(refused(
            "invalid_body",
            "body must contain text and fit within 8192 bytes",
        ));
    }
    Ok(())
}
