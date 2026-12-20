//! Per-home Formation database record shapes, metadata and compatibility entries.

use serde::{Deserialize, Serialize};

use super::group::{GroupId, GroupIdOrigin, OpeningAttempt, StoreFormat};
use super::{HookProvider, SessionId};

/// Canonical SQLite database file stored inside a Formation home directory.
pub const HOME_DB_FILENAME: &str = "formation.sqlite3";

/// Supported per-home database container format version.
pub const HOME_FORMAT_VERSION: u32 = 1;

/// Version metadata recorded by a Formation home database.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeStoreInfo {
    /// Stored home container format version (`home_store.format_version`).
    pub format_version: u32,
    /// SQLite `PRAGMA user_version` visible in the snapshot.
    pub schema_version: u32,
}

/// Immutable opening attempt bound uniquely to one group within a Formation home.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningAttemptRecord {
    /// Idempotency key for this opening attempt.
    pub attempt: OpeningAttempt,
    /// Stable group identifier bound to this attempt.
    pub group_id: GroupId,
    /// How `group_id` was issued.
    pub id_origin: GroupIdOrigin,
    /// Group format version requested at opening.
    pub format_version: u32,
    /// Optional scope title recorded at opening.
    pub title: Option<String>,
    /// Reason recorded on opening.
    pub reason: String,
    /// Affected IDs recorded on opening.
    pub affected_ids: Vec<String>,
    /// Evidence references recorded on opening.
    pub evidence_refs: Vec<String>,
    /// Unix timestamp in seconds when the opening attempt committed.
    pub opened_at: i64,
    /// Actor that opened the group, if known.
    pub opened_by: Option<String>,
}

/// Compatibility classification of a legacy room or interim singleton group under `<home>/rooms/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompatRoomEntry {
    /// Validated directory name under `<home>/rooms/`.
    pub name: String,
    /// Detected legacy room or interim singleton group format.
    pub format: StoreFormat,
}

/// Current seat binding, lifecycle and monotonic occupant generation inside a versioned group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupSeatState {
    /// Owning group identifier.
    pub group_id: GroupId,
    /// Seat name within the group.
    pub name: String,
    /// Strictly monotonic occupant generation, starting at 1.
    pub generation: u64,
    /// Host session currently bound to this seat, if any.
    pub session_id: Option<SessionId>,
    /// Unix seconds when the seat last renewed presence (0 for never).
    pub seen: i64,
    /// Host hook provider for the current binding, if observed.
    pub hook_provider: Option<HookProvider>,
    /// Whether the bound host session is currently busy, if observed.
    pub hook_busy: Option<bool>,
    /// Whether a wake has already been reserved for this idle period.
    pub wake_requested: bool,
    /// Unix seconds when the seat was retired, if retired.
    pub retired_at: Option<i64>,
}

/// Outcome of binding or rebinding a seat inside a versioned group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatBindResult {
    /// Committed seat state after the bind.
    pub seat: GroupSeatState,
    /// Session ID replaced on this seat, if a different session previously held it.
    pub replaced_session: Option<String>,
}

/// Lifecycle transition recorded for one seat occupant generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeatHistoryEvent {
    /// Initial join creating generation 1.
    Join,
    /// Rebinding a seat to a new host session (or initial session on a previously headless seat).
    Rebind,
    /// Unbinding a seat without retiring it (such as moving a session to another seat in-group).
    Unbind,
    /// Releasing a seat's session during an explicit cross-group transfer out.
    TransferOut,
    /// Binding a seat's session during an explicit cross-group transfer in.
    TransferIn,
    /// Retiring a seat permanently.
    Retire,
    /// Releasing an active session when its owning group closes.
    GroupClose,
}

impl SeatHistoryEvent {
    /// Parse a stored wire value.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "join" => Some(Self::Join),
            "rebind" => Some(Self::Rebind),
            "unbind" => Some(Self::Unbind),
            "transfer_out" => Some(Self::TransferOut),
            "transfer_in" => Some(Self::TransferIn),
            "retire" => Some(Self::Retire),
            "group_close" => Some(Self::GroupClose),
            _ => None,
        }
    }

    /// Stable wire representation of this seat history event.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Join => "join",
            Self::Rebind => "rebind",
            Self::Unbind => "unbind",
            Self::TransferOut => "transfer_out",
            Self::TransferIn => "transfer_in",
            Self::Retire => "retire",
            Self::GroupClose => "group_close",
        }
    }
}

/// One immutable occupant-generation history entry for a seat inside a versioned group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatHistoryEntry {
    /// Owning group identifier.
    pub group_id: GroupId,
    /// Seat name within the group.
    pub seat: String,
    /// Monotonic occupant generation recorded by this event.
    pub generation: u64,
    /// Transition that produced this generation.
    pub event: SeatHistoryEvent,
    /// Host session bound at this generation, if any.
    pub session_id: Option<SessionId>,
    /// Host session displaced by this transition, if any.
    pub replaced_session_id: Option<SessionId>,
    /// Unix timestamp in seconds recorded for this transition.
    pub at: i64,
}

