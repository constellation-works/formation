//! Per-home Formation database record shapes, metadata and compatibility entries.

use serde::{Deserialize, Serialize};

use super::group::{GroupId, GroupIdOrigin, GroupRecord, OpeningAttempt, StoreFormat};
use super::roster::{PlatoonMode, UnitKind};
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// Observed byte sizes of the Formation home SQLite database and its WAL sidecar files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeWalFileBytes {
    /// Size of `formation.sqlite3` in bytes.
    pub db_bytes: u64,
    /// Size of `formation.sqlite3-wal` in bytes, or `None` when the file is absent.
    pub wal_bytes: Option<u64>,
    /// Size of `formation.sqlite3-shm` in bytes, or `None` when the file is absent.
    pub shm_bytes: Option<u64>,
}

impl HomeWalFileBytes {
    /// Size of `formation.sqlite3-wal` in bytes, treating an absent file as zero.
    #[must_use]
    pub fn wal_bytes_or_zero(&self) -> u64 {
        self.wal_bytes.unwrap_or(0)
    }

    /// Size of `formation.sqlite3-shm` in bytes, treating an absent file as zero.
    #[must_use]
    pub fn shm_bytes_or_zero(&self) -> u64 {
        self.shm_bytes.unwrap_or(0)
    }

    /// Combined byte size of the main database and any present WAL sidecars.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.db_bytes
            .saturating_add(self.wal_bytes_or_zero())
            .saturating_add(self.shm_bytes_or_zero())
    }
}

/// SQLite WAL checkpoint mode executed during Formation home maintenance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WalCheckpointMode {
    /// Non-blocking `PASSIVE` checkpoint that copies unpinned frames without stalling readers or
    /// writers.
    Passive,
    /// Idle-only `TRUNCATE` checkpoint that moves every frame into the main file and truncates
    /// the persisted `-wal` file to zero bytes.
    Truncate,
}

/// Frame counts and contention state reported by SQLite WAL checkpoint maintenance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalCheckpointFrames {
    /// Whether SQLite reported checkpoint contention (`busy != 0`) or a bounded lock timeout.
    pub busy: bool,
    /// Total frames currently in the WAL file (`None` when SQLite reported `-1` or contention
    /// occurred before inspecting WAL frames).
    pub current_frames: Option<u64>,
    /// Frames copied back into the main database file (`None` when SQLite reported `-1` or
    /// contention occurred before inspecting WAL frames).
    pub checkpointed_frames: Option<u64>,
}

impl WalCheckpointFrames {
    /// Frames still remaining in the WAL after the checkpoint attempt, when both frame counts
    /// were reported.
    #[must_use]
    pub fn uncheckpointed_frames(&self) -> Option<u64> {
        let current = self.current_frames?;
        let checkpointed = self.checkpointed_frames?;
        Some(current.saturating_sub(checkpointed))
    }
}

/// Outcome of one bounded Formation home WAL maintenance call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WalMaintenanceOutcome {
    /// Checkpoint completed without contention and every WAL frame was checkpointed.
    Completed,
    /// Idle truncation was skipped because `-wal` was already smaller than the caller's reclaim
    /// threshold.
    SkippedBelowThreshold,
    /// Checkpoint deferred safely because active readers or writers held locks or pinned WAL
    /// frames.
    DeferredContention,
}

/// Structured report returned by Formation home WAL maintenance (`passive` or idle `truncate`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WalMaintenanceReport {
    /// Checkpoint mode attempted.
    pub mode: WalCheckpointMode,
    /// Whether maintenance completed, skipped below threshold, or deferred safely on contention.
    pub outcome: WalMaintenanceOutcome,
    /// Observed database and sidecar sizes before maintenance ran.
    pub before_bytes: HomeWalFileBytes,
    /// Observed database and sidecar sizes after maintenance returned.
    pub after_bytes: HomeWalFileBytes,
    /// SQLite WAL frame counts and busy flag observed during maintenance, when a checkpoint ran
    /// or deferred on contention.
    pub frames: Option<WalCheckpointFrames>,
    /// Elapsed wall time in milliseconds spent in this maintenance call.
    pub elapsed_ms: u64,
    /// Whether `PRAGMA synchronous` was verified as `FULL` (`2`) on the maintenance connection,
    /// or `None` when no writer connection was opened.
    pub synchronous_full: Option<bool>,
    /// Whether previously present WAL/SHM sidecar files remained present after maintenance
    /// (sidecars are never deleted manually).
    pub sidecars_preserved: bool,
}

