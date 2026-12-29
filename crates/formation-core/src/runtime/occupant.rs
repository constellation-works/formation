//! Occupant eligibility policy shared across apps.

use formation_store::GroupId;
use formation_store::contract::GroupSeatState;

/// Whether an unretired seat has a session bound to it.
pub(crate) fn holds_session(seat: &GroupSeatState) -> bool {
    seat.retired_at.is_none() && seat.session_id.is_some()
}

/// What a command says when its `--as` names a retired seat. That seat cannot join again, so the
/// remedy is another seat, never `mail join`.
pub(crate) fn retired_seat_refusal(seat: &str, group: &GroupId) -> String {
    format!(
        "seat `{seat}` is retired in group `{group}` and cannot join again; \
         `formation roster list --group {group} --active true` lists the active seats"
    )
}
