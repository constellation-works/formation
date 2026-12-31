//! Read-only group and historical shift inspection.
//!
//! Reads versioned groups from the per-home `formation.sqlite3` index without scanning
//! `<home>/groups/` for membership, and reads legacy rooms through the read-only compatibility
//! reader without migrating or writing events.

use cw_base::{Error, Kind};
use formation_store::contract::{ADMIRAL, GroupLifecycle, GroupRecord, rfc3339};
use formation_store::{HomeSnapshot, HomeStore, RosterSeat};
use serde::Serialize;
use std::collections::BTreeSet;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::app::roster::lifecycle::{self, GroupSource, GroupStatus, SeatCounts, Unreadable};
use crate::app::roster::snapshot::{
    CompatEntry, GroupView, ambiguous, load_selected, scan_compat_rooms,
};
use crate::composition;
use crate::runtime::{Ctx, held};

/// Summary row for `group list`.
#[derive(Serialize)]
pub struct GroupSummary {
    /// Group identifier or legacy room name.
    pub id: String,
    /// Storage origin adapted on read.
    pub source: GroupSource,
    /// Format version (`1` for legacy rooms, `2` for versioned groups).
    pub format_version: u32,
    /// Origin of a versioned group ID (`scribe` or `local`), absent for legacy rooms.
    pub id_origin: Option<String>,
    /// Committed revision for a versioned group, absent for legacy rooms.
    pub revision: Option<u64>,
    /// Lifecycle status.
    pub status: GroupStatus,
    /// Optional group scope title.
    pub title: Option<String>,
    /// Opening timestamp, if recorded.
    pub opened_at: Option<String>,
    /// Actor recorded as opening the group, if known.
    pub opened_by: Option<String>,
    /// Closure timestamp, if closed.
    pub closed_at: Option<String>,
    /// Actor or seat recorded as closing the group or room, if known.
    pub closed_by: Option<String>,
    /// Close outcome (`verified` or `incomplete`) for versioned groups.
    pub close_kind: Option<String>,
    /// Planned, held and joined seat counts.
    pub seats: SeatCounts,
    /// Sorted unique workspace names from the applied roster.
    pub workspaces: Vec<String>,
    /// Latest presence timestamp of any joined seat.
    pub last_seen: Option<String>,
    /// Reading a group never grants authority (always `false`).
    pub grants_authority: bool,
    /// Reading a group never grants routes (always `false`).
    pub grants_routes: bool,
}

/// Result of listing groups across `formation.sqlite3` and legacy rooms.
pub struct GroupListing {
    /// Groups matching the optional filter, newest first.
    pub groups: Vec<GroupSummary>,
    /// Legacy rooms that could not be read.
    pub unreadable: Vec<Unreadable>,
    /// Requested status filter, if any.
    pub filter: Option<GroupStatus>,
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("group `{0}` has an invalid opening timestamp")]
    InvalidOpenTime(String, #[source] time::error::Parse),
}

impl From<Failure> for Error {
    fn from(error: Failure) -> Self {
        match &error {
            Failure::InvalidOpenTime(..) => Self::new(Kind::Io, "invalid_open_time", error),
        }
    }
}

/// List groups from the per-home `formation.sqlite3` index and legacy rooms.
pub(super) fn list(ctx: &Ctx<'_>, filter: Option<GroupStatus>) -> Result<GroupListing, Error> {
    let now = (ctx.clock)().unix_timestamp();
    let store = composition::open_existing_home_store(ctx.env)?;
    let home = store.as_ref().map(HomeStore::read_compat).transpose()?;
    let home_records = match &home {
        Some(snapshot) => snapshot.groups().list()?,
        None => Vec::new(),
    };
    let home_by_id: BTreeSet<&str> = home_records
        .iter()
        .map(|record| record.id.as_str())
        .collect();

    let (compat, mut unreadable) = scan_compat_rooms(ctx.env)?;
    if let Some(entry) = compat
        .iter()
        .find(|entry| home_by_id.contains(entry.name.as_str()))
    {
        return Err(ambiguous(&entry.name));
    }

    let mut entries = Vec::new();
    let mut add = |summary: (Option<OffsetDateTime>, GroupSummary)| {
        if filter.is_none_or(|status| summary.1.status == status) {
            entries.push(summary);
        }
    };
    if let Some(snapshot) = &home {
        for record in &home_records {
            add(summarize_home_group(snapshot, record, now)?);
        }
    }
    for entry in compat {
        match summarize_compat(&entry, now) {
            Ok(summary) => add(summary),
            // A room can open and still hold a row no summary can read.
            Err(error) => unreadable.push(Unreadable {
                room: entry.name,
                error,
            }),
        }
    }

    entries.sort_unstable_by(|(left_at, left), (right_at, right)| {
        right_at.cmp(left_at).then_with(|| left.id.cmp(&right.id))
    });
    Ok(GroupListing {
        groups: entries.into_iter().map(|(_, group)| group).collect(),
        unreadable,
        filter,
    })
}

/// Show one group (or legacy room) by target resolution without joining or writing events.
pub(super) fn show(ctx: &Ctx<'_>) -> Result<GroupView, Error> {
    let now = (ctx.clock)().unix_timestamp();
    Ok(load_selected(ctx, now)?.view)
}