/// Result of best-effort bounded passive WAL maintenance attempted after a group close committed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseGroupMaintenance {
    /// Bounded passive maintenance ran after the close committed.
    Attempted(WalMaintenanceReport),
    /// Bounded passive maintenance could not complete after the close committed; the close
    /// itself remains committed and valid.
    Skipped(String),
}

/// Outcome of closing a group in the shared Formation home with best-effort post-close passive
/// maintenance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseGroupOutcome {
    /// Committed closed group record.
    pub record: GroupRecord,
    /// Best-effort bounded passive maintenance outcome observed after commit.
    pub maintenance: CloseGroupMaintenance,
}

/// The `duty.toml` text and digest pinned once when a group opened.
///
/// The snapshot is immutable: retries, reinforcement and later reads use these exact bytes even
/// after the file changes or disappears.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedDuty {
    /// Owning group identifier.
    pub group_id: GroupId,
    /// Path the validated text was read from.
    pub source: String,
    /// `sha256:` and the lowercase hex SHA-256 of [`Self::text`].
    pub digest: String,
    /// The exact validated text.
    pub text: String,
    /// Unix timestamp in seconds when the text was pinned.
    pub pinned_at: i64,
}

/// The current staffing plan of a group and the plan digest its opening attempt was bound to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupPlanRecord {
    /// Owning group identifier.
    pub group_id: GroupId,
    /// Opening attempt that created the group.
    pub attempt: OpeningAttempt,
    /// Digest of the plan supplied with the opening attempt (immutable).
    pub opening_digest: String,
    /// Digest of the current plan.
    pub digest: String,
    /// The current plan document.
    pub plan: String,
    /// Group revision that committed the current plan.
    pub revision: u64,
}

/// Lifecycle of one planned host start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeatStartState {
    /// Persisted before any external effect; no host has been asked to start the seat.
    Planned,
    /// A host start was requested and pickup is unconfirmed.
    Starting,
    /// The host confirmed pickup.
    Online,
    /// The start failed and needs the recorded operator action.
    Failed,
}

impl SeatStartState {
    /// Parse a stored wire value.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "planned" => Some(Self::Planned),
            "starting" => Some(Self::Starting),
            "online" => Some(Self::Online),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }

    /// Stable wire value of this start state.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Starting => "starting",
            Self::Online => "online",
            Self::Failed => "failed",
        }
    }
}

/// Chat-title outcome recorded for the verified occupant of an online seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleState {
    /// The host renamed the chat to the recorded title.
    Renamed,
    /// The host could not rename the chat; the notice was reported once.
    Unavailable,
}

