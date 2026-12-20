//! Group handoff drafts, reviewed revisions and frozen close evidence.

use serde::{Deserialize, Serialize};

use super::redaction::RedactedText;
use super::{ArtifactId, GroupClosure, GroupId, GroupUnitRecord, SeatHistoryEntry, SessionId};

/// Stored format for a handoff archive.
pub const HANDOFF_FORMAT_VERSION: u32 = 1;

/// Historical source selected once by the opening attempt of a successor group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningPredecessor {
    /// Original group or legacy room name.
    pub group: GroupId,
    /// Exact closed group revision when a versioned source exists.
    pub revision: Option<u64>,
}

/// A single report within the group handoff document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HandoffTarget {
    /// One platoon's report, including a platoon later retired.
    Platoon {
        /// Group-local unit ID.
        unit: String,
    },
    /// The colonel's group summary.
    Summary,
}

/// A platoon revision read by the colonel before filing a summary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewedPlatoon {
    /// Group-local platoon identifier.
    pub unit: String,
    /// Exact revision the colonel read.
    pub revision: u64,
}

/// Stable citation of a saved artifact. The source group and its bytes stay in place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffEvidence {
    /// Group that owns the original artifact.
    pub group: GroupId,
    /// Identifier assigned by the artifact store.
    pub artifact: ArtifactId,
}

/// Verified identity and assignment of the author at the time of filing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffAuthor {
    /// Seat actually bound to the filing session.
    pub seat: String,
    /// Occupant generation that authored the report.
    pub generation: u64,
    /// Host session identifier.
    pub session: SessionId,
    /// Applied role at filing time.
    pub role: String,
}

/// One immutable revision of a platoon report or group summary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffDraft {
    /// Owning group.
    pub group: GroupId,
    /// Report within this group.
    pub target: HandoffTarget,
    /// Revision of this report, independent of the group revision.
    pub revision: u64,
    /// Group revision seen at filing.
    pub group_revision: u64,
    /// Revision of the staffing plan, when one was recorded.
    pub roster_revision: Option<u64>,
    /// Immutable digest of the opening duty snapshot, if available.
    pub duty_digest: Option<String>,
    /// Historical author and assignment.
    pub author: HandoffAuthor,
    /// Unix seconds when this revision was filed.
    pub at: i64,
    /// Filed report text.
    pub body: String,
    /// Saved evidence citations without private artifact bytes.
    pub evidence: Vec<HandoffEvidence>,
    /// Exact platoon report revisions reviewed in this summary.
    pub reviewed: Vec<ReviewedPlatoon>,
}

/// Input to append a draft on the current roster and author assignment.
#[derive(Clone, Copy, Debug)]
pub struct WriteHandoff<'a> {
    /// Report being filed.
    pub target: &'a HandoffTarget,
    /// Expected latest draft revision, or zero for the first draft.
    pub expected_revision: u64,
    /// Group revision the author prepared this draft against.
    pub expected_group_revision: u64,
    /// Current session of the author.
    pub session: &'a SessionId,
    /// Current assignment generation expected by that author.
    pub generation: u64,
    /// Unix seconds when this revision was filed.
    pub at: i64,
    /// Report text after the shared durability redactor.
    pub body: &'a RedactedText,
    /// Immutable evidence record identifiers.
    pub evidence: &'a [HandoffEvidence],
    /// Exact reviewed platoon revisions for the summary.
    pub reviewed: &'a [ReviewedPlatoon],
}

/// Applied roster fields retained at close.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivedAssignment {
    /// Group-local seat name.
    pub seat: String,
    /// Applied role.
    pub role: String,
    /// Assigned reporting parent.
    pub reports_to: Option<String>,
    /// Assigned workspaces.
    pub workspaces: Vec<String>,
    /// Requested model.
    pub model: Option<String>,
    /// Requested effort.
    pub effort: Option<String>,
}

/// Exact incomplete-close gap and the seat that accepted it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivedHandoffGap {
    /// Group-local close gap identifier.
    pub id: String,
    /// Named accepting successor from the verified inventory.
    pub successor: String,
}

/// One immutable handoff snapshot filed atomically with group closure.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffArchive {
    /// Snapshot format version.
    pub format_version: u32,
    /// Group and exact closure revision.
    pub group: GroupId,
    /// Revision of the closure transaction.
    pub revision: u64,
    /// Closure outcome and attribution.
    pub closure: GroupClosure,
    /// Outstanding items accepted during incomplete close.
    #[serde(default)]
    pub gaps: Vec<ArchivedHandoffGap>,
    /// Latest filed revisions at close, grouped in report order.
    pub drafts: Vec<HandoffDraft>,
    /// Applied roster at close.
    pub roster: Vec<ArchivedAssignment>,
    /// Deployed units including retired ones.
    pub units: Vec<GroupUnitRecord>,
    /// Occupant history at close, including earlier generations.
    pub occupants: Vec<SeatHistoryEntry>,
}
