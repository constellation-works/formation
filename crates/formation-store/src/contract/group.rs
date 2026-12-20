//! Versioned group record contracts, identifiers, lifecycle state and transaction history.

use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;

use super::bounded_identifier;

/// Implicit format version of pre-group legacy rooms.
pub const LEGACY_ROOM_FORMAT_VERSION: u32 = 1;

/// Writable group format version supported by this build.
pub const GROUP_FORMAT_VERSION: u32 = 2;

/// Longest opening attempt identifier, in bytes, that [`opening_attempt`] accepts.
pub const MAX_OPENING_ATTEMPT_LEN: usize = 128;

/// Invalid group identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidGroupId;

impl fmt::Display for InvalidGroupId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .write_str("invalid group id (use 1-96 ASCII letters, digits, hyphens or underscores)")
    }
}

impl std::error::Error for InvalidGroupId {}

/// Stable, validated group identifier safe to use as a store directory name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct GroupId(String);

impl GroupId {
    /// Validate and construct a group identifier.
    ///
    /// # Errors
    /// Returns [`InvalidGroupId`] when the value is empty, longer than 96 bytes or contains
    /// characters outside ASCII letters, digits, hyphens and underscores.
    pub fn try_new(value: impl Into<String>) -> Result<Self, InvalidGroupId> {
        let value = value.into();
        if group_id(&value) {
            Ok(Self(value))
        } else {
            Err(InvalidGroupId)
        }
    }

    /// Borrow the validated group identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for GroupId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for GroupId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for GroupId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::try_new(raw).map_err(serde::de::Error::custom)
    }
}

/// Invalid opening attempt identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidOpeningAttempt;

impl fmt::Display for InvalidOpeningAttempt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(
            "invalid opening attempt (use 1-128 ASCII letters, digits, hyphens or underscores)",
        )
    }
}

impl std::error::Error for InvalidOpeningAttempt {}

/// Validated idempotency key for one group-opening attempt.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct OpeningAttempt(String);

impl OpeningAttempt {
    /// Validate and construct an opening attempt key.
    ///
    /// # Errors
    /// Returns [`InvalidOpeningAttempt`] when the value is empty, longer than 128 bytes or
    /// contains characters outside ASCII letters, digits, hyphens and underscores.
    pub fn try_new(value: impl Into<String>) -> Result<Self, InvalidOpeningAttempt> {
        let value = value.into();
        if opening_attempt(&value) {
            Ok(Self(value))
        } else {
            Err(InvalidOpeningAttempt)
        }
    }

    /// Borrow the validated opening attempt key.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for OpeningAttempt {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for OpeningAttempt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for OpeningAttempt {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::try_new(raw).map_err(serde::de::Error::custom)
    }
}

/// Source that issued a group's stable identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupIdOrigin {
    /// Reused from Scribe.
    Scribe,
    /// Allocated locally without Scribe.
    Local,
}

impl GroupIdOrigin {
    /// Parse a stored wire value.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "scribe" => Some(Self::Scribe),
            "local" => Some(Self::Local),
            _ => None,
        }
    }

    /// Stable wire value of this origin.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Scribe => "scribe",
            Self::Local => "local",
        }
    }
}

/// Requested identity when opening or retrying a versioned group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupIdentityRequest<'a> {
    /// Reuse the group ID returned by Scribe.
    Scribe(&'a GroupId),
    /// Allocate a unique local ID when `None`, or bind/resume the supplied local ID when `Some`.
    Local(Option<&'a GroupId>),
}

/// Coarse lifecycle state of a versioned group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupLifecycleState {
    /// Open and accepting staffing and operational changes.
    Active,
    /// New assignments are blocked while existing claims remain preserved.
    Suspended,
    /// Final archived state; no further mutations are permitted.
    Closed,
}

impl GroupLifecycleState {
    /// Parse a stored wire value.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "active" => Some(Self::Active),
            "suspended" => Some(Self::Suspended),
            "closed" => Some(Self::Closed),
            _ => None,
        }
    }

    /// Stable wire value of this lifecycle state.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Suspended => "suspended",
            Self::Closed => "closed",
        }
    }
}

/// Whether group closure completed with full verification or named handoff successors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupCloseKind {
    /// Every closing check and handoff completed.
    Verified,
    /// Explicitly incomplete close naming successors for remaining work.
    Incomplete,
}