impl TitleState {
    /// Parse a stored wire value.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "renamed" => Some(Self::Renamed),
            "unavailable" => Some(Self::Unavailable),
            _ => None,
        }
    }

    /// Stable wire value of this title state.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Renamed => "renamed",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Pending host work recorded for one planned seat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatStart {
    /// Seat name within the group.
    pub seat: String,
    /// Current start state.
    pub state: SeatStartState,
    /// Operator action required to complete the start.
    pub action: String,
    /// Group revision that planned this start.
    pub planned_revision: u64,
    /// Unix timestamp in seconds of the latest change.
    pub updated_at: i64,
    /// Token persisted before the latest host request, if a host was asked.
    pub token: Option<String>,
    /// Occupant generation the latest host request expects to find (0 for no occupant).
    pub expected_generation: Option<u64>,
    /// Whether the pending host request is a replacement requiring a distinct successor session.
    #[serde(default)]
    pub replacing: bool,
    /// Verified host session the start bound to the seat.
    pub session_id: Option<SessionId>,
    /// Actual provider family the host reported for the verified session.
    pub host_provider: Option<String>,
    /// Actual model the host reported for the verified session.
    pub host_model: Option<String>,
    /// Actual effort the host reported for the verified session.
    pub host_effort: Option<String>,
    /// Occupant generation bound with the verified session.
    pub generation: Option<u64>,
    /// Whether the host reported a headless session, which has no visible chat title.
    pub headless: bool,
    /// Stable reason code of the latest failure, if any.
    pub reason: Option<String>,
    /// Chat title recorded for the verified occupant.
    pub title: Option<String>,
    /// Chat-title outcome recorded for the verified occupant.
    pub title_state: Option<TitleState>,
}

/// A host request recorded on one seat's start before the host is invoked.
#[derive(Clone, Copy, Debug)]
pub struct BeginSeatStart<'a> {
    /// Seat name within the group.
    pub seat: &'a str,
    /// Fresh token naming this host request.
    pub token: &'a str,
    /// Occupant generation the request expects to find (0 for no occupant).
    pub expected_generation: u64,
    /// Whether the request replaces the seat's occupant and requires a distinct successor session.
    pub replace: bool,
    /// Token of the `starting` request this one supersedes, which the caller reconciled with the
    /// host while holding the seat's start; `None` when it found the start in any other state.
    /// A start that no longer matches refuses with `stale_seat_start`, so an in-flight request
    /// keeps its token.
    pub supersedes: Option<&'a str>,
    /// Unix timestamp in seconds supplied by the caller.
    pub at: i64,
}

/// A verified host session identity bound with a starting seat in one transaction.
#[derive(Clone, Copy, Debug)]
pub struct ConfirmSeatStart<'a> {
    /// Seat name within the group.
    pub seat: &'a str,
    /// Token of the host request that reported the session.
    pub token: &'a str,
    /// Verified host session.
    pub session: &'a SessionId,
    /// Actual provider family.
    pub provider: &'a str,
    /// Actual model, if reported.
    pub model: Option<&'a str>,
    /// Actual effort, if reported.
    pub effort: Option<&'a str>,
    /// Whether the session is headless.
    pub headless: bool,
    /// Unix timestamp in seconds supplied by the caller.
    pub at: i64,
}

/// One planned host start to persist with a staffing transaction.
#[derive(Clone, Copy, Debug)]
pub struct NewSeatStart<'a> {
    /// Seat name within the group.
    pub seat: &'a str,
    /// Operator action required to complete the start.
    pub action: &'a str,
}

/// Staffing records committed in the same transaction that opens a group.
#[derive(Clone, Copy, Debug)]
pub struct StageOpening<'a> {
    /// Path the validated `duty.toml` text was read from.
    pub duty_source: &'a str,
    /// `sha256:` digest of `duty_text`.
    pub duty_digest: &'a str,
    /// The exact validated `duty.toml` text.
    pub duty_text: &'a str,
    /// Digest of the opening plan.
    pub plan_digest: &'a str,
    /// The opening plan document.
    pub plan: &'a str,
    /// Planned host starts.
    pub starts: &'a [NewSeatStart<'a>],
    /// Unix timestamp in seconds supplied by the caller.
    pub at: i64,
}

/// Lifecycle state of a temporary private helper under a squad's sergeant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrivateStatus {
    /// Currently working under the sergeant within the squad's three-member limit.
    Active,
    /// Helper results have been verified and picked up during retirement.
    Reconciled,
}

impl PrivateStatus {
    /// Parse a stored wire value.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "active" => Some(Self::Active),
            "reconciled" => Some(Self::Reconciled),
            _ => None,
        }
    }

    /// Stable wire value of this helper status.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Reconciled => "reconciled",
        }
    }
}

