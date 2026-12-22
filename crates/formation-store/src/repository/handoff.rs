//! Store scoped draft revisions and freeze their current contents at group close.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeSet;

use crate::contract::handoff::{
    ArchivedAssignment, ArchivedHandoffGap, HANDOFF_FORMAT_VERSION, HandoffArchive, HandoffAuthor,
    HandoffDraft, HandoffTarget, OpeningPredecessor, WriteHandoff,
};
use crate::contract::roster::{Rank, UnitKind};
use crate::contract::{
    ArtifactStatus, ArtifactVisibility, GroupCloseKind, GroupId, GroupLifecycle, bounded_identifier,
};
use crate::error::{self, Failure};
use crate::repository::{GroupSnapshot, artifact, group};

pub(super) fn drafts(conn: &Connection, group: &GroupId) -> Result<Vec<HandoffDraft>, Error> {
    let mut query = conn
        .prepare(
            "SELECT draft FROM group_handoff_draft AS head
              WHERE group_id = ?1 AND revision = (
                    SELECT MAX(revision) FROM group_handoff_draft AS history
                     WHERE history.group_id = head.group_id AND history.unit_id = head.unit_id
              ) ORDER BY unit_id = '', unit_id",
        )
        .map_err(error::sql)?;
    let rows = query
        .query_map([group.as_str()], |row| row.get::<_, String>(0))
        .map_err(error::sql)?;
    rows.map(|row| decode(&row.map_err(error::sql)?)).collect()
}

pub(super) fn history(
    conn: &Connection,
    group: &GroupId,
    target: &HandoffTarget,
) -> Result<Vec<HandoffDraft>, Error> {
    let mut query = conn
        .prepare(
            "SELECT draft FROM group_handoff_draft
              WHERE group_id = ?1 AND unit_id = ?2 ORDER BY revision",
        )
        .map_err(error::sql)?;
    let rows = query
        .query_map(params![group.as_str(), unit_key(target)?], |row| {
            row.get::<_, String>(0)
        })
        .map_err(error::sql)?;
    rows.map(|row| decode(&row.map_err(error::sql)?)).collect()
}

