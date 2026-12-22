//! Per-home versioned group records, transactional opening attempts, ID-keyed history and
//! single-group scoped coordination repositories.

mod audit;
mod card;
mod grant;
mod hook_waiter;
mod message;
mod request;
mod roster;
mod rule;
mod seat;
mod staffing;
mod transfer;
mod unit;
mod usage;
mod watch;

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, Row, params};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::contract::handoff::{
    ArchivedHandoffGap, HandoffArchive, HandoffDraft, HandoffTarget, OpeningPredecessor,
    WriteHandoff,
};
use crate::contract::{
    BeginSeatStart, CloseGroup, ConfirmSeatStart, GROUP_FORMAT_VERSION, GroupChange,
    GroupChangeKind, GroupCloseKind, GroupClosure, GroupId, GroupIdOrigin, GroupIdentityRequest,
    GroupLifecycle, GroupPlanRecord, GroupRecord, GroupSeatState, GroupSuspension, GroupTransition,
    GroupUnitPrivateRecord, GroupUnitRecord, GroupUpdate, GroupUse, HOME_DB_FILENAME,
    HOME_FORMAT_VERSION, HomeStoreInfo, HomeWalFileBytes, NewGroupUnit, NewGroupUnitPrivate,
    NewSeatStart, OpenGroup, OpenGroupOutcome, OpeningAttempt, OpeningAttemptRecord, PinnedDuty,
    RetireGroupUnit, SeatBindResult, SeatHistoryEntry, SeatStart, SessionId, StageOpening,
    TitleState, UpdateGroupUnit, UpdateGroupUnitPrivate, WalCheckpointFrames, WalCheckpointMode,
    WalMaintenanceOutcome, WalMaintenanceReport,
};
use crate::driver::sqlite;
use crate::error;
use crate::error::Failure;
use crate::repository::artifact::{GroupArtifactRead, HomeArtifactRead};
use crate::repository::group;
use crate::repository::handoff;
use crate::repository::scaffold;

pub use audit::{GroupAudit, GroupAuditRead};
pub use card::{GroupCardMut, GroupCardRead};
pub use grant::{GroupGrantMut, GroupGrantRead};
pub use hook_waiter::{GroupHookWaiter, GroupHookWaiterRead};
pub use message::{GroupMessages, GroupMessagesMut};
pub use request::{GroupRequestMut, GroupRequestRead};
pub use roster::{GroupRosterRead, GroupRosterSeats};
pub use rule::{GroupRuleMut, GroupRuleRead};
pub use seat::{GroupSeats, GroupSeatsRead};
pub use transfer::{HomeTransferMut, HomeTransferRead};
pub use watch::{GroupWatch, GroupWatchLease, GroupWatchRead};

const ATTEMPT_COLUMNS: &str = "attempt_id, group_id, id_origin, format_version, title, reason,
    affected_ids, evidence_refs, opened_at, opened_by";

/// One committed read-only snapshot of a Formation home database (`formation.sqlite3`).
pub struct HomeSnapshot {
    pub(crate) reader: cw_sqlite::Reader,
}

impl HomeSnapshot {
    /// Read the predecessor selected by this group's opening attempt, if it recorded one.
    pub fn predecessor(&self, group: &GroupId) -> Result<Option<OpeningPredecessor>, Error> {
        if !sqlite::has_home_predecessor(self.reader.version()) {
            return Ok(None);
        }
        handoff::predecessor(&self.reader, group)
    }

    /// Home container format version and SQLite schema version visible at this snapshot.
    pub fn info(&self) -> Result<HomeStoreInfo, Error> {
        verify_home_format(&self.reader, self.reader.version())
    }

    /// Get the durable manifest for an imported historical group.
    pub fn import_manifest(
        &self,
        id: &GroupId,
    ) -> Result<Option<crate::contract::import::ImportManifest>, Error> {
        super::import::manifest(&self.reader, self.reader.version(), id)
    }

    /// Get the pinned historical archive for its original source room name.
    pub fn import_manifest_for_room(
        &self,
        room: &str,
    ) -> Result<Option<crate::contract::import::ImportManifest>, Error> {
        super::import::manifest_for_room(&self.reader, self.reader.version(), room)
    }

    /// Group records, opening attempts and ID-keyed history visible at this snapshot.
    pub fn groups(&self) -> HomeGroupRead<'_> {
        HomeGroupRead { conn: &self.reader }
    }

    /// Scope this read-only snapshot to one existing versioned group.
    pub fn group(&self, id: &GroupId) -> Result<GroupSnapshot<'_>, Error> {
        let record = require_record_by_id(&self.reader, id)?;
        let version = self.reader.version();
        Ok(GroupSnapshot::new(&self.reader, record, version))
    }

    /// Resolve which active, non-retired seat in a non-closed group currently holds `session`.
    pub fn session_route(&self, session: &SessionId) -> Result<Option<GroupSeatState>, Error> {
        let version = self.reader.version();
        seat::session_route(
            &self.reader,
            session,
            sqlite::has_home_coordination(version),
            sqlite::has_home_session_routing(version),
        )
    }

    /// Verify that `session` is currently routed to `(group_id, seat, expected_generation)` on an
    /// active, non-retired seat in a non-closed group.
    pub fn verify_session_route(
        &self,
        group_id: &GroupId,
        seat_name: &str,
        expected_generation: u64,
        session: &SessionId,
    ) -> Result<bool, Error> {
        let version = self.reader.version();
        seat::verify_session_route(
            &self.reader,
            group_id,
            seat_name,
            expected_generation,
            session,
            sqlite::has_home_coordination(version),
            sqlite::has_home_session_routing(version),
        )
    }

    /// Read occupant-generation history entries involving `session` across groups.
    pub fn session_history(&self, session: &SessionId) -> Result<Vec<SeatHistoryEntry>, Error> {
        seat::session_history(
            &self.reader,
            session,
            sqlite::has_home_session_routing(self.reader.version()),
        )
    }

    /// Committed explicit cross-group transfer records visible at this snapshot.
    pub fn transfers(&self) -> HomeTransferRead<'_> {
        HomeTransferRead {
            conn: &self.reader,
            available: sqlite::has_home_coordination(self.reader.version()),
        }
    }

    /// Access-checked artifact metadata visible across groups in this snapshot.
    pub fn artifacts(&self) -> HomeArtifactRead<'_> {
        HomeArtifactRead {
            snapshot: self,
            available: sqlite::has_home_artifact(self.reader.version()),
        }
    }
}

/// One atomic write transaction on a Formation home database (`formation.sqlite3`).
pub struct HomeTx<'a> {
    pub(crate) conn: &'a Connection,
}

impl HomeTx<'_> {
    /// Read the opening's pinned predecessor inside a transaction.
    pub fn predecessor(&self, group: &GroupId) -> Result<Option<OpeningPredecessor>, Error> {
        handoff::predecessor(self.conn, group)
    }

    /// Group records, opening attempts and ID-keyed history inside this write transaction.
    pub fn groups(&self) -> HomeGroupMut<'_> {
        HomeGroupMut { conn: self.conn }
    }

    /// Scope this write transaction to one existing, non-closed versioned group.
    pub fn group(&self, id: &GroupId) -> Result<GroupTx<'_>, Error> {
        let record = require_record_by_id(self.conn, id)?;
        if matches!(record.lifecycle, GroupLifecycle::Closed(_)) {
            return Err(Failure::GroupState("group is closed").into());
        }
        Ok(GroupTx {
            conn: self.conn,
            record,
        })
    }

    /// Load immutable artifact metadata for a previously authorized evidence check.
    pub fn artifact_record(
        &self,
        group_id: &GroupId,
        artifact_id: &crate::contract::ArtifactId,
    ) -> Result<Option<crate::contract::ArtifactRecord>, Error> {
        super::artifact::load_artifact(self.conn, group_id, artifact_id)
    }

    /// Make a staged artifact ready; a refused transaction leaves it unpublished.
    pub fn publish_staged_artifact(
        &self,
        record: &crate::contract::ArtifactRecord,
        attribution: crate::contract::ArtifactAuthorRequest<'_>,
        at: i64,
    ) -> Result<(), Error> {
        super::artifact::publish_staged(self, record, attribution, at)
    }

    /// Resolve which active, non-retired seat in a non-closed group currently holds `session`.
    pub fn session_route(&self, session: &SessionId) -> Result<Option<GroupSeatState>, Error> {
        seat::session_route(self.conn, session, true, true)
    }

    /// Verify that `session` is currently routed to `(group_id, seat, expected_generation)` on an
    /// active, non-retired seat in a non-closed group inside this write transaction.
    pub fn verify_session_route(
        &self,
        group_id: &GroupId,
        seat_name: &str,
        expected_generation: u64,
        session: &SessionId,
    ) -> Result<bool, Error> {
        seat::verify_session_route(
            self.conn,
            group_id,
            seat_name,
            expected_generation,
            session,
            true,
            true,
        )
    }

    /// Explicit cross-group transfer operations requiring source, destination and authority checks.
    pub fn transfer(&self) -> HomeTransferMut<'_> {
        HomeTransferMut { conn: self.conn }
    }
}