/// Persisted deployed unit instance inside a versioned group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupUnitRecord {
    /// Owning group identifier.
    pub group_id: GroupId,
    /// Stable non-reserved unit identifier unique within the group.
    pub unit_id: String,
    /// Unit kind in the echelon hierarchy.
    pub kind: UnitKind,
    /// Parent unit identifier, if any.
    pub parent_id: Option<String>,
    /// Commander agent seat identifier, if any.
    pub commander_seat: Option<String>,
    /// Repository owned by a platoon.
    pub repo: Option<String>,
    /// Effective provider family for a platoon or squad.
    pub provider: Option<String>,
    /// Execution mode for a platoon.
    pub mode: Option<PlatoonMode>,
    /// Disjoint write scopes owned by this squad.
    pub scopes: Vec<String>,
    /// Optional worktree identifier owned by this squad.
    pub worktree: Option<String>,
    /// Reason recorded when creating or reinforcing this unit.
    pub reason: Option<String>,
    /// Exit condition recorded for a squad or temporary help.
    pub exit_condition: Option<String>,
    /// Superior seat through which the request was consolidated.
    pub via_seat: Option<String>,
    /// Optional idempotency key for replaying a reinforcement request.
    pub request_id: Option<String>,
    /// Whether this squad is temporary exceptional help (e.g., on a defend platoon).
    pub temporary: bool,
    /// Unix seconds when this unit was created.
    pub created_at: i64,
    /// Actor that created this unit, if known.
    pub created_by: Option<String>,
    /// Unix seconds when this unit was retired, if retired.
    pub retired_at: Option<i64>,
    /// Actor that retired this unit, if retired.
    pub retired_by: Option<String>,
    /// Optional retirement reason.
    pub retire_reason: Option<String>,
    /// Remaining claims pickup disposition recorded at retirement.
    pub pickup_claims: Option<String>,
    /// Evidence references picked up at retirement.
    pub pickup_evidence: Vec<String>,
    /// Worktree pickup disposition recorded at retirement.
    pub pickup_worktree: Option<String>,
    /// Private helper results pickup disposition recorded at retirement.
    pub pickup_helper_results: Option<String>,
    /// Accepting owner seat recorded at retirement.
    pub pickup_owner: Option<String>,
}

/// Persisted temporary private subagent working under a squad's sergeant without a Formation seat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupUnitPrivateRecord {
    /// Owning group identifier.
    pub group_id: GroupId,
    /// Unique non-reserved helper identifier within the group.
    pub private_id: String,
    /// Owning squad unit identifier.
    pub squad_id: String,
    /// Enclosing platoon unit identifier.
    pub platoon_id: String,
    /// Sergeant seat this private reports to.
    pub reports_to: String,
    /// Provider family (must match the enclosing platoon).
    pub provider: String,
    /// Optional external model policy name.
    pub model: Option<String>,
    /// Optional external effort policy string.
    pub effort: Option<String>,
    /// Current lifecycle state of this private helper.
    pub status: PrivateStatus,
    /// Helper results recorded on reconciliation, if any.
    pub result_summary: Option<String>,
    /// Unix seconds when this helper was created.
    pub created_at: i64,
    /// Unix seconds when this helper was reconciled, if reconciled.
    pub reconciled_at: Option<i64>,
}