pub(super) fn archive(conn: &Connection, group: &GroupId) -> Result<Option<HandoffArchive>, Error> {
    conn.query_row(
        "SELECT archive FROM group_handoff_archive WHERE group_id = ?1",
        [group.as_str()],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(error::sql)?
    .map(|value| decode(&value))
    .transpose()
}

pub(super) fn predecessor(
    conn: &Connection,
    group: &GroupId,
) -> Result<Option<OpeningPredecessor>, Error> {
    let row: Option<(String, Option<i64>)> = conn
        .query_row(
            "SELECT source_group_id, source_revision FROM group_predecessor WHERE group_id = ?1",
            [group.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(error::sql)?;
    row.map(|(id, revision)| {
        Ok(OpeningPredecessor {
            group: GroupId::try_new(id)
                .map_err(|_| Failure::GroupCorrupt("invalid predecessor identity".to_owned()))?,
            revision: revision
                .map(u64::try_from)
                .transpose()
                .map_err(|_| Failure::GroupCorrupt("invalid predecessor revision".to_owned()))?,
        })
    })
    .transpose()
}

pub(super) fn pin_predecessor(
    conn: &Connection,
    group: &GroupId,
    source: &OpeningPredecessor,
) -> Result<(), Error> {
    if source.group == *group {
        return Err(Failure::InvalidHandoff("a group cannot succeed itself").into());
    }
    conn.execute(
        "INSERT INTO group_predecessor(group_id, source_group_id, source_revision) VALUES (?1, ?2, ?3)",
        params![
            group.as_str(),
            source.group.as_str(),
            source.revision.map(group::revision_to_sql).transpose()?,
        ],
    ).map_err(error::sql)?;
    Ok(())
}

pub(super) fn append(
    conn: &Connection,
    snapshot: &GroupSnapshot<'_>,
    input: &WriteHandoff<'_>,
) -> Result<HandoffDraft, Error> {
    let group = snapshot.group_id();
    group::check_expected_revision(input.expected_group_revision, snapshot.record().revision)?;
    let unit = unit_key(input.target)?;
    let current = latest_revision(conn, group, unit)?;
    if input.expected_revision != current {
        return Err(Failure::StaleHandoffRevision {
            expected: input.expected_revision,
            actual: current,
        }
        .into());
    }
    if input.body.as_str().trim().is_empty() {
        return Err(Failure::InvalidHandoff("a report body is required").into());
    }
    let author = author(snapshot, input)?;
    verify_review(conn, group, input)?;
    for citation in input.evidence {
        let saved = artifact::load_artifact(conn, &citation.group, &citation.artifact)?;
        if !saved.is_some_and(|record| {
            record.status == ArtifactStatus::Ready
                && (&citation.group == group || record.visibility == ArtifactVisibility::Handoff)
        }) {
            return Err(
                Failure::InvalidHandoff("evidence must name a saved source artifact").into(),
            );
        }
    }
    let draft = HandoffDraft {
        group: group.clone(),
        target: input.target.clone(),
        revision: group::checked_next_revision(current)?,
        group_revision: snapshot.record().revision,
        roster_revision: snapshot.plan()?.map(|record| record.revision),
        duty_digest: snapshot.pinned_duty()?.map(|record| record.digest),
        author,
        at: input.at,
        body: input.body.as_str().to_owned(),
        evidence: input.evidence.to_vec(),
        reviewed: input.reviewed.to_vec(),
    };
    let encoded = serde_json::to_string(&draft).map_err(error::group_encode)?;
    conn.execute(
        "INSERT INTO group_handoff_draft(group_id, unit_id, revision, draft)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            group.as_str(),
            unit,
            group::revision_to_sql(draft.revision)?,
            encoded
        ],
    )
    .map_err(error::sql)?;
    Ok(draft)
}

pub(super) fn freeze(
    conn: &Connection,
    snapshot: &GroupSnapshot<'_>,
    gaps: &[ArchivedHandoffGap],
) -> Result<(), Error> {
    let record = snapshot.record();
    let GroupLifecycle::Closed(closure) = &record.lifecycle else {
        return Err(Failure::GroupState("handoff snapshot requires closure").into());
    };
    let drafts = drafts(conn, &record.id)?;
    if drafts.is_empty() && closure.kind == GroupCloseKind::Verified {
        return Ok(());
    }
    let roster = snapshot
        .roster()
        .seats()?
        .into_iter()
        .map(|seat| {
            let workspaces = seat.assigned_workspaces();
            ArchivedAssignment {
                seat: seat.name,
                role: seat.role,
                reports_to: seat.reports_to,
                workspaces,
                model: seat.model,
                effort: seat.effort,
            }
        })
        .collect();
    let archive = HandoffArchive {
        format_version: HANDOFF_FORMAT_VERSION,
        group: record.id.clone(),
        revision: record.revision,
        closure: closure.clone(),
        gaps: gaps.to_vec(),
        drafts,
        roster,
        units: snapshot.units()?,
        occupants: snapshot.seats().all_history()?,
    };
    let encoded = serde_json::to_string(&archive).map_err(error::group_encode)?;
    conn.execute(
        "INSERT INTO group_handoff_archive(group_id, archive) VALUES (?1, ?2)",
        params![record.id.as_str(), encoded],
    )
    .map_err(error::sql)?;
    Ok(())
}

fn author(snapshot: &GroupSnapshot<'_>, input: &WriteHandoff<'_>) -> Result<HandoffAuthor, Error> {
    let seats = snapshot.seats();
    let name = seats
        .by_session(input.session)?
        .ok_or(Failure::InvalidHandoff(
            "author session is not bound to this group",
        ))?;
    let occupant = seats
        .get(&name)?
        .ok_or(Failure::InvalidHandoff("author seat is unavailable"))?;
    if occupant.retired_at.is_some() || occupant.generation != input.generation {
        return Err(Failure::InvalidHandoff("author assignment is stale").into());
    }
    let assigned = snapshot
        .roster()
        .seats()?
        .into_iter()
        .find(|seat| seat.name == name)
        .ok_or(Failure::InvalidHandoff("author has no applied assignment"))?;
    let authorized = match input.target {
        HandoffTarget::Summary => assigned.role == Rank::Colonel.as_str(),
        HandoffTarget::Platoon { unit } => snapshot.unit(unit)?.is_some_and(|platoon| {
            platoon.kind == UnitKind::Platoon
                && platoon.retired_at.is_none()
                && platoon.commander_seat.as_deref() == Some(&name)
        }),
    };
    if !authorized {
        return Err(Failure::InvalidHandoff("author does not hold this command assignment").into());
    }
    Ok(HandoffAuthor {
        seat: name,
        generation: occupant.generation,
        session: input.session.clone(),
        role: assigned.role,
    })
}

fn verify_review(
    conn: &Connection,
    group: &GroupId,
    input: &WriteHandoff<'_>,
) -> Result<(), Error> {
    if !matches!(input.target, HandoffTarget::Summary) && !input.reviewed.is_empty() {
        return Err(Failure::InvalidHandoff("only a summary can record reviewed reports").into());
    }
    let mut seen = BTreeSet::new();
    for entry in input.reviewed {
        if !bounded_identifier(&entry.unit)
            || !seen.insert(&entry.unit)
            || entry.revision == 0
            || entry.revision != latest_revision(conn, group, &entry.unit)?
        {
            return Err(
                Failure::InvalidHandoff("reviewed platoon report is missing or stale").into(),
            );
        }
    }
    Ok(())
}

fn latest_revision(conn: &Connection, group: &GroupId, unit: &str) -> Result<u64, Error> {
    let stored: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(revision), 0) FROM group_handoff_draft
          WHERE group_id = ?1 AND unit_id = ?2",
            params![group.as_str(), unit],
            |row| row.get(0),
        )
        .map_err(error::sql)?;
    u64::try_from(stored)
        .map_err(|_| Failure::GroupCorrupt("invalid handoff revision".to_owned()).into())
}

fn unit_key(target: &HandoffTarget) -> Result<&str, Error> {
    match target {
        HandoffTarget::Platoon { unit } if bounded_identifier(unit) => Ok(unit),
        HandoffTarget::Platoon { .. } => Err(Failure::InvalidHandoff("invalid platoon ID").into()),
        HandoffTarget::Summary => Ok(""),
    }
}

fn decode<T: serde::de::DeserializeOwned>(encoded: &str) -> Result<T, Error> {
    serde_json::from_str(encoded)
        .map_err(|_| Failure::GroupCorrupt("invalid handoff record".to_owned()).into())
}