/// Committed read-only view permanently scoped to a single versioned group.
pub struct GroupSnapshot<'a> {
    conn: &'a Connection,
    record: GroupRecord,
    has_coordination: bool,
    has_session_routing: bool,
    has_artifact: bool,
    has_duty: bool,
    has_staffing: bool,
    has_roster_unit: bool,
    has_pickup: bool,
    has_pickup_replace: bool,
    has_pickup_intent: bool,
    has_unit: bool,
    has_mode: bool,
    has_handoff: bool,
}

impl<'a> GroupSnapshot<'a> {
    fn new(conn: &'a Connection, record: GroupRecord, version: u32) -> Self {
        Self {
            conn,
            record,
            has_coordination: sqlite::has_home_coordination(version),
            has_session_routing: sqlite::has_home_session_routing(version),
            has_artifact: sqlite::has_home_artifact(version),
            has_duty: sqlite::has_home_duty(version),
            has_staffing: sqlite::has_home_staffing(version),
            has_roster_unit: sqlite::has_home_roster_unit(version),
            has_pickup: sqlite::has_home_pickup(version),
            has_pickup_replace: sqlite::has_home_pickup_replace(version),
            has_pickup_intent: sqlite::has_home_pickup_intent(version),
            has_unit: sqlite::has_home_unit(version),
            has_mode: sqlite::has_home_mode(version),
            has_handoff: sqlite::has_home_handoff(version),
        }
    }

    /// Evidence for every generation of one seat, oldest first.
    pub fn duty_history(&self, seat: &str) -> Result<Vec<crate::contract::duty::Event>, Error> {
        if !self.has_duty {
            return Ok(Vec::new());
        }
        super::duty::history(self.conn, self.group_id(), seat)
    }

    /// Stable group identifier this snapshot is scoped to.
    #[must_use]
    pub fn group_id(&self) -> &GroupId {
        &self.record.id
    }

    /// Committed metadata record for this group.
    #[must_use]
    pub fn record(&self) -> &GroupRecord {
        &self.record
    }

    /// Everything that shows this group was used at `now`, the live leases included.
    ///
    /// Opening a group, changing its plan and joining a seat that was released again are not use.
    /// A table this build does not know, or cannot read, is.
    pub fn uses(&self, now: i64) -> Result<Vec<GroupUse>, Error> {
        usage::find(self.conn, &self.record.id, now)
    }

    /// Latest filed drafts for this group. Older databases have no drafts.
    pub fn handoff_drafts(&self) -> Result<Vec<HandoffDraft>, Error> {
        if !self.has_handoff {
            return Ok(Vec::new());
        }
        handoff::drafts(self.conn, self.group_id())
    }

    /// Historical revisions of one report in this group, oldest first.
    pub fn handoff_history(&self, target: &HandoffTarget) -> Result<Vec<HandoffDraft>, Error> {
        if !self.has_handoff {
            return Ok(Vec::new());
        }
        handoff::history(self.conn, self.group_id(), target)
    }

    /// Frozen handoff if the group closed after filing at least one report.
    pub fn handoff_archive(&self) -> Result<Option<HandoffArchive>, Error> {
        if !self.has_handoff {
            return Ok(None);
        }
        handoff::archive(self.conn, self.group_id())
    }

    /// Whether this snapshot has mail, watch and request storage.
    #[must_use]
    pub fn coordination_available(&self) -> bool {
        self.has_coordination
    }

    /// All committed transaction history entries for this group in ascending revision order.
    pub fn history(&self) -> Result<Vec<GroupChange>, Error> {
        load_history_for(self.conn, &self.record.id, None, None)
    }

    /// Committed transaction history for this group strictly after `after_revision`.
    pub fn history_page(
        &self,
        after_revision: Option<u64>,
        limit: usize,
    ) -> Result<Vec<GroupChange>, Error> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        load_history_for(self.conn, &self.record.id, after_revision, Some(limit))
    }

    /// Latest stored mode handoff for a unit, when the schema supports it.
    pub fn mode_checkpoint(&self, unit: &str) -> Result<Option<String>, Error> {
        if !self.has_mode {
            return Ok(None);
        }
        load_mode_checkpoint(self.conn, self.group_id(), unit)
    }

    /// First successful join recorded in this group's audit log, if available.
    pub fn first_join(&self) -> Result<Option<String>, Error> {
        if !self.has_coordination {
            return Ok(None);
        }
        audit::first_join(self.conn, &self.record.id)
    }

    /// Audit log records scoped to this group.
    pub fn audit(&self) -> GroupAuditRead<'_> {
        GroupAuditRead {
            conn: self.conn,
            group_id: &self.record.id,
            available: self.has_coordination,
        }
    }

    /// Seat bindings and occupant generations scoped to this group.
    pub fn seats(&self) -> GroupSeatsRead<'_> {
        GroupSeatsRead {
            conn: self.conn,
            group_id: &self.record.id,
            available: self.has_coordination,
            has_session_routing: self.has_session_routing,
        }
    }

    /// Applied roster records scoped to this group.
    pub fn roster(&self) -> GroupRosterRead<'_> {
        GroupRosterRead {
            conn: self.conn,
            group_id: &self.record.id,
            available: self.has_coordination,
            has_unit: self.has_roster_unit,
        }
    }

    /// Filed seat cards scoped to this group.
    pub fn cards(&self) -> GroupCardRead<'_> {
        GroupCardRead {
            conn: self.conn,
            group_id: &self.record.id,
            available: self.has_coordination,
        }
    }

    /// Authority grants and house classes scoped to this group.
    pub fn grants(&self) -> GroupGrantRead<'_> {
        GroupGrantRead {
            conn: self.conn,
            group_id: &self.record.id,
            available: self.has_coordination,
        }
    }

    /// House subjects and rules scoped to this group.
    pub fn rules(&self) -> GroupRuleRead<'_> {
        GroupRuleRead {
            conn: self.conn,
            group_id: &self.record.id,
            available: self.has_coordination,
        }
    }

    /// Requests and standing rulings scoped to this group.
    pub fn requests(&self) -> GroupRequestRead<'_> {
        GroupRequestRead {
            conn: self.conn,
            group_id: &self.record.id,
            available: self.has_coordination,
        }
    }

    /// Mail envelopes and thread links scoped to this group.
    pub fn messages(&self) -> GroupMessages<'_> {
        GroupMessages {
            conn: self.conn,
            group_id: &self.record.id,
            available: self.has_coordination,
        }
    }

    /// Watches and reader lease status scoped to this group.
    pub fn watch(&self) -> GroupWatchRead<'_> {
        GroupWatchRead {
            conn: self.conn,
            group_id: &self.record.id,
            available: self.has_coordination,
        }
    }

    /// Per-seat hook waiter lease status scoped to this group.
    pub fn hook_waiter(&self) -> GroupHookWaiterRead<'_> {
        GroupHookWaiterRead {
            conn: self.conn,
            group_id: &self.record.id,
            available: self.has_coordination,
            has_session_routing: self.has_session_routing,
        }
    }

    /// Durable verification artifact metadata scoped to this group.
    pub fn artifacts(&self) -> GroupArtifactRead<'_> {
        GroupArtifactRead {
            conn: self.conn,
            group_id: &self.record.id,
            available: self.has_artifact,
        }
    }

    /// The `duty.toml` snapshot pinned when this group opened, if one was pinned.
    pub fn pinned_duty(&self) -> Result<Option<PinnedDuty>, Error> {
        if !self.has_staffing {
            return Ok(None);
        }
        staffing::pinned_duty(self.conn, &self.record.id)
    }

    /// The current staffing plan of this group, if one was staged at opening.
    pub fn plan(&self) -> Result<Option<GroupPlanRecord>, Error> {
        if !self.has_staffing {
            return Ok(None);
        }
        staffing::plan(self.conn, &self.record.id)
    }

    /// Pending host work recorded for planned seats, in seat order.
    pub fn seat_starts(&self) -> Result<Vec<SeatStart>, Error> {
        if !self.has_staffing {
            return Ok(Vec::new());
        }
        staffing::seat_starts(
            self.conn,
            &self.record.id,
            self.has_pickup,
            self.has_pickup_replace,
            self.has_pickup_intent,
        )
    }

    /// Persisted deployed units in this group in creation and ID order.
    pub fn units(&self) -> Result<Vec<GroupUnitRecord>, Error> {
        if !self.has_unit {
            return Ok(Vec::new());
        }
        unit::list_units(self.conn, &self.record.id)
    }

    /// One persisted deployed unit in this group by ID, if present.
    pub fn unit(&self, unit_id: &str) -> Result<Option<GroupUnitRecord>, Error> {
        if !self.has_unit {
            return Ok(None);
        }
        unit::get_unit(self.conn, &self.record.id, unit_id)
    }

    /// Persisted temporary private helpers in this group, optionally filtered to one squad.
    pub fn unit_privates(
        &self,
        squad_id: Option<&str>,
    ) -> Result<Vec<GroupUnitPrivateRecord>, Error> {
        if !self.has_unit {
            return Ok(Vec::new());
        }
        unit::list_privates(self.conn, &self.record.id, squad_id)
    }
}