/// Input parameters for inserting a new deployed unit record inside a group transaction.
#[derive(Clone, Copy, Debug)]
pub struct NewGroupUnit<'a> {
    /// Stable non-reserved unit identifier.
    pub unit_id: &'a str,
    /// Unit kind.
    pub kind: UnitKind,
    /// Parent unit identifier, if any.
    pub parent_id: Option<&'a str>,
    /// Commander seat identifier, if any.
    pub commander_seat: Option<&'a str>,
    /// Repository owned by a platoon.
    pub repo: Option<&'a str>,
    /// Effective provider family.
    pub provider: Option<&'a str>,
    /// Platoon mode.
    pub mode: Option<PlatoonMode>,
    /// Disjoint write scopes owned by this squad.
    pub scopes: &'a [String],
    /// Optional worktree identifier owned by this squad.
    pub worktree: Option<&'a str>,
    /// Optional creation or reinforcement reason.
    pub reason: Option<&'a str>,
    /// Optional exit condition.
    pub exit_condition: Option<&'a str>,
    /// Superior seat through which the request was consolidated.
    pub via_seat: Option<&'a str>,
    /// Optional idempotency key for replaying a reinforcement request.
    pub request_id: Option<&'a str>,
    /// Whether this squad is temporary exceptional help.
    pub temporary: bool,
    /// Unix seconds supplied by the caller.
    pub created_at: i64,
    /// Actor credited with creating the unit, if known.
    pub created_by: Option<&'a str>,
}

/// Input parameters for inserting a temporary private helper under a squad's sergeant.
#[derive(Clone, Copy, Debug)]
pub struct NewGroupUnitPrivate<'a> {
    /// Unique non-reserved helper identifier.
    pub private_id: &'a str,
    /// Owning squad identifier.
    pub squad_id: &'a str,
    /// Enclosing platoon identifier.
    pub platoon_id: &'a str,
    /// Sergeant seat this private reports to.
    pub reports_to: &'a str,
    /// Provider family matching the enclosing platoon.
    pub provider: &'a str,
    /// Optional external model policy name.
    pub model: Option<&'a str>,
    /// Optional external effort policy string.
    pub effort: Option<&'a str>,
    /// Unix seconds supplied by the caller.
    pub created_at: i64,
}

/// Input parameters for updating plan-owned fields on an active deployed unit record.
#[derive(Clone, Copy, Debug)]
pub struct UpdateGroupUnit<'a> {
    /// Stable unit identifier to update.
    pub unit_id: &'a str,
    /// Unit kind.
    pub kind: UnitKind,
    /// Parent unit identifier, if any.
    pub parent_id: Option<&'a str>,
    /// Commander seat identifier, if any.
    pub commander_seat: Option<&'a str>,
    /// Repository owned by a platoon or inherited by a squad.
    pub repo: Option<&'a str>,
    /// Effective provider family.
    pub provider: Option<&'a str>,
    /// Platoon mode.
    pub mode: Option<PlatoonMode>,
}

/// Input parameters for updating plan-owned fields on an active private helper record.
#[derive(Clone, Copy, Debug)]
pub struct UpdateGroupUnitPrivate<'a> {
    /// Unique helper identifier within the group.
    pub private_id: &'a str,
    /// Owning squad identifier.
    pub squad_id: &'a str,
    /// Enclosing platoon identifier.
    pub platoon_id: &'a str,
    /// Sergeant seat this private reports to.
    pub reports_to: &'a str,
    /// Provider family matching the enclosing platoon.
    pub provider: &'a str,
    /// Optional external model policy name.
    pub model: Option<&'a str>,
    /// Optional external effort policy string.
    pub effort: Option<&'a str>,
}

/// Input parameters for retiring an active unit with confirmed pickup records.
#[derive(Clone, Copy, Debug)]
pub struct RetireGroupUnit<'a> {
    /// Unit identifier to retire.
    pub unit_id: &'a str,
    /// Unix seconds when retirement committed.
    pub retired_at: i64,
    /// Actor credited with retirement.
    pub retired_by: &'a str,
    /// Optional retirement reason.
    pub retire_reason: Option<&'a str>,
    /// Remaining claims pickup disposition.
    pub pickup_claims: &'a str,
    /// Evidence references picked up before retirement.
    pub pickup_evidence: &'a [String],
    /// Worktree pickup disposition.
    pub pickup_worktree: &'a str,
    /// Helper results pickup disposition.
    pub pickup_helper_results: &'a str,
    /// Accepting owner seat.
    pub pickup_owner: &'a str,
}
