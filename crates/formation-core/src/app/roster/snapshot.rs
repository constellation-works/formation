//! Selected-group and legacy-room read-only snapshot loading.
//!
//! Shared below `unit` and `group` so deployed-unit views and group views load the same
//! read-only projection without importing one another.

use cw_base::{Error, Kind};
use formation_store::contract::roster::Workspace;
use formation_store::contract::{
    ADMIRAL, GroupLifecycle, GroupRecord, GroupSeatState, GroupUnitPrivateRecord, GroupUnitRecord,
    Mailbox, rfc3339,
};
use formation_store::{GroupId, HomeSnapshot, HomeStore, RosterSeat, Snapshot, Store};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

use super::Failure as RosterFailure;
use super::lifecycle::{self, GroupSource, GroupStatus, Unreadable};
use crate::composition::{self, ReadTarget};
use crate::runtime::Ctx;
use crate::runtime::presence::{SeatStatus, mailbox_statuses};

/// One applied roster seat retaining its original stored role and identifier.
#[derive(Serialize)]
pub struct GroupViewSeat {
    /// Seat identifier.
    pub name: String,
    /// Original stored role/rank label without rewriting legacy labels.
    pub role: String,
    /// Primary workspace, if assigned.
    pub workspace: Option<String>,
    /// Ordered, deduplicated workspaces assigned to the seat.
    pub workspaces: Vec<String>,
    /// Reporting parent seat, if any.
    pub reports_to: Option<String>,
    /// Recorded model string, if any.
    pub model: Option<String>,
    /// Recorded effort string, if any.
    pub effort: Option<String>,
    /// Assignment record, if any.
    pub record: Option<String>,
    /// Monotonic occupant generation for home groups, absent for legacy rooms.
    pub generation: Option<u64>,
    /// Retirement timestamp for home groups, if retired.
    pub retired_at: Option<String>,
    /// Joined mailbox/presence state, if joined.
    pub live: Option<SeatStatus>,
}

/// Joined seat absent from the applied roster.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GroupUnlistedSeat {
    /// Seat identifier.
    pub name: String,
    /// Monotonic occupant generation for home groups, absent for legacy rooms.
    pub generation: Option<u64>,
    /// Retirement timestamp for home groups, if retired.
    pub retired_at: Option<String>,
    /// Undelivered messages in this seat's inbox.
    pub undelivered: i64,
    /// Unacknowledged messages in this seat's inbox.
    pub unacknowledged: i64,
    /// Whether the seat's last presence is within the held window (always `false` when closed).
    pub held: Option<bool>,
    /// Last presence timestamp, if seen.
    pub seen: Option<String>,
}

/// Read-only view of one versioned group or legacy room.
#[derive(Serialize)]
pub struct GroupView {
    /// Group identifier or legacy room name.
    pub id: String,
    /// Storage origin adapted on read.
    pub source: GroupSource,
    /// Format version (`1` for legacy rooms, `2` for versioned groups).
    pub format_version: u32,
    /// Origin of a versioned group ID, absent for legacy rooms.
    pub id_origin: Option<String>,
    /// Committed revision for a versioned group, absent for legacy rooms.
    pub revision: Option<u64>,
    /// Opening attempt key for a versioned group, absent for legacy rooms.
    pub opening_attempt: Option<String>,
    /// Optional group scope title.
    pub title: Option<String>,
    /// Lifecycle status.
    pub status: GroupStatus,
    /// Opening timestamp, if recorded.
    pub opened_at: Option<String>,
    /// Actor recorded as opening the group, if known.
    pub opened_by: Option<String>,
    /// Suspension timestamp, if suspended.
    pub suspended_at: Option<String>,
    /// Actor recorded as suspending the group, if suspended.
    pub suspended_by: Option<String>,
    /// Recorded suspension reason, if suspended.
    pub suspended_reason: Option<String>,
    /// Closure timestamp, if closed.
    pub closed_at: Option<String>,
    /// Actor or seat recorded as closing the group or room, if closed.
    pub closed_by: Option<String>,
    /// Close outcome (`verified` or `incomplete`) for versioned groups.
    pub close_kind: Option<String>,
    /// Close reason for versioned groups, if recorded.
    pub close_reason: Option<String>,
    /// Named successors for an incomplete close.
    pub close_successors: Vec<String>,
    /// Roster application timestamp, if recorded.
    pub applied_at: Option<String>,
    /// Seat that applied the roster, if recorded.
    pub applied_by: Option<String>,
    /// Whether a roster exists for this group or room.
    pub roster_applied: bool,
    /// Reading a group never grants authority (always `false`).
    pub grants_authority: bool,
    /// Reading a group never grants routes (always `false`).
    pub grants_routes: bool,
    /// Applied roster seats in name order.
    pub seats: Vec<GroupViewSeat>,
    /// Joined seats absent from the roster (excluding `admiral`).
    pub not_on_roster: Vec<GroupUnlistedSeat>,
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("{0}")]
    AmbiguousGroupId(String),
}