/// Atomic write transaction permanently scoped to a single non-closed versioned group.
pub struct GroupTx<'a> {
    conn: &'a Connection,
    record: GroupRecord,
}

impl GroupTx<'_> {
    /// Append a report with optimistic checks on its revision and current author assignment.
    pub fn write_handoff(&self, input: &WriteHandoff<'_>) -> Result<HandoffDraft, Error> {
        let current = require_record_by_id(self.conn, self.group_id())?;
        if matches!(current.lifecycle, GroupLifecycle::Closed(_)) {
            return Err(Failure::GroupState("group is closed").into());
        }
        let version = self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(error::sql)?;
        let snapshot = GroupSnapshot::new(self.conn, current, version);
        handoff::append(self.conn, &snapshot, input)
    }

    /// Read the group through the same connection that will commit a checked change.
    pub fn snapshot(&self) -> Result<GroupSnapshot<'_>, Error> {
        let version = self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(error::sql)?;
        Ok(GroupSnapshot::new(self.conn, self.record.clone(), version))
    }

    /// Append only if the evidence reviewed by the caller remains current.
    pub fn append_duty(
        &self,
        seat: &str,
        expected: &[crate::contract::duty::Event],
        event: &crate::contract::duty::Event,
    ) -> Result<bool, Error> {
        super::duty::append(self.conn, self.group_id(), seat, expected, event)
    }

    /// Stable group identifier this transaction is scoped to.
    #[must_use]
    pub fn group_id(&self) -> &GroupId {
        &self.record.id
    }

    /// Committed metadata record visible when this scoped transaction opened.
    #[must_use]
    pub fn record(&self) -> &GroupRecord {
        &self.record
    }

    /// Seat bindings, occupant generations and wake reservations scoped to this group.
    pub fn seats(&self) -> GroupSeats<'_> {
        GroupSeats {
            conn: self.conn,
            group_id: &self.record.id,
        }
    }

    /// Applied roster mutations scoped to this group.
    pub fn roster(&self) -> GroupRosterSeats<'_> {
        GroupRosterSeats {
            conn: self.conn,
            group_id: &self.record.id,
            lifecycle: self.record.lifecycle.state(),
        }
    }

    /// Filed seat card mutations scoped to this group.
    pub fn cards(&self) -> GroupCardMut<'_> {
        GroupCardMut {
            conn: self.conn,
            group_id: &self.record.id,
        }
    }

    /// Authority grant and house class mutations scoped to this group.
    pub fn grants(&self) -> GroupGrantMut<'_> {
        GroupGrantMut {
            conn: self.conn,
            group_id: &self.record.id,
        }
    }

    /// House subject and rule mutations scoped to this group.
    pub fn rules(&self) -> GroupRuleMut<'_> {
        GroupRuleMut {
            conn: self.conn,
            group_id: &self.record.id,
        }
    }

    /// Request mutations scoped to this group.
    pub fn requests(&self) -> GroupRequestMut<'_> {
        GroupRequestMut {
            conn: self.conn,
            group_id: &self.record.id,
        }
    }

    /// Mail mutations scoped to this group.
    pub fn messages(&self) -> GroupMessagesMut<'_> {
        GroupMessagesMut {
            conn: self.conn,
            group_id: &self.record.id,
        }
    }

    /// Watch set, handover and probe failure mutations scoped to this group.
    pub fn watch(&self) -> GroupWatch<'_> {
        GroupWatch {
            conn: self.conn,
            group_id: &self.record.id,
        }
    }

    /// Watch reader lease mutations scoped to this group.
    pub fn watch_reader(&self) -> GroupWatchLease<'_> {
        GroupWatchLease {
            conn: self.conn,
            group_id: &self.record.id,
        }
    }

    /// Per-seat hook waiter lease mutations scoped to this group.
    pub fn hook_waiter(&self) -> GroupHookWaiter<'_> {
        GroupHookWaiter {
            conn: self.conn,
            group_id: &self.record.id,
        }
    }

    /// Append-only audit writer scoped to this group.
    pub fn audit(&self) -> GroupAudit<'_> {
        GroupAudit {
            conn: self.conn,
            group_id: &self.record.id,
        }
    }

    /// The `duty.toml` snapshot pinned when this group opened, if one was pinned.
    pub fn pinned_duty(&self) -> Result<Option<PinnedDuty>, Error> {
        staffing::pinned_duty(self.conn, &self.record.id)
    }

    /// The current staffing plan of this group, if one was staged at opening.
    pub fn plan(&self) -> Result<Option<GroupPlanRecord>, Error> {
        staffing::plan(self.conn, &self.record.id)
    }

    /// Pending host work recorded for planned seats, in seat order.
    pub fn seat_starts(&self) -> Result<Vec<SeatStart>, Error> {
        staffing::seat_starts(self.conn, &self.record.id, true, true, true)
    }

    /// One seat's pending host work, if the seat has a planned start.
    pub fn seat_start(&self, seat: &str) -> Result<Option<SeatStart>, Error> {
        staffing::seat_start(self.conn, &self.record.id, seat)
    }

    /// Persist a host request on one seat's start before the host is invoked.
    pub fn begin_start(&self, begin: &BeginSeatStart<'_>) -> Result<SeatStart, Error> {
        if matches!(self.record.lifecycle, GroupLifecycle::Suspended(_)) {
            return Err(
                Failure::GroupState("cannot begin a seat start while group is suspended").into(),
            );
        }
        staffing::begin_start(self.conn, &self.record.id, begin)
    }

    /// Bind a verified host session to a starting seat and mark its start online, together with
    /// the indexed session route, occupant generation and seat history.
    pub fn confirm_start(&self, confirm: &ConfirmSeatStart<'_>) -> Result<SeatBindResult, Error> {
        if matches!(self.record.lifecycle, GroupLifecycle::Suspended(_)) {
            return Err(Failure::GroupState(
                "cannot confirm a seat start while group is suspended",
            )
            .into());
        }
        staffing::confirm_start(self.conn, &self.record.id, confirm)
    }

    /// Mark the starting request `token` failed; `false` when a newer request superseded it.
    pub fn fail_start(
        &self,
        seat: &str,
        token: &str,
        action: &str,
        reason: &str,
        at: i64,
    ) -> Result<bool, Error> {
        staffing::fail_start(self.conn, &self.record.id, seat, token, action, reason, at)
    }

    /// Return the starting request `token` to a pending manual start; `false` when a newer
    /// request superseded it.
    pub fn release_start(
        &self,
        seat: &str,
        token: &str,
        action: &str,
        at: i64,
    ) -> Result<bool, Error> {
        staffing::release_start(self.conn, &self.record.id, seat, token, action, at)
    }

    /// Record the chat-title outcome for the online occupant at `generation`; `true` only for
    /// that occupant's first unavailable-rename notice.
    pub fn record_title(
        &self,
        seat: &str,
        generation: u64,
        title: &str,
        state: TitleState,
        at: i64,
    ) -> Result<bool, Error> {
        staffing::record_title(
            self.conn,
            &self.record.id,
            seat,
            generation,
            title,
            state,
            at,
        )
    }

    /// Pin the validated `duty.toml` snapshot, record the opening plan and persist planned host
    /// starts in the transaction that opened this group (revision 1 only, once).
    pub fn stage_opening(&self, stage: &StageOpening<'_>) -> Result<(), Error> {
        staffing::stage_opening(
            self.conn,
            &self.record.id,
            &self.record.opening_attempt,
            self.record.revision,
            stage,
        )
    }

    /// Replace the current plan committed at `revision`, keeping the opening digest.
    pub fn replace_plan(&self, digest: &str, plan: &str, revision: u64) -> Result<(), Error> {
        staffing::replace_plan(self.conn, &self.record.id, digest, plan, revision)
    }

    /// Persist planned host starts for new seats at `revision`, and refresh still-planned starts
    /// whose action changed; non-planned starts and unchanged actions are kept.
    pub fn plan_starts(
        &self,
        starts: &[NewSeatStart<'_>],
        revision: u64,
        at: i64,
    ) -> Result<(), Error> {
        staffing::plan_starts(self.conn, &self.record.id, starts, revision, at)
    }

    /// Drop still-planned host starts, except released ones, for seats removed from the plan.
    pub fn drop_planned_starts(&self, seats: &[String]) -> Result<(), Error> {
        staffing::drop_planned_starts(self.conn, &self.record.id, seats)
    }

    /// Record that the named seats' launch assignments changed or left the plan so an in-flight
    /// host confirmation cannot bind for an obsolete assignment.
    pub fn invalidate_start_assignments(&self, seats: &[String]) -> Result<(), Error> {
        staffing::invalidate_start_assignments(self.conn, &self.record.id, seats)
    }

    /// Whether the seat's start still holds the assignment revision recorded when it began.
    pub fn seat_start_assignment_current(&self, seat: &str) -> Result<bool, Error> {
        staffing::seat_start_assignment_current(self.conn, &self.record.id, seat)
    }

    /// Durable verification artifact metadata readable inside this write transaction.
    pub fn artifacts(&self) -> GroupArtifactRead<'_> {
        GroupArtifactRead {
            conn: self.conn,
            group_id: &self.record.id,
            available: true,
        }
    }

    /// Persisted deployed units in this group inside this write transaction.
    pub fn units(&self) -> Result<Vec<GroupUnitRecord>, Error> {
        unit::list_units(self.conn, &self.record.id)
    }

    /// One persisted deployed unit in this group by ID inside this write transaction.
    pub fn unit(&self, unit_id: &str) -> Result<Option<GroupUnitRecord>, Error> {
        unit::get_unit(self.conn, &self.record.id, unit_id)
    }

    /// One persisted deployed unit in this group by its idempotency request key.
    pub fn unit_by_request_id(&self, request_id: &str) -> Result<Option<GroupUnitRecord>, Error> {
        unit::get_unit_by_request_id(self.conn, &self.record.id, request_id)
    }

    /// Persisted temporary private helpers in this group inside this write transaction.
    pub fn unit_privates(
        &self,
        squad_id: Option<&str>,
    ) -> Result<Vec<GroupUnitPrivateRecord>, Error> {
        unit::list_privates(self.conn, &self.record.id, squad_id)
    }

    /// Read the most recent mode handoff inside this transaction.
    pub fn mode_checkpoint(&self, unit: &str) -> Result<Option<String>, Error> {
        load_mode_checkpoint(self.conn, self.group_id(), unit)
    }

    /// Append the checkpoint alongside group history and any resulting plan change.
    pub fn save_mode_checkpoint(&self, unit: &str, value: &str) -> Result<(), Error> {
        self.conn
            .execute(
                "INSERT INTO group_mode(group_id,unit_id,checkpoint,revision) VALUES (?1,?2,?3,?4)",
                params![
                    self.record.id.as_str(),
                    unit,
                    value,
                    group::revision_to_sql(self.record.revision)?
                ],
            )
            .map_err(error::sql)?;
        Ok(())
    }

    /// Convert the staged squad to regular attack staffing in the handoff transaction.
    pub fn activate_squad(&self, unit: &str) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE group_unit SET temporary=0 WHERE group_id=?1 AND unit_id=?2 AND kind='squad' AND retired_at IS NULL",
            params![self.record.id.as_str(),unit]
        ).map_err(error::sql)?;
        Ok(())
    }

    /// Insert one deployed unit record inside this write transaction.
    pub fn insert_unit(&self, record: &NewGroupUnit<'_>) -> Result<(), Error> {
        unit::insert_unit(self.conn, &self.record.id, record)
    }

    /// Insert one temporary private helper record under a squad inside this write transaction.
    pub fn insert_unit_private(&self, helper: &NewGroupUnitPrivate<'_>) -> Result<(), Error> {
        unit::insert_private(self.conn, &self.record.id, helper)
    }

    /// Update plan-owned fields on an active deployed unit record; returns `false` when missing
    /// or retired.
    pub fn update_unit(&self, record: &UpdateGroupUnit<'_>) -> Result<bool, Error> {
        unit::update_unit(self.conn, &self.record.id, record)
    }

    /// Delete an active planned unit with no child units, no remaining privates, and no
    /// `group_seat` row; returns `false` when missing, retired, occupied, or still referenced by
    /// a child unit or private helper.
    pub fn delete_planned_unit(&self, unit_id: &str) -> Result<bool, Error> {
        unit::delete_planned_unit(self.conn, &self.record.id, unit_id)
    }

    /// Update plan-owned fields on an active private helper record; returns `false` when missing
    /// or reconciled.
    pub fn update_unit_private(&self, helper: &UpdateGroupUnitPrivate<'_>) -> Result<bool, Error> {
        unit::update_private(self.conn, &self.record.id, helper)
    }

    /// Delete an active private helper record; returns `false` when missing or reconciled.
    pub fn delete_active_unit_private(&self, private_id: &str) -> Result<bool, Error> {
        unit::delete_active_private(self.conn, &self.record.id, private_id)
    }

    /// Mark an active unit retired with confirmed pickup fields and reconcile its active privates.
    pub fn retire_unit(&self, retire: &RetireGroupUnit<'_>) -> Result<Vec<String>, Error> {
        unit::retire_unit(self.conn, &self.record.id, retire)
    }
}