/// Kind of explicit cross-group transfer recorded in the home database.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferKind {
    /// Live host session moved from a source group seat to a destination group seat.
    Session,
    /// Open request moved from a source group to a destination group.
    Request,
}

impl TransferKind {
    /// Parse a stored wire value.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "session" => Some(Self::Session),
            "request" => Some(Self::Request),
            _ => None,
        }
    }

    /// Stable wire value of this transfer kind.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Request => "request",
        }
    }
}

/// Explicit authorization evidence required for a cross-group transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferAuthorization<'a> {
    /// Direct operator/general authorization naming the acting seat and direction source.
    Operator {
        /// Validated actor identifier recording the transfer.
        actor: &'a str,
        /// Non-empty operator direction or approval source.
        source: &'a str,
    },
    /// Delegated authority backed by active grants verified in both source and destination groups.
    Delegated {
        /// Validated actor identifier executing the transfer.
        actor: &'a str,
        /// Active grant ID in the source group authorizing release.
        source_grant_id: i64,
        /// Active grant ID in the destination group authorizing acceptance.
        destination_grant_id: i64,
    },
}

/// Explicit cross-group transfer of a live host session between two distinct groups.
#[derive(Clone, Copy, Debug)]
pub struct TransferSession<'a> {
    /// Source group currently holding the session.
    pub source_group: &'a GroupId,
    /// Source seat currently bound to `session`.
    pub source_seat: &'a str,
    /// Optimistic occupant generation expected on `source_seat`.
    pub expected_source_generation: u64,
    /// Destination group receiving the session (must differ from `source_group` and be active).
    pub destination_group: &'a GroupId,
    /// Destination seat receiving `session`.
    pub destination_seat: &'a str,
    /// Optional optimistic occupant generation expected on an existing `destination_seat`.
    pub expected_destination_generation: Option<u64>,
    /// Host session being moved.
    pub session: &'a SessionId,
    /// Explicit authorization evidence verified against both groups.
    pub authorization: TransferAuthorization<'a>,
    /// Non-empty reason recorded on the immutable transfer record.
    pub reason: &'a str,
    /// Unix timestamp in seconds supplied by the caller.
    pub at: i64,
}

/// Committed result of an explicit cross-group session transfer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionTransferOutcome {
    /// Source seat state after release (unbound with bumped generation).
    pub source: GroupSeatState,
    /// Destination seat state after binding.
    pub destination: GroupSeatState,
    /// Session ID previously bound to `destination_seat`, if any was replaced.
    pub replaced_destination_session: Option<String>,
    /// Immutable cross-group transfer audit row recorded in `group_transfer`.
    pub transfer: TransferRecord,
}

/// Explicit cross-group transfer of an open request between two distinct groups.
#[derive(Clone, Copy, Debug)]
pub struct TransferRequest<'a> {
    /// Source group currently holding the open request.
    pub source_group: &'a GroupId,
    /// Destination group receiving the request (must differ from `source_group` and be active).
    pub destination_group: &'a GroupId,
    /// Request identifier in `source_group`.
    pub request_id: &'a str,
    /// Explicit holder in `destination_group` (never implicitly carried from `source_group`).
    pub destination_holder: Option<&'a str>,
    /// Explicit authorization evidence verified against both groups.
    pub authorization: TransferAuthorization<'a>,
    /// Non-empty reason recorded on the immutable transfer record.
    pub reason: &'a str,
    /// Unix timestamp in seconds supplied by the caller.
    pub at: i64,
}

/// Stored immutable record of one committed cross-group transfer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferRecord {
    /// Monotonic transfer identifier within the home database.
    pub transfer_id: i64,
    /// Kind of transferred coordination record.
    pub kind: TransferKind,
    /// Originating group identifier.
    pub source_group_id: GroupId,
    /// Receiving group identifier.
    pub destination_group_id: GroupId,
    /// Transferred subject identifier (session ID or request ID).
    pub subject: String,
    /// Actor that executed the transfer.
    pub actor: String,
    /// Authorization mode (`operator` or `delegated`).
    pub auth_kind: String,
    /// Operator source reference for operator-authorized transfers.
    pub auth_source: Option<String>,
    /// Active source grant ID verified for delegated transfers.
    pub source_grant_id: Option<i64>,
    /// Active destination grant ID verified for delegated transfers.
    pub destination_grant_id: Option<i64>,
    /// Recorded transfer reason.
    pub reason: String,
    /// Unix timestamp in seconds when the transfer committed.
    pub at: i64,
}
