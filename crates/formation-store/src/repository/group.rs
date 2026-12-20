//! Versioned group records, optimistic revision transitions and transaction history.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, Row, params};
use std::path::Path;
use std::time::Duration;

use crate::contract::{
    CloseGroup, GROUP_FORMAT_VERSION, GroupChange, GroupChangeKind, GroupCloseKind, GroupClosure,
    GroupId, GroupIdOrigin, GroupIdentityRequest, GroupLifecycle, GroupLifecycleState, GroupRecord,
    GroupSuspension, GroupTransition, GroupUpdate, OpenGroup, OpenGroupOutcome, OpeningAttempt,
    StoreFormat,
};
use crate::error;
use crate::error::Failure;
use crate::repository::room;

pub(super) const RECORD_COLUMNS: &str = "group_id, id_origin, format_version, revision,
    opening_attempt, lifecycle, title, opened_at, opened_by, updated_at, updated_by, suspended_at,
    suspended_by, suspended_reason, closed_at, closed_by, close_kind, close_reason,
    close_successors";

pub(super) const HISTORY_COLUMNS: &str =
    "revision, group_id, kind, at, actor, reason, affected_ids, evidence_refs";

const OPEN_LOCK_WAIT: Duration = Duration::from_secs(15);

const MAX_ATTEMPT_POINTER_BYTES: u64 = 512;

/// Versioned group records and compatibility view visible in a snapshot.
pub struct GroupRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) schema_version: u32,
    pub(crate) has_group: bool,
    pub(crate) has_room_close: bool,
}

impl GroupRead<'_> {
    /// Read the versioned group record if this store holds one.
    ///
    /// Legacy rooms return `Ok(None)` without migrating. Stores recording an unsupported group
    /// format version return an incompatible error.
    pub fn record(&self) -> Result<Option<GroupRecord>, Error> {
        if !self.has_group {
            return Ok(None);
        }
        load_record(self.conn)
    }

    /// Classify this store as either a legacy room or a supported versioned group.
    pub fn store_format(&self) -> Result<StoreFormat, Error> {
        if let Some(record) = self.record()? {
            return Ok(StoreFormat::VersionedGroup(Box::new(record)));
        }
        let closed = if self.has_room_close {
            room::closure(self.conn)?
        } else {
            None
        };
        Ok(StoreFormat::LegacyRoom {
            schema_version: self.schema_version,
            closed,
        })
    }

    /// Read all committed group transaction history entries in ascending revision order.
    pub fn history(&self) -> Result<Vec<GroupChange>, Error> {
        if !self.has_group {
            return Ok(Vec::new());
        }
        verify_supported_format(self.conn)?;
        load_history(self.conn, None, None)
    }

    /// Read committed group history strictly after `after_revision`, bounded by `limit`.
    pub fn history_page(
        &self,
        after_revision: Option<u64>,
        limit: usize,
    ) -> Result<Vec<GroupChange>, Error> {
        if !self.has_group {
            return Ok(Vec::new());
        }
        verify_supported_format(self.conn)?;
        if limit == 0 {
            return Ok(Vec::new());
        }
        load_history(self.conn, after_revision, Some(limit))
    }

    pub(crate) fn has_legacy_state(&self) -> Result<bool, Error> {
        room::has_legacy_state_at(self.conn, self.schema_version)
    }
}

/// Versioned group mutations inside one atomic write transaction.
pub struct GroupMut<'a> {
    pub(crate) conn: &'a Connection,
}