/// Read-only view of all versioned groups inside a Formation home snapshot.
pub struct HomeGroupRead<'a> {
    pub(crate) conn: &'a Connection,
}

impl HomeGroupRead<'_> {
    /// Read one versioned group by ID, if present.
    pub fn get(&self, id: &GroupId) -> Result<Option<GroupRecord>, Error> {
        load_record_by_id(self.conn, id)
    }

    /// List all versioned groups stored in this home in ascending open-time and ID order.
    pub fn list(&self) -> Result<Vec<GroupRecord>, Error> {
        load_all_records(self.conn)
    }

    /// Look up the group bound to `attempt`, if any.
    pub fn by_opening_attempt(
        &self,
        attempt: &OpeningAttempt,
    ) -> Result<Option<GroupRecord>, Error> {
        let Some(entry) = load_opening_attempt(self.conn, attempt)? else {
            return Ok(None);
        };
        let record = load_record_by_id(self.conn, &entry.group_id)?.ok_or_else(|| {
            Failure::HomeCorrupt(format!(
                "opening attempt {} references missing group {}",
                entry.attempt, entry.group_id
            ))
        })?;
        Ok(Some(record))
    }

    /// Read the immutable opening-attempt record bound to `attempt`, if any.
    pub fn opening_attempt(
        &self,
        attempt: &OpeningAttempt,
    ) -> Result<Option<OpeningAttemptRecord>, Error> {
        load_opening_attempt(self.conn, attempt)
    }

    /// Read all committed transaction history entries for `id` in ascending revision order.
    pub fn history(&self, id: &GroupId) -> Result<Vec<GroupChange>, Error> {
        verify_group_format_for(self.conn, id)?;
        load_history_for(self.conn, id, None, None)
    }

    /// Read committed transaction history for `id` strictly after `after_revision`, bounded by
    /// `limit`.
    pub fn history_page(
        &self,
        id: &GroupId,
        after_revision: Option<u64>,
        limit: usize,
    ) -> Result<Vec<GroupChange>, Error> {
        verify_group_format_for(self.conn, id)?;
        if limit == 0 {
            return Ok(Vec::new());
        }
        load_history_for(self.conn, id, after_revision, Some(limit))
    }
}

/// Transactional mutations over versioned groups inside a Formation home database.
pub struct HomeGroupMut<'a> {
    pub(crate) conn: &'a Connection,
}