impl From<Failure> for Error {
    fn from(error: Failure) -> Self {
        match &error {
            Failure::AmbiguousGroupId(_) => Self::new(Kind::Refused, "ambiguous_group_id", error),
        }
    }
}

pub(in crate::app) struct CompatEntry {
    pub(in crate::app) name: String,
    pub(in crate::app) snapshot: Snapshot,
    pub(in crate::app) closed: Option<(i64, String)>,
}

pub(in crate::app) struct LoadedGroup {
    pub(in crate::app) view: GroupView,
    pub(in crate::app) workspaces: BTreeMap<String, Workspace>,
    pub(in crate::app) persisted_units: Vec<GroupUnitRecord>,
    pub(in crate::app) persisted_privates: Vec<GroupUnitPrivateRecord>,
}

pub(in crate::app) fn load_selected(ctx: &Ctx<'_>, now: i64) -> Result<LoadedGroup, Error> {
    match composition::resolve_read_target(ctx.env)? {
        ReadTarget::Path(path) => load_path_group(&path, now),
        ReadTarget::Named(name) => load_named_group(ctx.env, &name, now),
        ReadTarget::SoleActive => load_sole_active_group(ctx.env, now),
    }
}

pub(in crate::app) fn scan_compat_rooms(
    env: &crate::Env,
) -> Result<(Vec<CompatEntry>, Vec<Unreadable>), Error> {
    let mut entries = Vec::new();
    let mut unreadable = Vec::new();
    for candidate in composition::discover_rooms(env)? {
        let name = candidate.name;
        let opened = candidate.store.and_then(|store| {
            let snapshot = store.read_compat()?;
            let closed = snapshot.closure()?;
            Ok((snapshot, closed))
        });
        match opened {
            Ok((snapshot, closed)) => entries.push(CompatEntry {
                name,
                snapshot,
                closed,
            }),
            Err(error) => unreadable.push(Unreadable { room: name, error }),
        }
    }
    Ok((entries, unreadable))
}

fn load_path_group(path: &Path, now: i64) -> Result<LoadedGroup, Error> {
    let store = Store::open(path)?;
    let snapshot = store.read_compat()?;
    let closed = snapshot.closure()?;
    load_legacy_snapshot(&snapshot, path.to_string_lossy().into_owned(), closed, now)
}

fn load_named_group(env: &crate::Env, target: &str, now: i64) -> Result<LoadedGroup, Error> {
    let store = composition::open_existing_home_store(env)?;
    let home = store.as_ref().map(HomeStore::read_compat).transpose()?;
    let home_record = match &home {
        Some(snapshot) => {
            let group_id = GroupId::try_new(target.to_owned()).ok();
            match group_id {
                Some(id) => snapshot.groups().get(&id)?,
                None => None,
            }
        }
        None => None,
    };

    let (compat, unreadable) = scan_compat_rooms(env)?;
    let room = compat.into_iter().find(|entry| entry.name == target);
    if let (Some(snapshot), Some(record)) = (&home, home_record) {
        if room.is_some() {
            return Err(ambiguous(target));
        }
        return load_home_snapshot(snapshot, &record, now);
    }
    if let Some(entry) = room {
        return load_legacy_snapshot(&entry.snapshot, entry.name, entry.closed, now);
    }
    if let Some(bad) = unreadable.into_iter().find(|entry| entry.room == target) {
        return Err(bad.error);
    }
    Err(RosterFailure::GroupNotFound(target.to_owned()).into())
}

