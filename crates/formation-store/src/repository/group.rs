//! Versioned group records, optimistic revision transitions and transaction history.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, Row, params};

use crate::contract::{
    GROUP_FORMAT_VERSION, GroupChange, GroupChangeKind, GroupCloseKind, GroupClosure, GroupId,
    GroupIdOrigin, GroupLifecycle, GroupLifecycleState, GroupRecord, GroupSuspension,
    OpeningAttempt,
};
use crate::error;
use crate::error::Failure;

pub(super) const RECORD_COLUMNS: &str = "group_id, id_origin, format_version, revision,
    opening_attempt, lifecycle, title, opened_at, opened_by, updated_at, updated_by, suspended_at,
    suspended_by, suspended_reason, closed_at, closed_by, close_kind, close_reason,
    close_successors";

pub(super) const HISTORY_COLUMNS: &str =
    "revision, group_id, kind, at, actor, reason, affected_ids, evidence_refs";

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

pub(super) fn allocate_local_id_on(conn: &Connection) -> Result<GroupId, Error> {
    let suffix: String = conn
        .query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))
        .map_err(error::sql)?;
    GroupId::try_new(format!("local-{suffix}")).map_err(|_| {
        Failure::GroupCorrupt(format!("generated invalid local group id: local-{suffix}")).into()
    })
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