impl HomeGroupMut<'_> {
    /// Open a group and pin its selected predecessor in the same transaction.
    pub fn open_with_predecessor(
        &self,
        request: &OpenGroup<'_>,
        source: Option<&OpeningPredecessor>,
    ) -> Result<OpenGroupOutcome, Error> {
        if let Some(source) = source
            && let Some(revision) = source.revision
            && !load_record_by_id(self.conn, &source.group)?.is_some_and(|record| {
                record.revision == revision && matches!(record.lifecycle, GroupLifecycle::Closed(_))
            })
        {
            return Err(Failure::InvalidHandoff("predecessor closure changed").into());
        }
        let outcome = self.open(request)?;
        if let Some(source) = source {
            match &outcome {
                OpenGroupOutcome::Created(record) => {
                    handoff::pin_predecessor(self.conn, &record.id, source)?
                }
                OpenGroupOutcome::Resumed(record) => {
                    if handoff::predecessor(self.conn, &record.id)?.as_ref() != Some(source) {
                        return Err(Failure::InvalidHandoff(
                            "opening already recorded a different predecessor",
                        )
                        .into());
                    }
                }
            }
        }
        Ok(outcome)
    }

    /// Read one versioned group by ID inside this write transaction.
    pub fn get(&self, id: &GroupId) -> Result<Option<GroupRecord>, Error> {
        load_record_by_id(self.conn, id)
    }

    /// List all versioned groups inside this write transaction.
    pub fn list(&self) -> Result<Vec<GroupRecord>, Error> {
        load_all_records(self.conn)
    }

    /// Read the immutable opening-attempt record bound to `attempt`, if any.
    pub fn opening_attempt(
        &self,
        attempt: &OpeningAttempt,
    ) -> Result<Option<OpeningAttemptRecord>, Error> {
        load_opening_attempt(self.conn, attempt)
    }

    /// Read all committed transaction history entries for `id` inside this write transaction.
    pub fn history(&self, id: &GroupId) -> Result<Vec<GroupChange>, Error> {
        verify_group_format_for(self.conn, id)?;
        load_history_for(self.conn, id, None, None)
    }

    /// Read paged transaction history for `id` strictly after `after_revision`, bounded by
    /// `limit`.
    pub fn history_page(
        &self,
        id: &GroupId,
        after_revision: Option<u64>,
        limit: usize,
    ) -> Result<Vec<GroupChange>, Error> {
        verify_group_format_for(self.conn, id)?;
        if limit == 0 {
            return Ok(Vec::new());
        }
        load_history_for(self.conn, id, after_revision, Some(limit))
    }

    /// Open a new versioned group in this home or idempotently resume a matching opening attempt.
    ///
    /// Allocates local IDs and binds the opening attempt atomically inside the active SQLite write
    /// transaction, leaving zero partial rows on conflict or unsupported versions.
    pub fn open(&self, request: &OpenGroup<'_>) -> Result<OpenGroupOutcome, Error> {
        group::validate_requested_format(request.format_version)?;
        if let Some(existing_attempt) = load_opening_attempt(self.conn, request.opening_attempt)? {
            return resume_existing_attempt(self.conn, existing_attempt, request);
        }

        let (id, id_origin) = match request.identity {
            GroupIdentityRequest::Scribe(id) => {
                if group_id_exists(self.conn, id)? {
                    return Err(
                        Failure::GroupIdentityConflict("group id is already reserved").into(),
                    );
                }
                (id.clone(), GroupIdOrigin::Scribe)
            }
            GroupIdentityRequest::Local(Some(id)) => {
                if group_id_exists(self.conn, id)? {
                    return Err(
                        Failure::GroupIdentityConflict("group id is already reserved").into(),
                    );
                }
                (id.clone(), GroupIdOrigin::Local)
            }
            GroupIdentityRequest::Local(None) => {
                (allocate_unique_local_id(self.conn)?, GroupIdOrigin::Local)
            }
        };

        let record = GroupRecord {
            id,
            id_origin,
            format_version: GROUP_FORMAT_VERSION,
            revision: 1,
            opening_attempt: request.opening_attempt.clone(),
            lifecycle: GroupLifecycle::Active,
            title: request.title.map(str::to_owned),
            opened_at: request.at,
            opened_by: request.actor.map(str::to_owned),
            updated_at: request.at,
            updated_by: request.actor.map(str::to_owned),
        };
        let affected_json =
            serde_json::to_string(request.affected_ids).map_err(error::group_encode)?;
        let evidence_json =
            serde_json::to_string(request.evidence_refs).map_err(error::group_encode)?;

        self.conn
            .execute(
                "INSERT INTO group_record(
                    group_id, id_origin, format_version, revision, opening_attempt, lifecycle,
                    title, opened_at, opened_by, updated_at, updated_by, close_successors
                 ) VALUES (?1, ?2, ?3, 1, ?4, 'active', ?5, ?6, ?7, ?8, ?9, '[]')",
                params![
                    record.id.as_str(),
                    record.id_origin.as_str(),
                    i64::from(record.format_version),
                    record.opening_attempt.as_str(),
                    record.title,
                    record.opened_at,
                    record.opened_by,
                    record.updated_at,
                    record.updated_by,
                ],
            )
            .map_err(error::sql)?;

        self.conn
            .execute(
                "INSERT INTO opening_attempt(
                    attempt_id, group_id, id_origin, format_version, title, reason, affected_ids,
                    evidence_refs, opened_at, opened_by
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    record.opening_attempt.as_str(),
                    record.id.as_str(),
                    record.id_origin.as_str(),
                    i64::from(record.format_version),
                    record.title,
                    request.reason,
                    affected_json,
                    evidence_json,
                    record.opened_at,
                    record.opened_by,
                ],
            )
            .map_err(error::sql)?;

        group::append_history(
            self.conn,
            &group::NewHistoryRow {
                revision: 1,
                group_id: &record.id,
                kind: GroupChangeKind::Open,
                at: request.at,
                actor: request.actor,
                reason: request.reason,
                affected_ids: request.affected_ids,
                evidence_refs: request.evidence_refs,
            },
        )?;
        Ok(OpenGroupOutcome::Created(record))
    }

    /// Commit a metadata or staffing transaction for `id` against `expected_revision`.
    pub fn update(&self, id: &GroupId, change: &GroupUpdate<'_>) -> Result<GroupRecord, Error> {
        if !matches!(
            change.kind,
            GroupChangeKind::Update | GroupChangeKind::Apply
        ) {
            return Err(Failure::InvalidGroupInput(
                "group update requires the update or apply change kind",
            )
            .into());
        }
        let existing = require_record_by_id(self.conn, id)?;
        group::check_expected_revision(change.expected_revision, existing.revision)?;
        match existing.lifecycle {
            GroupLifecycle::Closed(_) => {
                return Err(Failure::GroupState("group is closed").into());
            }
            GroupLifecycle::Suspended(_) if change.kind == GroupChangeKind::Apply => {
                return Err(Failure::GroupState(
                    "cannot apply new assignments while group is suspended",
                )
                .into());
            }
            GroupLifecycle::Active | GroupLifecycle::Suspended(_) => {}
        }
        let next_revision = group::checked_next_revision(existing.revision)?;
        let title = match change.title {
            Some(replacement) => replacement.map(str::to_owned),
            None => existing.title.clone(),
        };
        let changed = self
            .conn
            .execute(
                "UPDATE group_record
                 SET revision = ?1, title = ?2, updated_at = ?3, updated_by = ?4
                 WHERE group_id = ?5 AND revision = ?6",
                params![
                    group::revision_to_sql(next_revision)?,
                    title,
                    change.at,
                    change.actor,
                    existing.id.as_str(),
                    group::revision_to_sql(existing.revision)?,
                ],
            )
            .map_err(error::sql)?;
        group::ensure_updated(changed, change.expected_revision, existing.revision)?;
        group::append_history(
            self.conn,
            &group::NewHistoryRow {
                revision: next_revision,
                group_id: &existing.id,
                kind: change.kind,
                at: change.at,
                actor: change.actor,
                reason: change.reason,
                affected_ids: change.affected_ids,
                evidence_refs: change.evidence_refs,
            },
        )?;
        Ok(GroupRecord {
            revision: next_revision,
            title,
            updated_at: change.at,
            updated_by: change.actor.map(str::to_owned),
            ..existing
        })
    }

    /// Suspend an active group `id` against `expected_revision`.
    pub fn suspend(
        &self,
        id: &GroupId,
        change: &GroupTransition<'_>,
    ) -> Result<GroupRecord, Error> {
        let existing = require_record_by_id(self.conn, id)?;
        group::check_expected_revision(change.expected_revision, existing.revision)?;
        match existing.lifecycle {
            GroupLifecycle::Active => {}
            GroupLifecycle::Suspended(_) => {
                return Err(Failure::GroupState("group is already suspended").into());
            }
            GroupLifecycle::Closed(_) => {
                return Err(Failure::GroupState("group is closed").into());
            }
        }
        let next_revision = group::checked_next_revision(existing.revision)?;
        let reason = group::non_empty_owned(change.reason);
        let changed = self
            .conn
            .execute(
                "UPDATE group_record
                 SET revision = ?1, lifecycle = 'suspended', updated_at = ?2, updated_by = ?3,
                     suspended_at = ?2, suspended_by = ?3, suspended_reason = ?4
                 WHERE group_id = ?5 AND revision = ?6",
                params![
                    group::revision_to_sql(next_revision)?,
                    change.at,
                    change.actor,
                    reason,
                    existing.id.as_str(),
                    group::revision_to_sql(existing.revision)?,
                ],
            )
            .map_err(error::sql)?;
        group::ensure_updated(changed, change.expected_revision, existing.revision)?;
        group::append_history(
            self.conn,
            &group::NewHistoryRow {
                revision: next_revision,
                group_id: &existing.id,
                kind: GroupChangeKind::Suspend,
                at: change.at,
                actor: change.actor,
                reason: change.reason,
                affected_ids: change.affected_ids,
                evidence_refs: change.evidence_refs,
            },
        )?;
        Ok(GroupRecord {
            revision: next_revision,
            lifecycle: GroupLifecycle::Suspended(GroupSuspension {
                at: change.at,
                by: change.actor.map(str::to_owned),
                reason,
            }),
            updated_at: change.at,
            updated_by: change.actor.map(str::to_owned),
            ..existing
        })
    }

    /// Resume a suspended group `id` against `expected_revision`.
    pub fn resume(&self, id: &GroupId, change: &GroupTransition<'_>) -> Result<GroupRecord, Error> {
        let existing = require_record_by_id(self.conn, id)?;
        group::check_expected_revision(change.expected_revision, existing.revision)?;
        match existing.lifecycle {
            GroupLifecycle::Suspended(_) => {}
            GroupLifecycle::Active => {
                return Err(Failure::GroupState("group is not suspended").into());
            }
            GroupLifecycle::Closed(_) => {
                return Err(Failure::GroupState("group is closed").into());
            }
        }
        let next_revision = group::checked_next_revision(existing.revision)?;
        let changed = self
            .conn
            .execute(
                "UPDATE group_record
                 SET revision = ?1, lifecycle = 'active', updated_at = ?2, updated_by = ?3,
                     suspended_at = NULL, suspended_by = NULL, suspended_reason = NULL
                 WHERE group_id = ?4 AND revision = ?5",
                params![
                    group::revision_to_sql(next_revision)?,
                    change.at,
                    change.actor,
                    existing.id.as_str(),
                    group::revision_to_sql(existing.revision)?,
                ],
            )
            .map_err(error::sql)?;
        group::ensure_updated(changed, change.expected_revision, existing.revision)?;
        group::append_history(
            self.conn,
            &group::NewHistoryRow {
                revision: next_revision,
                group_id: &existing.id,
                kind: GroupChangeKind::Resume,
                at: change.at,
                actor: change.actor,
                reason: change.reason,
                affected_ids: change.affected_ids,
                evidence_refs: change.evidence_refs,
            },
        )?;
        Ok(GroupRecord {
            revision: next_revision,
            lifecycle: GroupLifecycle::Active,
            updated_at: change.at,
            updated_by: change.actor.map(str::to_owned),
            ..existing
        })
    }

    /// Record final closure of group `id` against `expected_revision`.
    pub fn close(&self, id: &GroupId, change: &CloseGroup<'_>) -> Result<GroupRecord, Error> {
        self.close_with_handoff_gaps(id, change, &[])
    }

    /// Close the group and freeze the gap assignments confirmed by its closing authority.
    pub fn close_with_handoff_gaps(
        &self,
        id: &GroupId,
        change: &CloseGroup<'_>,
        gaps: &[ArchivedHandoffGap],
    ) -> Result<GroupRecord, Error> {
        group::validate_close_successors(change.kind, change.successors)?;
        if !gaps.is_empty()
            && (change.kind != GroupCloseKind::Incomplete
                || !gaps
                    .iter()
                    .all(|gap| change.successors.contains(&gap.successor)))
        {
            return Err(Failure::InvalidHandoff(
                "archived gaps require named accepting successors",
            )
            .into());
        }
        let existing = require_record_by_id(self.conn, id)?;
        group::check_expected_revision(change.expected_revision, existing.revision)?;
        match existing.lifecycle {
            GroupLifecycle::Active | GroupLifecycle::Suspended(_) => {}
            GroupLifecycle::Closed(_) => {
                return Err(Failure::GroupState("group is already closed").into());
            }
        }
        let next_revision = group::checked_next_revision(existing.revision)?;
        let reason = group::non_empty_owned(change.reason);
        let successors_json =
            serde_json::to_string(change.successors).map_err(error::group_encode)?;
        let changed = self
            .conn
            .execute(
                "UPDATE group_record
                 SET revision = ?1, lifecycle = 'closed', updated_at = ?2, updated_by = ?3,
                     suspended_at = NULL, suspended_by = NULL, suspended_reason = NULL,
                     closed_at = ?2, closed_by = ?3, close_kind = ?4, close_reason = ?5,
                     close_successors = ?6
                 WHERE group_id = ?7 AND revision = ?8",
                params![
                    group::revision_to_sql(next_revision)?,
                    change.at,
                    change.actor,
                    change.kind.as_str(),
                    reason,
                    successors_json,
                    existing.id.as_str(),
                    group::revision_to_sql(existing.revision)?,
                ],
            )
            .map_err(error::sql)?;
        group::ensure_updated(changed, change.expected_revision, existing.revision)?;
        group::append_history(
            self.conn,
            &group::NewHistoryRow {
                revision: next_revision,
                group_id: &existing.id,
                kind: GroupChangeKind::Close,
                at: change.at,
                actor: change.actor,
                reason: change.reason,
                affected_ids: change.affected_ids,
                evidence_refs: change.evidence_refs,
            },
        )?;
        let closed = GroupRecord {
            revision: next_revision,
            lifecycle: GroupLifecycle::Closed(GroupClosure {
                at: change.at,
                by: change.actor.map(str::to_owned),
                kind: change.kind,
                reason,
                successors: change.successors.to_vec(),
            }),
            updated_at: change.at,
            updated_by: change.actor.map(str::to_owned),
            ..existing
        };
        let version = self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(error::sql)?;
        handoff::freeze(
            self.conn,
            &GroupSnapshot::new(self.conn, closed.clone(), version),
            gaps,
        )?;
        seat::release_sessions_on_close(self.conn, &closed.id, change.at)?;
        watch::stop_reader_on_close(self.conn, &closed.id, change.at)?;
        Ok(closed)
    }
}

