//! Lifecycle values read from a legacy room.

use cw_base::Error;
use formation_store::contract::rfc3339;

/// The two room lifecycle states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// No close has been recorded.
    Active,
    /// The first close has been recorded.
    Closed,
}

impl Status {
    pub(super) fn from_closed(closed: bool) -> Self {
        if closed { Self::Closed } else { Self::Active }
    }

    /// The public status token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Closed => "closed",
        }
    }
}

/// Counts for the list's seats column.
#[derive(serde::Serialize)]
pub struct SeatCounts {
    /// Planned seats whose last presence is still fresh.
    pub held: usize,
    /// Planned seat count, absent when no roster has been applied.
    pub planned: Option<usize>,
    /// Joined seats, including any outside the roster.
    pub joined: usize,
}

/// A room that could not be included in the listing.
pub struct Unreadable {
    /// Room name or path.
    pub room: String,
    /// Why the room could not be read.
    pub error: Error,
}

pub(super) fn closure_fields(closure: Option<(i64, String)>) -> (Option<String>, Option<String>) {
    match closure {
        Some((at, by)) => (rfc3339(at), Some(by)),
        None => (None, None),
    }
}