fn summarize_home_group(
    home: &HomeSnapshot,
    record: &GroupRecord,
    now: i64,
) -> Result<(Option<OffsetDateTime>, GroupSummary), Error> {
    let snapshot = home.group(&record.id)?;
    let roster = snapshot.roster().seats()?;
    let application = snapshot.roster().application()?;
    let mailboxes = snapshot.seats().mailboxes()?;
    let seat_states = snapshot.seats().list()?;
    let retired: BTreeSet<String> = seat_states
        .into_iter()
        .filter(|state| state.retired_at.is_some())
        .map(|state| state.name)
        .collect();
    let presence: Vec<(String, i64)> = mailboxes
        .into_iter()
        .filter(|mailbox| mailbox.name != ADMIRAL)
        .map(|mailbox| (mailbox.name, mailbox.seen))
        .collect();
    let closed = matches!(record.lifecycle, GroupLifecycle::Closed(_));
    let status = GroupStatus::from_lifecycle(&record.lifecycle);
    let (closed_at, closed_by, close_kind) = match &record.lifecycle {
        GroupLifecycle::Closed(closure) => (
            rfc3339(closure.at),
            closure.by.clone(),
            Some(closure.kind.as_str().to_owned()),
        ),
        GroupLifecycle::Active | GroupLifecycle::Suspended(_) => (None, None, None),
    };
    let opened = OffsetDateTime::from_unix_timestamp(record.opened_at).ok();
    let planned = (application.is_some() || !roster.is_empty()).then_some(roster.len());
    let held_count = if closed {
        0
    } else {
        presence
            .iter()
            .filter(|(name, seen)| {
                !retired.contains(name)
                    && held(*seen, now)
                    && roster.binary_search_by(|seat| seat.name.cmp(name)).is_ok()
            })
            .count()
    };
    let last_seen = snapshot.seats().last_seen()?.and_then(rfc3339);
    let workspaces: BTreeSet<String> = roster
        .iter()
        .flat_map(RosterSeat::assigned_workspaces)
        .collect();
    Ok((
        opened,
        GroupSummary {
            id: record.id.as_str().to_owned(),
            source: GroupSource::HomeGroup,
            format_version: record.format_version,
            id_origin: Some(record.id_origin.as_str().to_owned()),
            revision: Some(record.revision),
            status,
            title: record.title.clone(),
            opened_at: rfc3339(record.opened_at),
            opened_by: record.opened_by.clone(),
            closed_at,
            closed_by,
            close_kind,
            seats: SeatCounts {
                held: held_count,
                planned,
                joined: presence.len(),
            },
            workspaces: workspaces.into_iter().collect(),
            last_seen,
            grants_authority: false,
            grants_routes: false,
        },
    ))
}

fn summarize_compat(
    entry: &CompatEntry,
    now: i64,
) -> Result<(Option<OffsetDateTime>, GroupSummary), Error> {
    let roster = entry.snapshot.roster().seats()?;
    let application = entry.snapshot.roster().application()?;
    let mut presence = entry.snapshot.seats().presence()?;
    presence.retain(|(name, _)| name != ADMIRAL);
    let planned = (application.is_some() || !roster.is_empty()).then_some(roster.len());
    let last_seen = presence
        .iter()
        .map(|(_, seen)| *seen)
        .max()
        .filter(|seen| *seen > 0)
        .and_then(rfc3339);
    let workspaces: BTreeSet<String> = roster
        .iter()
        .flat_map(RosterSeat::assigned_workspaces)
        .collect();

    let opened_stamp = match application {
        Some((at, _)) => rfc3339(at),
        None => entry.snapshot.first_join()?,
    };
    let opened = opened_stamp
        .as_deref()
        .map(|stamp| OffsetDateTime::parse(stamp, &Rfc3339))
        .transpose()
        .map_err(|error| Failure::InvalidOpenTime(entry.name.clone(), error))?;
    let (closed_at, closed_by) = lifecycle::closure_fields(entry.closed.clone());
    let is_closed = entry.closed.is_some();
    let status = if is_closed {
        GroupStatus::Closed
    } else {
        GroupStatus::Active
    };

    let held_count = if is_closed {
        0
    } else {
        presence
            .iter()
            .filter(|(name, seen)| {
                held(*seen, now) && roster.binary_search_by(|seat| seat.name.cmp(name)).is_ok()
            })
            .count()
    };

    Ok((
        opened,
        GroupSummary {
            id: entry.name.clone(),
            source: GroupSource::LegacyRoom,
            format_version: formation_store::contract::LEGACY_ROOM_FORMAT_VERSION,
            id_origin: None,
            revision: None,
            status,
            title: None,
            opened_at: opened.and_then(|at| rfc3339(at.unix_timestamp())),
            opened_by: None,
            closed_at,
            closed_by,
            close_kind: None,
            seats: SeatCounts {
                held: held_count,
                planned,
                joined: presence.len(),
            },
            workspaces: workspaces.into_iter().collect(),
            last_seen,
            grants_authority: false,
            grants_routes: false,
        },
    ))
}