struct RawAttemptRow {
    attempt_id: String,
    group_id: String,
    id_origin: String,
    format_version: i64,
    title: Option<String>,
    reason: String,
    affected_ids: String,
    evidence_refs: String,
    opened_at: i64,
    opened_by: Option<String>,
}

/// Measure the byte sizes of `formation.sqlite3` and its `-wal` / `-shm` sidecar files without
/// opening file descriptors or disturbing SQLite locks.
pub(crate) fn wal_file_bytes(root: &Path) -> Result<HomeWalFileBytes, Error> {
    if !cw_fs::inspect_dir(root).map_err(Failure::from)? {
        return Err(Failure::HomeNotFound(root.to_owned()).into());
    }
    let db_path = root.join(HOME_DB_FILENAME);
    let Some(db_bytes) = scaffold::file_len(&db_path)? else {
        return Err(Failure::HomeNotFound(root.to_owned()).into());
    };
    let wal_bytes = scaffold::file_len(&sidecar_path(&db_path, "-wal"))?;
    let shm_bytes = scaffold::file_len(&sidecar_path(&db_path, "-shm"))?;
    Ok(HomeWalFileBytes {
        db_bytes,
        wal_bytes,
        shm_bytes,
    })
}

/// Run a bounded, non-blocking `PASSIVE` WAL checkpoint against `formation.sqlite3`, deferring
/// safely on contention and preserving `synchronous=FULL` and WAL sidecars.
pub(crate) fn maintain_wal_passive(
    root: &Path,
    lock_wait: Duration,
) -> Result<WalMaintenanceReport, Error> {
    let started = Instant::now();
    let before_bytes = wal_file_bytes(root)?;
    let db_path = root.join(HOME_DB_FILENAME);
    let writer = match sqlite::open_home(root, lock_wait).open_writer() {
        Ok(writer) => writer,
        Err(cw_sqlite::Error::Locked { .. }) => {
            return Ok(deferred_before_checkpoint(
                WalCheckpointMode::Passive,
                before_bytes,
                wal_file_bytes(root)?,
                started,
            ));
        }
        Err(error) => return Err(Failure::from(error).into()),
    };
    let _ = verify_home_table_format(writer.connection())?;
    let synchronous_full = sqlite::is_synchronous_full(writer.connection(), &db_path)?;
    let frames = sqlite::checkpoint_passive(writer.connection(), &db_path)?;
    drop(writer);

    let after_bytes = wal_file_bytes(root)?;
    let incomplete = frames
        .uncheckpointed_frames()
        .is_some_and(|remaining| remaining > 0);
    let outcome = if frames.busy || incomplete {
        WalMaintenanceOutcome::DeferredContention
    } else {
        WalMaintenanceOutcome::Completed
    };
    Ok(WalMaintenanceReport {
        mode: WalCheckpointMode::Passive,
        outcome,
        before_bytes,
        after_bytes,
        frames: Some(frames),
        elapsed_ms: elapsed_millis(started),
        synchronous_full: Some(synchronous_full),
        sidecars_preserved: sidecars_preserved(before_bytes, after_bytes),
    })
}