pub(in crate::app) fn ambiguous(name: &str) -> Error {
    Failure::AmbiguousGroupId(format!(
        "ambiguous group identity `{name}`: legacy room `rooms/{name}` conflicts with group in \
         formation.sqlite3"
    ))
    .into()
}

/// The unnamed default, chosen as `status` chooses it. Legacy rooms are not read.
fn load_sole_active_group(env: &crate::Env, now: i64) -> Result<LoadedGroup, Error> {
    let store = composition::open_existing_home_store(env)?;
    let id = composition::sole_active_group(store.as_ref())?;
    if let Some(store) = store {
        let snapshot = store.read_compat()?;
        if let Some(record) = snapshot.groups().get(&id)? {
            return load_home_snapshot(&snapshot, &record, now);
        }
    }
    Err(RosterFailure::GroupNotFound(id.to_string()).into())
}

fn load_home_snapshot(
    home: &HomeSnapshot,
    record: &GroupRecord,
    now: i64,
) -> Result<LoadedGroup, Error> {
    let snapshot = home.group(&record.id)?;
    let roster = snapshot.roster().seats()?;
    let stamp = snapshot.roster().application()?;
    let workspaces = snapshot.roster().workspaces()?;
    let persisted_units = snapshot.units()?;
    let persisted_privates = snapshot.unit_privates(None)?;
    let mailboxes = snapshot.seats().mailboxes()?;
    let seat_states = snapshot.seats().list()?;
    let state_by_name: BTreeMap<String, GroupSeatState> = seat_states
        .into_iter()
        .map(|state| (state.name.clone(), state))
        .collect();
    let status = GroupStatus::from_lifecycle(&record.lifecycle);
    let (seats, not_on_roster) =
        build_group_seats(roster, mailboxes, Some(&state_by_name), status, now);
    let roster_applied = !seats.is_empty() || stamp.is_some();
    let (applied_at, applied_by) = match stamp {
        Some((at, by)) => (rfc3339(at), by),
        None => (None, None),
    };
    let (suspended_at, suspended_by, suspended_reason) = match &record.lifecycle {
        GroupLifecycle::Suspended(suspension) => (
            rfc3339(suspension.at),
            suspension.by.clone(),
            suspension.reason.clone(),
        ),
        GroupLifecycle::Active | GroupLifecycle::Closed(_) => (None, None, None),
    };
    let (closed_at, closed_by, close_kind, close_reason, close_successors) = match &record.lifecycle
    {
        GroupLifecycle::Closed(closure) => (
            rfc3339(closure.at),
            closure.by.clone(),
            Some(closure.kind.as_str().to_owned()),
            closure.reason.clone(),
            closure.successors.clone(),
        ),
        GroupLifecycle::Active | GroupLifecycle::Suspended(_) => {
            (None, None, None, None, Vec::new())
        }
    };
    Ok(LoadedGroup {
        view: GroupView {
            id: record.id.as_str().to_owned(),
            source: GroupSource::HomeGroup,
            format_version: record.format_version,
            id_origin: Some(record.id_origin.as_str().to_owned()),
            revision: Some(record.revision),
            opening_attempt: Some(record.opening_attempt.as_str().to_owned()),
            title: record.title.clone(),
            status,
            opened_at: rfc3339(record.opened_at),
            opened_by: record.opened_by.clone(),
            suspended_at,
            suspended_by,
            suspended_reason,
            closed_at,
            closed_by,
            close_kind,
            close_reason,
            close_successors,
            applied_at,
            applied_by,
            roster_applied,
            grants_authority: false,
            grants_routes: false,
            seats,
            not_on_roster,
        },
        workspaces,
        persisted_units,
        persisted_privates,
    })
}