impl GroupMut<'_> {
    /// Read the current versioned group record inside this write transaction.
    pub fn get(&self) -> Result<Option<GroupRecord>, Error> {
        load_record(self.conn)
    }

    /// Read all committed group history entries inside this write transaction.
    pub fn history(&self) -> Result<Vec<GroupChange>, Error> {
        verify_supported_format(self.conn)?;
        load_history(self.conn, None, None)
    }

    /// Read paged group history strictly after `after_revision`, bounded by `limit`.
    pub fn history_page(
        &self,
        after_revision: Option<u64>,
        limit: usize,
    ) -> Result<Vec<GroupChange>, Error> {
        verify_supported_format(self.conn)?;
        if limit == 0 {
            return Ok(Vec::new());
        }
        load_history(self.conn, after_revision, Some(limit))
    }

    /// Open a new versioned group or idempotently resume a matching opening attempt.
    ///
    /// Refuses unsupported format versions, legacy rooms with existing state and conflicting
    /// identities or opening attempts without altering the last committed snapshot.
    pub fn open(&self, request: &OpenGroup<'_>) -> Result<OpenGroupOutcome, Error> {
        validate_requested_format(request.format_version)?;
        if let Some(existing) = load_record(self.conn)? {
            return resume_existing(existing, request);
        }
        if room::has_legacy_state(self.conn)? {
            return Err(Failure::LegacyRoomConversionRefused.into());
        }
        let (id, id_origin) = match request.identity {
            GroupIdentityRequest::Scribe(id) => (id.clone(), GroupIdOrigin::Scribe),
            GroupIdentityRequest::Local(Some(id)) => (id.clone(), GroupIdOrigin::Local),
            GroupIdentityRequest::Local(None) => {
                (allocate_local_id_on(self.conn)?, GroupIdOrigin::Local)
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
        self.conn
            .execute(
                "INSERT INTO group_record(
                    singleton, group_id, id_origin, format_version, revision, opening_attempt,
                    lifecycle, title, opened_at, opened_by, updated_at, updated_by,
                    close_successors
                 ) VALUES (1, ?1, ?2, ?3, 1, ?4, 'active', ?5, ?6, ?7, ?8, ?9, '[]')",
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
        append_history(
            self.conn,
            &NewHistoryRow {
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

    /// Commit a metadata or staffing transaction against `expected_revision`.
    pub fn update(&self, change: &GroupUpdate<'_>) -> Result<GroupRecord, Error> {
        if !matches!(
            change.kind,
            GroupChangeKind::Update | GroupChangeKind::Apply
        ) {
            return Err(Failure::InvalidGroupInput(
                "group update requires the update or apply change kind",
            )
            .into());
        }
        let existing = require_record(self.conn)?;
        check_expected_revision(change.expected_revision, existing.revision)?;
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
        let next_revision = checked_next_revision(existing.revision)?;
        let title = match change.title {
            Some(replacement) => replacement.map(str::to_owned),
            None => existing.title.clone(),
        };
        let changed = self
            .conn
            .execute(
                "UPDATE group_record
                 SET revision = ?1, title = ?2, updated_at = ?3, updated_by = ?4
                 WHERE singleton = 1 AND revision = ?5",
                params![
                    revision_to_sql(next_revision)?,
                    title,
                    change.at,
                    change.actor,
                    revision_to_sql(existing.revision)?,
                ],
            )
            .map_err(error::sql)?;
        ensure_updated(changed, change.expected_revision, existing.revision)?;
        append_history(
            self.conn,
            &NewHistoryRow {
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

    /// Suspend an active group against `expected_revision`.
    pub fn suspend(&self, change: &GroupTransition<'_>) -> Result<GroupRecord, Error> {
        let existing = require_record(self.conn)?;
        check_expected_revision(change.expected_revision, existing.revision)?;
        match existing.lifecycle {
            GroupLifecycle::Active => {}
            GroupLifecycle::Suspended(_) => {
                return Err(Failure::GroupState("group is already suspended").into());
            }
            GroupLifecycle::Closed(_) => {
                return Err(Failure::GroupState("group is closed").into());
            }
        }
        let next_revision = checked_next_revision(existing.revision)?;
        let reason = non_empty_owned(change.reason);
        let changed = self
            .conn
            .execute(
                "UPDATE group_record
                 SET revision = ?1, lifecycle = 'suspended', updated_at = ?2, updated_by = ?3,
                     suspended_at = ?2, suspended_by = ?3, suspended_reason = ?4
                 WHERE singleton = 1 AND revision = ?5",
                params![
                    revision_to_sql(next_revision)?,
                    change.at,
                    change.actor,
                    reason,
                    revision_to_sql(existing.revision)?,
                ],
            )
            .map_err(error::sql)?;
        ensure_updated(changed, change.expected_revision, existing.revision)?;
        append_history(
            self.conn,
            &NewHistoryRow {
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

    /// Resume a suspended group against `expected_revision`.
    pub fn resume(&self, change: &GroupTransition<'_>) -> Result<GroupRecord, Error> {
        let existing = require_record(self.conn)?;
        check_expected_revision(change.expected_revision, existing.revision)?;
        match existing.lifecycle {
            GroupLifecycle::Suspended(_) => {}
            GroupLifecycle::Active => {
                return Err(Failure::GroupState("group is not suspended").into());
            }
            GroupLifecycle::Closed(_) => {
                return Err(Failure::GroupState("group is closed").into());
            }
        }
        let next_revision = checked_next_revision(existing.revision)?;
        let changed = self
            .conn
            .execute(
                "UPDATE group_record
                 SET revision = ?1, lifecycle = 'active', updated_at = ?2, updated_by = ?3,
                     suspended_at = NULL, suspended_by = NULL, suspended_reason = NULL
                 WHERE singleton = 1 AND revision = ?4",
                params![
                    revision_to_sql(next_revision)?,
                    change.at,
                    change.actor,
                    revision_to_sql(existing.revision)?,
                ],
            )
            .map_err(error::sql)?;
        ensure_updated(changed, change.expected_revision, existing.revision)?;
        append_history(
            self.conn,
            &NewHistoryRow {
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

    /// Record final group closure against `expected_revision`.
    pub fn close(&self, change: &CloseGroup<'_>) -> Result<GroupRecord, Error> {
        validate_close_successors(change.kind, change.successors)?;
        let existing = require_record(self.conn)?;
        check_expected_revision(change.expected_revision, existing.revision)?;
        match existing.lifecycle {
            GroupLifecycle::Active | GroupLifecycle::Suspended(_) => {}
            GroupLifecycle::Closed(_) => {
                return Err(Failure::GroupState("group is already closed").into());
            }
        }
        let next_revision = checked_next_revision(existing.revision)?;
        let reason = non_empty_owned(change.reason);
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
                 WHERE singleton = 1 AND revision = ?7",
                params![
                    revision_to_sql(next_revision)?,
                    change.at,
                    change.actor,
                    change.kind.as_str(),
                    reason,
                    successors_json,
                    revision_to_sql(existing.revision)?,
                ],
            )
            .map_err(error::sql)?;
        ensure_updated(changed, change.expected_revision, existing.revision)?;
        append_history(
            self.conn,
            &NewHistoryRow {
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
        Ok(GroupRecord {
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
        })
    }
}

pub(super) struct NewHistoryRow<'a> {
    pub(super) revision: u64,
    pub(super) group_id: &'a GroupId,
    pub(super) kind: GroupChangeKind,
    pub(super) at: i64,
    pub(super) actor: Option<&'a str>,
    pub(super) reason: &'a str,
    pub(super) affected_ids: &'a [String],
    pub(super) evidence_refs: &'a [String],
}

pub(super) struct RawRecord {
    group_id: String,
    id_origin: String,
    format_version: i64,
    revision: i64,
    opening_attempt: String,
    lifecycle: String,
    title: Option<String>,
    opened_at: i64,
    opened_by: Option<String>,
    updated_at: i64,
    updated_by: Option<String>,
    suspended_at: Option<i64>,
    suspended_by: Option<String>,
    suspended_reason: Option<String>,
    closed_at: Option<i64>,
    closed_by: Option<String>,
    close_kind: Option<String>,
    close_reason: Option<String>,
    close_successors: String,
}

pub(super) struct RawHistoryRow {
    revision: i64,
    group_id: String,
    kind: String,
    at: i64,
    actor: Option<String>,
    reason: String,
    affected_ids: String,
    evidence_refs: String,
}

/// Refuse writes against a store whose group format version is not supported by this build.
pub(crate) fn verify_supported_format(conn: &Connection) -> Result<(), Error> {
    let existing: Option<i64> = conn
        .query_row(
            "SELECT format_version FROM group_record WHERE singleton = 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(error::sql)?;
    let Some(raw) = existing else {
        return Ok(());
    };
    let found = decode_format_version(raw)?;
    validate_requested_format(found)
}

/// Validate that a requested group format version is supported by this build.
pub(crate) fn validate_requested_format(format_version: u32) -> Result<(), Error> {
    if format_version != GROUP_FORMAT_VERSION {
        return Err(Failure::UnsupportedGroupFormat {
            found: format_version,
            supported: GROUP_FORMAT_VERSION,
        }
        .into());
    }
    Ok(())
}

/// Allocate a cryptographically random local group identifier (`local-<32-hex>`).
pub(crate) fn allocate_local_id() -> Result<GroupId, Error> {
    let conn = Connection::open_in_memory().map_err(error::sql)?;
    allocate_local_id_on(&conn)
}

/// Acquire the advisory lock serializing directory-level group opens.
pub(crate) fn lock_open_dir(attempts_dir: &Path) -> Result<cw_fs::Lock, Error> {
    if !cw_fs::inspect_dir(attempts_dir).map_err(Failure::from)? {
        cw_fs::create_private_dir(attempts_dir).map_err(Failure::from)?;
        let _ = cw_fs::inspect_dir(attempts_dir).map_err(Failure::from)?;
    }
    let lock_path = attempts_dir.join("group-open.lock");
    cw_fs::Lock::acquire(&lock_path, "group open", OPEN_LOCK_WAIT)
        .map_err(|err| Failure::from(err).into())
}

/// Read the group identifier previously recorded for `attempt`, if any.
pub(crate) fn read_attempt_pointer(
    attempts_dir: &Path,
    attempt: &OpeningAttempt,
) -> Result<Option<GroupId>, Error> {
    let path = attempts_dir.join(attempt.as_str());
    if !cw_fs::inspect_file(&path).map_err(Failure::from)? {
        return Ok(None);
    }
    let payload =
        cw_fs::read(&path, cw_fs::Cap::bytes(MAX_ATTEMPT_POINTER_BYTES)).map_err(Failure::from)?;
    let raw = std::str::from_utf8(&payload)
        .map_err(|_| Failure::GroupCorrupt(format!("non-utf8 attempt pointer {}", path.display())))?
        .trim();
    let id = GroupId::try_new(raw).map_err(|_| {
        Failure::GroupCorrupt(format!(
            "invalid group id in attempt pointer {}",
            path.display()
        ))
    })?;
    Ok(Some(id))
}

/// Durably record the group identifier bound to `attempt`.
pub(crate) fn write_attempt_pointer(
    attempts_dir: &Path,
    attempt: &OpeningAttempt,
    id: &GroupId,
) -> Result<(), Error> {
    let path = attempts_dir.join(attempt.as_str());
    cw_fs::write_atomic(&path, format!("{}\n", id.as_str()).as_bytes())
        .map_err(|err| Failure::from(err).into())
}

pub(super) fn allocate_local_id_on(conn: &Connection) -> Result<GroupId, Error> {
    let suffix: String = conn
        .query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))
        .map_err(error::sql)?;
    GroupId::try_new(format!("local-{suffix}")).map_err(|_| {
        Failure::GroupCorrupt(format!("generated invalid local group id: local-{suffix}")).into()
    })
}

fn resume_existing(
    existing: GroupRecord,
    request: &OpenGroup<'_>,
) -> Result<OpenGroupOutcome, Error> {
    if existing.opening_attempt != *request.opening_attempt {
        return Err(Failure::GroupIdentityConflict(
            "store already belongs to a different opening attempt",
        )
        .into());
    }
    let matches_identity = match request.identity {
        GroupIdentityRequest::Scribe(id) => {
            existing.id_origin == GroupIdOrigin::Scribe && existing.id == *id
        }
        GroupIdentityRequest::Local(Some(id)) => {
            existing.id_origin == GroupIdOrigin::Local && existing.id == *id
        }
        GroupIdentityRequest::Local(None) => existing.id_origin == GroupIdOrigin::Local,
    };
    if !matches_identity {
        return Err(Failure::GroupIdentityConflict(
            "opening attempt is already bound to a different group identity",
        )
        .into());
    }
    Ok(OpenGroupOutcome::Resumed(existing))
}

fn require_record(conn: &Connection) -> Result<GroupRecord, Error> {
    load_record(conn)?.ok_or_else(|| Failure::GroupNotFound.into())
}

fn load_record(conn: &Connection) -> Result<Option<GroupRecord>, Error> {
    let query = format!("SELECT {RECORD_COLUMNS} FROM group_record WHERE singleton = 1");
    let raw = conn
        .query_row(&query, [], decode_raw_record)
        .optional()
        .map_err(error::sql)?;
    let Some(raw) = raw else {
        return Ok(None);
    };
    Ok(Some(validate_raw_record(raw)?))
}

pub(super) fn decode_raw_record(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<RawRecord> {
    Ok(RawRecord {
        group_id: row.get(0)?,
        id_origin: row.get(1)?,
        format_version: row.get(2)?,
        revision: row.get(3)?,
        opening_attempt: row.get(4)?,
        lifecycle: row.get(5)?,
        title: row.get(6)?,
        opened_at: row.get(7)?,
        opened_by: row.get(8)?,
        updated_at: row.get(9)?,
        updated_by: row.get(10)?,
        suspended_at: row.get(11)?,
        suspended_by: row.get(12)?,
        suspended_reason: row.get(13)?,
        closed_at: row.get(14)?,
        closed_by: row.get(15)?,
        close_kind: row.get(16)?,
        close_reason: row.get(17)?,
        close_successors: row.get(18)?,
    })
}

pub(super) fn validate_raw_record(raw: RawRecord) -> Result<GroupRecord, Error> {
    let format_version = decode_format_version(raw.format_version)?;
    validate_requested_format(format_version)?;
    let id = GroupId::try_new(raw.group_id)
        .map_err(|_| Failure::GroupCorrupt("invalid stored group_id".to_owned()))?;
    let id_origin = GroupIdOrigin::from_wire(&raw.id_origin).ok_or_else(|| {
        Failure::GroupCorrupt(format!("invalid stored id_origin: {}", raw.id_origin))
    })?;
    let revision = decode_revision(raw.revision)?;
    let opening_attempt = OpeningAttempt::try_new(raw.opening_attempt)
        .map_err(|_| Failure::GroupCorrupt("invalid stored opening_attempt".to_owned()))?;
    let state = GroupLifecycleState::from_wire(&raw.lifecycle).ok_or_else(|| {
        Failure::GroupCorrupt(format!("invalid stored lifecycle: {}", raw.lifecycle))
    })?;
    let lifecycle = match state {
        GroupLifecycleState::Active => GroupLifecycle::Active,
        GroupLifecycleState::Suspended => {
            let at = raw
                .suspended_at
                .ok_or_else(|| Failure::GroupCorrupt("suspended group missing timestamp".into()))?;
            GroupLifecycle::Suspended(GroupSuspension {
                at,
                by: raw.suspended_by,
                reason: raw.suspended_reason,
            })
        }
        GroupLifecycleState::Closed => {
            let at = raw
                .closed_at
                .ok_or_else(|| Failure::GroupCorrupt("closed group missing timestamp".into()))?;
            let kind_wire = raw
                .close_kind
                .ok_or_else(|| Failure::GroupCorrupt("closed group missing close_kind".into()))?;
            let kind = GroupCloseKind::from_wire(&kind_wire).ok_or_else(|| {
                Failure::GroupCorrupt(format!("invalid stored close_kind: {kind_wire}"))
            })?;
            let successors: Vec<String> = serde_json::from_str(&raw.close_successors)
                .map_err(|err| Failure::GroupCorrupt(format!("invalid close_successors: {err}")))?;
            GroupLifecycle::Closed(GroupClosure {
                at,
                by: raw.closed_by,
                kind,
                reason: raw.close_reason,
                successors,
            })
        }
    };
    Ok(GroupRecord {
        id,
        id_origin,
        format_version,
        revision,
        opening_attempt,
        lifecycle,
        title: raw.title,
        opened_at: raw.opened_at,
        opened_by: raw.opened_by,
        updated_at: raw.updated_at,
        updated_by: raw.updated_by,
    })
}

fn load_history(
    conn: &Connection,
    after_revision: Option<u64>,
    limit: Option<usize>,
) -> Result<Vec<GroupChange>, Error> {
    let mut rows = Vec::new();
    let after = match after_revision {
        Some(rev) => revision_to_sql(rev)?,
        None => 0,
    };
    let raw_rows: Vec<RawHistoryRow> = match limit {
        Some(limit) => {
            let limit_sql = i64::try_from(limit).unwrap_or(i64::MAX);
            let query = format!(
                "SELECT {HISTORY_COLUMNS} FROM group_history
                 WHERE revision > ?1 ORDER BY revision ASC LIMIT ?2"
            );
            let mut stmt = conn.prepare(&query).map_err(error::sql)?;
            let mapped = stmt
                .query_map(params![after, limit_sql], decode_raw_history)
                .map_err(error::sql)?;
            mapped.collect::<Result<Vec<_>, _>>().map_err(error::sql)?
        }
        None => {
            let query = format!(
                "SELECT {HISTORY_COLUMNS} FROM group_history
                 WHERE revision > ?1 ORDER BY revision ASC"
            );
            let mut stmt = conn.prepare(&query).map_err(error::sql)?;
            let mapped = stmt
                .query_map([after], decode_raw_history)
                .map_err(error::sql)?;
            mapped.collect::<Result<Vec<_>, _>>().map_err(error::sql)?
        }
    };
    for raw in raw_rows {
        rows.push(validate_raw_history(raw)?);
    }
    Ok(rows)
}

pub(super) fn decode_raw_history(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<RawHistoryRow> {
    Ok(RawHistoryRow {
        revision: row.get(0)?,
        group_id: row.get(1)?,
        kind: row.get(2)?,
        at: row.get(3)?,
        actor: row.get(4)?,
        reason: row.get(5)?,
        affected_ids: row.get(6)?,
        evidence_refs: row.get(7)?,
    })
}

pub(super) fn validate_raw_history(raw: RawHistoryRow) -> Result<GroupChange, Error> {
    let revision = decode_revision(raw.revision)?;
    let group_id = GroupId::try_new(raw.group_id)
        .map_err(|_| Failure::GroupCorrupt("invalid group_id in group_history".to_owned()))?;
    let kind = GroupChangeKind::from_wire(&raw.kind).ok_or_else(|| {
        Failure::GroupCorrupt(format!("invalid kind in group_history: {}", raw.kind))
    })?;
    let affected_ids: Vec<String> = serde_json::from_str(&raw.affected_ids)
        .map_err(|err| Failure::GroupCorrupt(format!("invalid affected_ids: {err}")))?;
    let evidence_refs: Vec<String> = serde_json::from_str(&raw.evidence_refs)
        .map_err(|err| Failure::GroupCorrupt(format!("invalid evidence_refs: {err}")))?;
    Ok(GroupChange {
        revision,
        group_id,
        kind,
        at: raw.at,
        actor: raw.actor,
        reason: raw.reason,
        affected_ids,
        evidence_refs,
    })
}

pub(super) fn append_history(conn: &Connection, entry: &NewHistoryRow<'_>) -> Result<(), Error> {
    let affected_json = serde_json::to_string(entry.affected_ids).map_err(error::group_encode)?;
    let evidence_json = serde_json::to_string(entry.evidence_refs).map_err(error::group_encode)?;
    conn.execute(
        "INSERT INTO group_history(
            revision, group_id, kind, at, actor, reason, affected_ids, evidence_refs
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            revision_to_sql(entry.revision)?,
            entry.group_id.as_str(),
            entry.kind.as_str(),
            entry.at,
            entry.actor,
            entry.reason,
            affected_json,
            evidence_json,
        ],
    )
    .map_err(error::sql)?;
    Ok(())
}

pub(super) fn decode_format_version(raw: i64) -> Result<u32, Error> {
    u32::try_from(raw).map_err(|_| {
        Failure::GroupCorrupt(format!("group format version out of range: {raw}")).into()
    })
}

fn decode_revision(raw: i64) -> Result<u64, Error> {
    if raw < 1 {
        return Err(Failure::GroupCorrupt(format!("invalid group revision: {raw}")).into());
    }
    u64::try_from(raw)
        .map_err(|_| Failure::GroupCorrupt(format!("invalid group revision: {raw}")).into())
}

pub(super) fn revision_to_sql(revision: u64) -> Result<i64, Error> {
    i64::try_from(revision)
        .map_err(|_| Failure::GroupState("group revision exceeds storage range").into())
}

pub(super) fn checked_next_revision(current: u64) -> Result<u64, Error> {
    let next = current
        .checked_add(1)
        .ok_or_else(|| Failure::GroupState("group revision overflow"))?;
    let _ = revision_to_sql(next)?;
    Ok(next)
}

pub(super) fn check_expected_revision(expected: u64, actual: u64) -> Result<(), Error> {
    if expected != actual {
        return Err(Failure::StaleGroupRevision { expected, actual }.into());
    }
    Ok(())
}

pub(super) fn ensure_updated(changed: usize, expected: u64, actual: u64) -> Result<(), Error> {
    if changed != 1 {
        return Err(Failure::StaleGroupRevision { expected, actual }.into());
    }
    Ok(())
}

pub(super) fn validate_close_successors(
    kind: GroupCloseKind,
    successors: &[String],
) -> Result<(), Error> {
    match kind {
        GroupCloseKind::Verified => {
            if !successors.is_empty() {
                return Err(Failure::InvalidGroupInput(
                    "verified close cannot list incomplete handoff successors",
                )
                .into());
            }
        }
        GroupCloseKind::Incomplete => {
            if successors.is_empty() || successors.iter().any(|name| name.trim().is_empty()) {
                return Err(Failure::InvalidGroupInput(
                    "incomplete close must name at least one non-empty successor",
                )
                .into());
            }
        }
    }
    Ok(())
}

pub(super) fn non_empty_owned(text: &str) -> Option<String> {
    if text.trim().is_empty() {
        None
    } else {
        Some(text.to_owned())
    }
}