/// Attempt a bounded idle `TRUNCATE` checkpoint through `cw_sqlite::Writer::checkpoint_truncate()`
/// when `-wal` is at least `min_wal_bytes`, deferring safely on contention and never deleting
/// sidecar files manually.
pub(crate) fn reclaim_idle_wal(
    root: &Path,
    min_wal_bytes: u64,
    lock_wait: Duration,
) -> Result<WalMaintenanceReport, Error> {
    let started = Instant::now();
    let before_bytes = wal_file_bytes(root)?;
    let db_path = root.join(HOME_DB_FILENAME);
    if before_bytes.wal_bytes_or_zero() < min_wal_bytes {
        match sqlite::open_home(root, lock_wait).preflight() {
            Ok(()) => {}
            Err(cw_sqlite::Error::Locked { .. }) => {
                return Ok(deferred_before_checkpoint(
                    WalCheckpointMode::Truncate,
                    before_bytes,
                    wal_file_bytes(root)?,
                    started,
                ));
            }
            Err(error) => return Err(Failure::from(error).into()),
        }
        return Ok(WalMaintenanceReport {
            mode: WalCheckpointMode::Truncate,
            outcome: WalMaintenanceOutcome::SkippedBelowThreshold,
            before_bytes,
            after_bytes: before_bytes,
            frames: None,
            elapsed_ms: elapsed_millis(started),
            synchronous_full: None,
            sidecars_preserved: true,
        });
    }

    let writer = match sqlite::open_home(root, lock_wait).open_writer() {
        Ok(writer) => writer,
        Err(cw_sqlite::Error::Locked { .. }) => {
            return Ok(deferred_before_checkpoint(
                WalCheckpointMode::Truncate,
                before_bytes,
                wal_file_bytes(root)?,
                started,
            ));
        }
        Err(error) => return Err(Failure::from(error).into()),
    };
    let _ = verify_home_table_format(writer.connection())?;
    let synchronous_full = sqlite::is_synchronous_full(writer.connection(), &db_path)?;
    let frames = sqlite::checkpoint_truncate(&writer, &db_path)?;
    drop(writer);

    let after_bytes = wal_file_bytes(root)?;
    let outcome = if frames.busy {
        WalMaintenanceOutcome::DeferredContention
    } else {
        WalMaintenanceOutcome::Completed
    };
    Ok(WalMaintenanceReport {
        mode: WalCheckpointMode::Truncate,
        outcome,
        before_bytes,
        after_bytes,
        frames: Some(frames),
        elapsed_ms: elapsed_millis(started),
        synchronous_full: Some(synchronous_full),
        sidecars_preserved: sidecars_preserved(before_bytes, after_bytes),
    })
}

fn deferred_before_checkpoint(
    mode: WalCheckpointMode,
    before_bytes: HomeWalFileBytes,
    after_bytes: HomeWalFileBytes,
    started: Instant,
) -> WalMaintenanceReport {
    WalMaintenanceReport {
        mode,
        outcome: WalMaintenanceOutcome::DeferredContention,
        before_bytes,
        after_bytes,
        frames: Some(WalCheckpointFrames {
            busy: true,
            current_frames: None,
            checkpointed_frames: None,
        }),
        elapsed_ms: elapsed_millis(started),
        synchronous_full: None,
        sidecars_preserved: sidecars_preserved(before_bytes, after_bytes),
    }
}

fn sidecar_path(db_path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(db_path.as_os_str());
    name.push(suffix);
    PathBuf::from(name)
}

fn sidecars_preserved(before: HomeWalFileBytes, after: HomeWalFileBytes) -> bool {
    let wal_ok = before.wal_bytes.is_none() || after.wal_bytes.is_some();
    let shm_ok = before.shm_bytes.is_none() || after.shm_bytes.is_some();
    wal_ok && shm_ok
}

fn elapsed_millis(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Verify that a Formation home snapshot has the expected schema table and container format.
pub(crate) fn verify_home_format(
    conn: &Connection,
    schema_version: u32,
) -> Result<HomeStoreInfo, Error> {
    if !sqlite::has_home_store(schema_version) {
        return Err(Failure::HomeCorrupt(format!(
            "unsupported home schema version {schema_version}"
        ))
        .into());
    }
    let format_version = verify_home_table_format(conn)?;
    Ok(HomeStoreInfo {
        format_version,
        schema_version,
    })
}

/// Verify that a migrated Formation home write connection has a supported container format.
pub(crate) fn verify_home_table_format(conn: &Connection) -> Result<u32, Error> {
    let has_table: bool = conn
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'home_store'
             )",
            [],
            |row| row.get(0),
        )
        .map_err(error::sql)?;
    if !has_table {
        return Err(Failure::HomeCorrupt(
            "database is missing home_store metadata table".to_owned(),
        )
        .into());
    }
    let raw: Option<i64> = conn
        .query_row(
            "SELECT format_version FROM home_store WHERE singleton = 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(error::sql)?;
    let Some(raw) = raw else {
        return Err(Failure::HomeCorrupt("home_store metadata row is missing".to_owned()).into());
    };
    let found = u32::try_from(raw).map_err(|_| {
        Failure::HomeCorrupt(format!("home store format version out of range: {raw}"))
    })?;
    if found != HOME_FORMAT_VERSION {
        return Err(Failure::UnsupportedHomeFormat {
            found,
            supported: HOME_FORMAT_VERSION,
        }
        .into());
    }
    Ok(found)
}

fn resume_existing_attempt(
    conn: &Connection,
    existing: OpeningAttemptRecord,
    request: &OpenGroup<'_>,
) -> Result<OpenGroupOutcome, Error> {
    let matches_identity = match request.identity {
        GroupIdentityRequest::Scribe(id) => {
            existing.id_origin == GroupIdOrigin::Scribe && existing.group_id == *id
        }
        GroupIdentityRequest::Local(Some(id)) => {
            existing.id_origin == GroupIdOrigin::Local && existing.group_id == *id
        }
        GroupIdentityRequest::Local(None) => existing.id_origin == GroupIdOrigin::Local,
    };
    if !matches_identity {
        return Err(Failure::GroupIdentityConflict(
            "opening attempt is already bound to a different group identity",
        )
        .into());
    }
    let matches_plan = existing.format_version == request.format_version
        && existing.title.as_deref() == request.title
        && existing.reason == request.reason
        && existing.affected_ids.as_slice() == request.affected_ids
        && existing.evidence_refs.as_slice() == request.evidence_refs
        && existing.opened_by.as_deref() == request.actor;
    if !matches_plan {
        return Err(Failure::GroupPlanConflict(
            "opening attempt is already bound to a different opening plan",
        )
        .into());
    }
    let record = load_record_by_id(conn, &existing.group_id)?.ok_or_else(|| {
        Failure::HomeCorrupt(format!(
            "opening attempt {} references missing group {}",
            existing.attempt, existing.group_id
        ))
    })?;
    if record.opening_attempt != existing.attempt {
        return Err(Failure::HomeCorrupt(format!(
            "group {} opening attempt does not match attempt table",
            record.id
        ))
        .into());
    }
    Ok(OpenGroupOutcome::Resumed(record))
}

pub(super) fn group_id_exists(conn: &Connection, id: &GroupId) -> Result<bool, Error> {
    conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM group_record WHERE group_id = ?1
            UNION ALL
            SELECT 1 FROM group_import WHERE source_room = ?1
        )",
        [id.as_str()],
        |row| row.get(0),
    )
    .map_err(error::sql)
}

fn allocate_unique_local_id(conn: &Connection) -> Result<GroupId, Error> {
    loop {
        let candidate = group::allocate_local_id_on(conn)?;
        if !group_id_exists(conn, &candidate)? {
            return Ok(candidate);
        }
    }
}

fn require_record_by_id(conn: &Connection, id: &GroupId) -> Result<GroupRecord, Error> {
    load_record_by_id(conn, id)?.ok_or_else(|| Failure::GroupNotFound.into())
}

fn load_record_by_id(conn: &Connection, id: &GroupId) -> Result<Option<GroupRecord>, Error> {
    let query = format!(
        "SELECT {} FROM group_record WHERE group_id = ?1",
        group::RECORD_COLUMNS
    );
    let raw = conn
        .query_row(&query, [id.as_str()], group::decode_raw_record)
        .optional()
        .map_err(error::sql)?;
    let Some(raw) = raw else {
        return Ok(None);
    };
    Ok(Some(group::validate_raw_record(raw)?))
}