fn load_legacy_snapshot(
    snapshot: &Snapshot,
    id: String,
    closed: Option<(i64, String)>,
    now: i64,
) -> Result<LoadedGroup, Error> {
    let roster = snapshot.roster().seats()?;
    let stamp = snapshot.roster().application()?;
    let workspaces = snapshot.roster().workspaces()?;
    let mailboxes = snapshot.seats().mailboxes()?;
    let status = if closed.is_some() {
        GroupStatus::Closed
    } else {
        GroupStatus::Active
    };
    let (seats, not_on_roster) = build_group_seats(roster, mailboxes, None, status, now);
    let roster_applied = !seats.is_empty() || stamp.is_some();
    let opened_at = match stamp {
        Some((at, _)) => rfc3339(at),
        None => snapshot.first_join()?,
    };
    let (applied_at, applied_by) = match stamp {
        Some((at, by)) => (rfc3339(at), by),
        None => (None, None),
    };
    let (closed_at, closed_by) = lifecycle::closure_fields(closed);
    Ok(LoadedGroup {
        view: GroupView {
            id,
            source: GroupSource::LegacyRoom,
            format_version: formation_store::contract::LEGACY_ROOM_FORMAT_VERSION,
            id_origin: None,
            revision: None,
            opening_attempt: None,
            title: None,
            status,
            opened_at,
            opened_by: None,
            suspended_at: None,
            suspended_by: None,
            suspended_reason: None,
            closed_at,
            closed_by,
            close_kind: None,
            close_reason: None,
            close_successors: Vec::new(),
            applied_at,
            applied_by,
            roster_applied,
            grants_authority: false,
            grants_routes: false,
            seats,
            not_on_roster,
        },
        workspaces,
        persisted_units: Vec::new(),
        persisted_privates: Vec::new(),
    })
}

/// Live mailbox statuses for a roster view: excludes `admiral` and marks every seat unheld once
/// the group or room is closed.
pub(super) fn live_seats(
    mailboxes: Vec<Mailbox>,
    status: GroupStatus,
    now: i64,
) -> Vec<SeatStatus> {
    let mut live = mailbox_statuses(mailboxes, now);
    live.retain(|seat| seat.name != ADMIRAL);
    match status {
        GroupStatus::Active | GroupStatus::Suspended => {}
        GroupStatus::Closed => {
            for seat in &mut live {
                seat.held = Some(false);
            }
        }
    }
    live
}

/// Remove and return the live mailbox status for `name`, preserving the order of remaining seats.
pub(super) fn take_live_seat(live: &mut Vec<SeatStatus>, name: &str) -> Option<SeatStatus> {
    live.iter()
        .position(|item| item.name == name)
        .map(|index| live.remove(index))
}

fn build_group_seats(
    roster: Vec<RosterSeat>,
    mailboxes: Vec<Mailbox>,
    seat_states: Option<&BTreeMap<String, GroupSeatState>>,
    status: GroupStatus,
    now: i64,
) -> (Vec<GroupViewSeat>, Vec<GroupUnlistedSeat>) {
    let mut live = live_seats(mailboxes, status, now);

    let seats = roster
        .into_iter()
        .map(|seat| {
            let workspaces = seat.assigned_workspaces();
            let state = seat_states.and_then(|map| map.get(&seat.name));
            let generation = state.map(|seat_state| seat_state.generation);
            let retired_at = state
                .and_then(|seat_state| seat_state.retired_at)
                .and_then(rfc3339);
            let mut matched = take_live_seat(&mut live, &seat.name);
            if state.is_some_and(|seat_state| seat_state.retired_at.is_some())
                && let Some(status) = matched.as_mut()
            {
                status.held = Some(false);
            }
            GroupViewSeat {
                name: seat.name,
                role: seat.role,
                workspace: seat.workspace,
                workspaces,
                reports_to: seat.reports_to,
                model: seat.model,
                effort: seat.effort,
                record: seat.record,
                generation,
                retired_at,
                live: matched,
            }
        })
        .collect();

    let not_on_roster = live
        .into_iter()
        .map(|seat| {
            let state = seat_states.and_then(|map| map.get(&seat.name));
            let retired = state.is_some_and(|seat_state| seat_state.retired_at.is_some());
            GroupUnlistedSeat {
                name: seat.name,
                generation: state.map(|seat_state| seat_state.generation),
                retired_at: state
                    .and_then(|seat_state| seat_state.retired_at)
                    .and_then(rfc3339),
                undelivered: seat.undelivered,
                unacknowledged: seat.unacknowledged,
                held: if retired { Some(false) } else { seat.held },
                seen: seat.seen,
            }
        })
        .collect();

    (seats, not_on_roster)
}
