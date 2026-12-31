//! Lifecycle values shared across versioned groups and legacy rooms.

use cw_base::Error;
use formation_store::contract::{GroupLifecycle, rfc3339};
use serde::Serialize;

/// Storage origin of a group read without conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupSource {
    /// Versioned group stored in the shared per-home `formation.sqlite3` database.
    HomeGroup,
    /// Pre-group legacy room stored in `rooms/<name>/inbox.sqlite3` (implicit format 1).
    LegacyRoom,
}

impl GroupSource {
    /// Stable wire token for this group origin.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HomeGroup => "home_group",
            Self::LegacyRoom => "legacy_room",
        }
    }

    /// Short human label for table display.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::HomeGroup => "home",
            Self::LegacyRoom => "legacy",
        }
    }
}

/// Lifecycle state visible across both versioned groups and legacy rooms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupStatus {
    /// Open and active.
    Active,
    /// Suspended: new assignments blocked while existing claims remain preserved.
    Suspended,
    /// Closed and archived.
    Closed,
}

impl GroupStatus {
    pub(in crate::app) fn from_lifecycle(lifecycle: &GroupLifecycle) -> Self {
        match lifecycle {
            GroupLifecycle::Active => Self::Active,
            GroupLifecycle::Suspended(_) => Self::Suspended,
            GroupLifecycle::Closed(_) => Self::Closed,
        }
    }

    /// Stable wire token for this lifecycle state.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Suspended => "suspended",
            Self::Closed => "closed",
        }
    }
}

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

pub(in crate::app) fn closure_fields(
    closure: Option<(i64, String)>,
) -> (Option<String>, Option<String>) {
    match closure {
        Some((at, by)) => (rfc3339(at), Some(by)),
        None => (None, None),
    }
}