impl GroupCloseKind {
    /// Parse a stored wire value.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "verified" => Some(Self::Verified),
            "incomplete" => Some(Self::Incomplete),
            _ => None,
        }
    }

    /// Stable wire value of this closure kind.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Incomplete => "incomplete",
        }
    }
}

/// Recorded suspension metadata for a suspended group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupSuspension {
    /// Unix timestamp in seconds when the group was suspended.
    pub at: i64,
    /// Actor that recorded the suspension, if known.
    pub by: Option<String>,
    /// Recorded suspension reason, if any.
    pub reason: Option<String>,
}

/// Recorded final closure metadata for a closed group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupClosure {
    /// Unix timestamp in seconds when the group was closed.
    pub at: i64,
    /// Actor that recorded closure, if known.
    pub by: Option<String>,
    /// Whether closure was verified or explicitly incomplete.
    pub kind: GroupCloseKind,
    /// Recorded closure reason, if any.
    pub reason: Option<String>,
    /// Named successors for an incomplete close (empty when verified).
    pub successors: Vec<String>,
}

/// Detailed lifecycle state of a versioned group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum GroupLifecycle {
    /// Open and active.
    Active,
    /// Suspended with timestamp and reason.
    Suspended(GroupSuspension),
    /// Final archived closure state.
    Closed(GroupClosure),
}

impl GroupLifecycle {
    /// Coarse lifecycle tag for this state.
    #[must_use]
    pub fn state(&self) -> GroupLifecycleState {
        match self {
            Self::Active => GroupLifecycleState::Active,
            Self::Suspended(_) => GroupLifecycleState::Suspended,
            Self::Closed(_) => GroupLifecycleState::Closed,
        }
    }
}

/// Current committed snapshot of a versioned group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupRecord {
    /// Stable group identifier.
    pub id: GroupId,
    /// How `id` was issued.
    pub id_origin: GroupIdOrigin,
    /// Stored group format version.
    pub format_version: u32,
    /// Monotonic committed revision, starting at 1.
    pub revision: u64,
    /// Opening attempt that created this group.
    pub opening_attempt: OpeningAttempt,
    /// Current lifecycle state.
    pub lifecycle: GroupLifecycle,
    /// Optional short scope or display title.
    pub title: Option<String>,
    /// Unix timestamp in seconds when the group opened.
    pub opened_at: i64,
    /// Actor that opened the group, if known.
    pub opened_by: Option<String>,
    /// Unix timestamp in seconds of the latest committed revision.
    pub updated_at: i64,
    /// Actor of the latest committed revision, if known.
    pub updated_by: Option<String>,
}

/// Kind of committed group transaction event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupChangeKind {
    /// Initial group creation (revision 1).
    Open,
    /// Metadata or targeted operational update.
    Update,
    /// Full plan or structural staffing transaction.
    Apply,
    /// Transition from active to suspended.
    Suspend,
    /// Transition from suspended to active.
    Resume,
    /// Final transition to closed.
    Close,
}

impl GroupChangeKind {
    /// Parse a stored wire value.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "open" => Some(Self::Open),
            "update" => Some(Self::Update),
            "apply" => Some(Self::Apply),
            "suspend" => Some(Self::Suspend),
            "resume" => Some(Self::Resume),
            "close" => Some(Self::Close),
            _ => None,
        }
    }

    /// Stable wire value of this change kind.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Update => "update",
            Self::Apply => "apply",
            Self::Suspend => "suspend",
            Self::Resume => "resume",
            Self::Close => "close",
        }
    }
}

/// One append-only committed change in a group's transaction history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupChange {
    /// Group revision created by this transaction.
    pub revision: u64,
    /// Stable group identifier.
    pub group_id: GroupId,
    /// Kind of committed transition.
    pub kind: GroupChangeKind,
    /// Unix timestamp in seconds when the change committed.
    pub at: i64,
    /// Actor credited with the change, if any.
    pub actor: Option<String>,
    /// Human-readable reason recorded for the change.
    pub reason: String,
    /// Identifiers of units, seats, requests or grants affected by this change.
    pub affected_ids: Vec<String>,
    /// External evidence references retained without duplicating payloads.
    pub evidence_refs: Vec<String>,
}

/// Compatibility classification of a store read through a snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreFormat {
    /// Pre-group legacy room (no versioned group record; implicit format 1).
    LegacyRoom {
        /// SQLite `user_version` visible in the snapshot.
        schema_version: u32,
        /// Legacy close timestamp and seat, if closed.
        closed: Option<(i64, String)>,
    },
    /// Versioned group store supported by this build.
    VersionedGroup(Box<GroupRecord>),
}