fn load_all_records(conn: &Connection) -> Result<Vec<GroupRecord>, Error> {
    let query = format!(
        "SELECT {} FROM group_record ORDER BY opened_at ASC, group_id ASC",
        group::RECORD_COLUMNS
    );
    let mut stmt = conn.prepare(&query).map_err(error::sql)?;
    let mapped = stmt
        .query_map([], group::decode_raw_record)
        .map_err(error::sql)?;
    let raw_rows = mapped.collect::<Result<Vec<_>, _>>().map_err(error::sql)?;
    let mut records = Vec::with_capacity(raw_rows.len());
    for raw in raw_rows {
        records.push(group::validate_raw_record(raw)?);
    }
    Ok(records)
}

fn verify_group_format_for(conn: &Connection, id: &GroupId) -> Result<(), Error> {
    let existing: Option<i64> = conn
        .query_row(
            "SELECT format_version FROM group_record WHERE group_id = ?1",
            [id.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(error::sql)?;
    let Some(raw) = existing else {
        return Ok(());
    };
    let found = group::decode_format_version(raw)?;
    group::validate_requested_format(found)
}

fn load_opening_attempt(
    conn: &Connection,
    attempt: &OpeningAttempt,
) -> Result<Option<OpeningAttemptRecord>, Error> {
    let query = format!("SELECT {ATTEMPT_COLUMNS} FROM opening_attempt WHERE attempt_id = ?1");
    let raw = conn
        .query_row(&query, [attempt.as_str()], decode_raw_attempt)
        .optional()
        .map_err(error::sql)?;
    let Some(raw) = raw else {
        return Ok(None);
    };
    Ok(Some(validate_raw_attempt(raw)?))
}

fn decode_raw_attempt(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<RawAttemptRow> {
    Ok(RawAttemptRow {
        attempt_id: row.get(0)?,
        group_id: row.get(1)?,
        id_origin: row.get(2)?,
        format_version: row.get(3)?,
        title: row.get(4)?,
        reason: row.get(5)?,
        affected_ids: row.get(6)?,
        evidence_refs: row.get(7)?,
        opened_at: row.get(8)?,
        opened_by: row.get(9)?,
    })
}

fn validate_raw_attempt(raw: RawAttemptRow) -> Result<OpeningAttemptRecord, Error> {
    let format_version = group::decode_format_version(raw.format_version)?;
    group::validate_requested_format(format_version)?;
    let attempt = OpeningAttempt::try_new(raw.attempt_id)
        .map_err(|_| Failure::HomeCorrupt("invalid stored opening_attempt id".to_owned()))?;
    let group_id = GroupId::try_new(raw.group_id)
        .map_err(|_| Failure::HomeCorrupt("invalid stored opening_attempt group_id".to_owned()))?;
    let id_origin = GroupIdOrigin::from_wire(&raw.id_origin).ok_or_else(|| {
        Failure::HomeCorrupt(format!("invalid stored id_origin: {}", raw.id_origin))
    })?;
    let affected_ids: Vec<String> = serde_json::from_str(&raw.affected_ids).map_err(|err| {
        Failure::HomeCorrupt(format!("invalid opening_attempt affected_ids: {err}"))
    })?;
    let evidence_refs: Vec<String> = serde_json::from_str(&raw.evidence_refs).map_err(|err| {
        Failure::HomeCorrupt(format!("invalid opening_attempt evidence_refs: {err}"))
    })?;
    Ok(OpeningAttemptRecord {
        attempt,
        group_id,
        id_origin,
        format_version,
        title: raw.title,
        reason: raw.reason,
        affected_ids,
        evidence_refs,
        opened_at: raw.opened_at,
        opened_by: raw.opened_by,
    })
}

fn load_history_for(
    conn: &Connection,
    id: &GroupId,
    after_revision: Option<u64>,
    limit: Option<usize>,
) -> Result<Vec<GroupChange>, Error> {
    let after = match after_revision {
        Some(rev) => group::revision_to_sql(rev)?,
        None => 0,
    };
    let raw_rows: Vec<group::RawHistoryRow> = match limit {
        Some(limit) => {
            let limit_sql = i64::try_from(limit).unwrap_or(i64::MAX);
            let query = format!(
                "SELECT {} FROM group_history
                 WHERE group_id = ?1 AND revision > ?2
                 ORDER BY revision ASC LIMIT ?3",
                group::HISTORY_COLUMNS
            );
            let mut stmt = conn.prepare(&query).map_err(error::sql)?;
            let mapped = stmt
                .query_map(
                    params![id.as_str(), after, limit_sql],
                    group::decode_raw_history,
                )
                .map_err(error::sql)?;
            mapped.collect::<Result<Vec<_>, _>>().map_err(error::sql)?
        }
        None => {
            let query = format!(
                "SELECT {} FROM group_history
                 WHERE group_id = ?1 AND revision > ?2
                 ORDER BY revision ASC",
                group::HISTORY_COLUMNS
            );
            let mut stmt = conn.prepare(&query).map_err(error::sql)?;
            let mapped = stmt
                .query_map(params![id.as_str(), after], group::decode_raw_history)
                .map_err(error::sql)?;
            mapped.collect::<Result<Vec<_>, _>>().map_err(error::sql)?
        }
    };
    let mut rows = Vec::with_capacity(raw_rows.len());
    for raw in raw_rows {
        rows.push(group::validate_raw_history(raw)?);
    }
    Ok(rows)
}

fn load_mode_checkpoint(
    conn: &Connection,
    group: &GroupId,
    unit: &str,
) -> Result<Option<String>, Error> {
    conn.query_row(
        "SELECT checkpoint FROM group_mode WHERE group_id=?1 AND unit_id=?2
         ORDER BY revision DESC LIMIT 1",
        params![group.as_str(), unit],
        |row| row.get(0),
    )
    .optional()
    .map_err(error::sql)
}

fn next_receipt(conn: &Connection, group_id: &GroupId) -> Result<i64, Error> {
    conn.query_row(
        "INSERT INTO group_sequence (group_id, last_receipt) VALUES (?1, 1)
         ON CONFLICT(group_id) DO UPDATE SET last_receipt = group_sequence.last_receipt + 1
         RETURNING last_receipt",
        [group_id.as_str()],
        |row| row.get(0),
    )
    .map_err(error::sql)
}

fn peek_next_receipt(conn: &Connection, group_id: &GroupId) -> Result<i64, Error> {
    let last: i64 = conn
        .query_row(
            "SELECT last_receipt FROM group_sequence WHERE group_id = ?1",
            [group_id.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(error::sql)?
        .unwrap_or(0);
    last.checked_add(1)
        .ok_or_else(|| Failure::HomeCorrupt("receipt sequence overflow".to_owned()).into())
}

fn next_grant_id(conn: &Connection, group_id: &GroupId) -> Result<i64, Error> {
    conn.query_row(
        "INSERT INTO group_sequence (group_id, last_grant_id) VALUES (?1, 1)
         ON CONFLICT(group_id) DO UPDATE SET last_grant_id = group_sequence.last_grant_id + 1
         RETURNING last_grant_id",
        [group_id.as_str()],
        |row| row.get(0),
    )
    .map_err(error::sql)
}

fn next_rule_seq(conn: &Connection, group_id: &GroupId) -> Result<i64, Error> {
    conn.query_row(
        "INSERT INTO group_sequence (group_id, last_rule_seq) VALUES (?1, 1)
         ON CONFLICT(group_id) DO UPDATE SET last_rule_seq = group_sequence.last_rule_seq + 1
         RETURNING last_rule_seq",
        [group_id.as_str()],
        |row| row.get(0),
    )
    .map_err(error::sql)
}

fn next_audit_seq(conn: &Connection, group_id: &GroupId) -> Result<i64, Error> {
    conn.query_row(
        "INSERT INTO group_sequence (group_id, last_audit_seq) VALUES (?1, 1)
         ON CONFLICT(group_id) DO UPDATE SET last_audit_seq = group_sequence.last_audit_seq + 1
         RETURNING last_audit_seq",
        [group_id.as_str()],
        |row| row.get(0),
    )
    .map_err(error::sql)
}

fn next_watch_participant_id(conn: &Connection, group_id: &GroupId) -> Result<i64, Error> {
    conn.query_row(
        "INSERT INTO group_sequence (group_id, last_watch_participant_id) VALUES (?1, 1)
         ON CONFLICT(group_id) DO UPDATE
            SET last_watch_participant_id = group_sequence.last_watch_participant_id + 1
         RETURNING last_watch_participant_id",
        [group_id.as_str()],
        |row| row.get(0),
    )
    .map_err(error::sql)
}
