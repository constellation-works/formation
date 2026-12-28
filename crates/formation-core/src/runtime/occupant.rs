//! Occupant eligibility policy shared across apps.

use formation_store::contract::GroupSeatState;

/// Whether an unretired seat has a session bound to it.
pub(crate) fn holds_session(seat: &GroupSeatState) -> bool {
    seat.retired_at.is_none() && seat.session_id.is_some()
}
