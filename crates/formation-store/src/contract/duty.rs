//! Immutable evidence for an occupant's assigned phase.

use serde::{Deserialize, Serialize};

/// Recorded action, independent of the text of the assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Owner filed evidence.
    Report,
    /// Independent check of the latest report.
    Verify,
    /// Owner declared a blocker.
    Block,
    /// Commander waived an obligation.
    Waive,
    /// Owner named an active successor.
    Handoff,
}

/// Seat and occupant at the time of the event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Occupant {
    /// Group-local seat.
    pub seat: String,
    /// Actual binding generation.
    pub generation: u64,
}

/// One append-only duty entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Group holding the evidence.
    pub group: String,
    /// Assigned seat.
    pub seat: String,
    /// Pinned duty file digest.
    pub digest: String,
    /// Scope in the pinned file.
    pub rank: String,
    /// Target occupant.
    pub generation: u64,
    /// Assigned phase.
    pub phase: String,
    /// Verified session author.
    pub actor: Occupant,
    /// Unix seconds.
    pub at: i64,
    /// Kind of entry.
    pub action: Action,
    /// Explanation supplied by the actor.
    pub reason: String,
    /// Immutable group-local evidence.
    pub artifact: Option<String>,
    /// Named successor for handoff.
    pub recipient: Option<Occupant>,
}