/// Input for opening a new versioned group or retrying a recorded opening attempt.
#[derive(Clone, Copy, Debug)]
pub struct OpenGroup<'a> {
    /// Requested group format version (must equal [`GROUP_FORMAT_VERSION`]).
    pub format_version: u32,
    /// Idempotency key for this opening attempt.
    pub opening_attempt: &'a OpeningAttempt,
    /// Requested group ID source and value.
    pub identity: GroupIdentityRequest<'a>,
    /// Optional group scope title.
    pub title: Option<&'a str>,
    /// Actor recording the open, if any.
    pub actor: Option<&'a str>,
    /// Reason recorded on revision 1.
    pub reason: &'a str,
    /// Unix timestamp in seconds supplied by the caller.
    pub at: i64,
    /// Affected IDs recorded on revision 1.
    pub affected_ids: &'a [String],
    /// Evidence references recorded on revision 1.
    pub evidence_refs: &'a [String],
}

/// Result of opening or resuming a versioned group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenGroupOutcome {
    /// A new group was created at revision 1.
    Created(GroupRecord),
    /// An existing group matched the opening attempt and identity; no duplicate was created.
    Resumed(GroupRecord),
}

impl OpenGroupOutcome {
    /// Borrow the resulting group snapshot.
    #[must_use]
    pub fn record(&self) -> &GroupRecord {
        match self {
            Self::Created(record) | Self::Resumed(record) => record,
        }
    }

    /// Consume the outcome and return the group snapshot.
    #[must_use]
    pub fn into_record(self) -> GroupRecord {
        match self {
            Self::Created(record) | Self::Resumed(record) => record,
        }
    }
}

/// Input for committing a metadata or staffing transaction against an expected revision.
#[derive(Clone, Copy, Debug)]
pub struct GroupUpdate<'a> {
    /// Optimistic concurrency check: must equal the group's current revision.
    pub expected_revision: u64,
    /// Change kind (`Update` or `Apply`).
    pub kind: GroupChangeKind,
    /// Optional title replacement (`None` keeps the current title).
    pub title: Option<Option<&'a str>>,
    /// Actor recording the change, if any.
    pub actor: Option<&'a str>,
    /// Reason recorded in transaction history.
    pub reason: &'a str,
    /// Unix timestamp in seconds supplied by the caller.
    pub at: i64,
    /// Affected IDs recorded in transaction history.
    pub affected_ids: &'a [String],
    /// Evidence references recorded in transaction history.
    pub evidence_refs: &'a [String],
}

/// Input for suspending or resuming a group against an expected revision.
#[derive(Clone, Copy, Debug)]
pub struct GroupTransition<'a> {
    /// Optimistic concurrency check: must equal the group's current revision.
    pub expected_revision: u64,
    /// Actor recording the transition, if any.
    pub actor: Option<&'a str>,
    /// Reason recorded on the lifecycle state and transaction history.
    pub reason: &'a str,
    /// Unix timestamp in seconds supplied by the caller.
    pub at: i64,
    /// Affected IDs recorded in transaction history.
    pub affected_ids: &'a [String],
    /// Evidence references recorded in transaction history.
    pub evidence_refs: &'a [String],
}

/// Input for recording the final closure of a group against an expected revision.
#[derive(Clone, Copy, Debug)]
pub struct CloseGroup<'a> {
    /// Optimistic concurrency check: must equal the group's current revision.
    pub expected_revision: u64,
    /// Whether closure is verified or explicitly incomplete.
    pub kind: GroupCloseKind,
    /// Actor recording closure, if any.
    pub actor: Option<&'a str>,
    /// Reason recorded on closure and transaction history.
    pub reason: &'a str,
    /// Named successors for an incomplete close (must be empty when verified).
    pub successors: &'a [String],
    /// Unix timestamp in seconds supplied by the caller.
    pub at: i64,
    /// Affected IDs recorded in transaction history.
    pub affected_ids: &'a [String],
    /// Evidence references recorded in transaction history.
    pub evidence_refs: &'a [String],
}

/// Whether `value` is a valid group identifier (1 to 96 ASCII letters, digits, `-` or `_`).
#[must_use]
pub fn group_id(value: &str) -> bool {
    bounded_identifier(value)
}

/// Whether `value` is a valid opening attempt key (1 to 128 ASCII letters, digits, `-` or `_`).
#[must_use]
pub fn opening_attempt(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_OPENING_ATTEMPT_LEN
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}
