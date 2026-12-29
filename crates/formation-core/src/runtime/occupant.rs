//! Occupant eligibility policy shared across apps.

use formation_store::GroupId;
use formation_store::contract::GroupSeatState;

/// Whether an unretired seat has a session bound to it.
pub(crate) fn holds_session(seat: &GroupSeatState) -> bool {
    seat.retired_at.is_none() && seat.session_id.is_some()
}

/// What a command says when its `--as` names a retired seat. That seat cannot join again, so the
/// remedy is a joined seat eligible for the command, never joining the retired seat.
/// `roster list --active true` also lists planned seats that have not joined, so the joined
/// seats are the ones shown as `online` or `offline`.
pub(crate) fn retired_seat_refusal(seat: &str, group: &GroupId) -> String {
    format!(
        "seat `{seat}` is retired in group `{group}` and cannot join again; \
         retry as a joined seat eligible for this command — \
         `formation roster list --group {group} --active true` also lists planned seats \
         that have not joined, so use a seat with state `online` or `offline`, not `planned`; \
         if the eligible seat is still `planned`, have that seat join first"
    )
}
