//! Read-only group, historical shift and deployed-unit inspection.
//!
//! Reads versioned groups from the per-home `formation.sqlite3` index without scanning
//! `<home>/groups/` for membership, and reads unimported legacy rooms and interim singleton
//! groups through the read-only compatibility reader without migrating or writing events.

use cw_base::{Error, Kind};
use formation_store::contract::roster::Workspace;
use formation_store::contract::{
    ADMIRAL, GroupLifecycle, GroupRecord, GroupSeatState, GroupUnitPrivateRecord, GroupUnitRecord,
    Mailbox, PrivateStatus, StoreFormat, rfc3339,
};
use formation_store::{GroupId, HomeSnapshot, HomeStore, RosterSeat, Snapshot, Store};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::unit::{UnitPickupRecord, UnitPrivateSummary, private_summary};
use super::{SeatCounts, Unreadable, catalog, lifecycle};
use crate::app::mail::SeatStatus;
use crate::composition::{self, ReadTarget};
use crate::runtime::{Ctx, held};

/// Storage origin of a group read without conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupSource {
    /// Versioned group stored in the shared per-home `formation.sqlite3` database.
    HomeGroup,
    /// Unimported interim singleton group stored in `rooms/<name>/inbox.sqlite3`.
    SingletonGroup,
    /// Pre-group legacy room stored in `rooms/<name>/inbox.sqlite3` (implicit format 1).
    LegacyRoom,
}

impl GroupSource {
    /// Stable wire token for this group origin.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HomeGroup => "home_group",
            Self::SingletonGroup => "singleton_group",
            Self::LegacyRoom => "legacy_room",
        }
    }

    /// Short human label for table display.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::HomeGroup => "home",
            Self::SingletonGroup => "singleton",
            Self::LegacyRoom => "legacy",
        }
    }
}

/// Lifecycle state visible across both versioned groups and legacy rooms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupStatus {
    /// Open and active.
    Active,
    /// Suspended: new assignments blocked while existing claims remain preserved.
    Suspended,
    /// Closed and archived.
    Closed,
}

impl GroupStatus {
    pub(super) fn from_lifecycle(lifecycle: &GroupLifecycle) -> Self {
        match lifecycle {
            GroupLifecycle::Active => Self::Active,
            GroupLifecycle::Suspended(_) => Self::Suspended,
            GroupLifecycle::Closed(_) => Self::Closed,
        }
    }

    /// Stable wire token for this lifecycle state.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Suspended => "suspended",
            Self::Closed => "closed",
        }
    }
}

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

/// Result of listing groups across `formation.sqlite3` and unimported compat rooms.
pub struct GroupListing {
    /// Groups matching the optional filter, newest first.
    pub groups: Vec<GroupSummary>,
    /// Legacy or singleton rooms, and imported archives, that could not be read.
    pub unreadable: Vec<Unreadable>,
    /// Requested status filter, if any.
    pub filter: Option<GroupStatus>,
}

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

/// Read-only view of one versioned group, interim singleton group or legacy room.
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

/// One seat assigned to a deployed unit instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnitMember {
    /// Seat identifier.
    pub name: String,
    /// Original stored role/rank label.
    pub role: String,
    /// Reporting parent seat, if any.
    pub reports_to: Option<String>,
    /// Monotonic occupant generation for home groups.
    pub generation: Option<u64>,
    /// Retirement timestamp for home groups, if retired.
    pub retired_at: Option<String>,
    /// Whether the seat's last presence is within the held window.
    pub held: Option<bool>,
    /// Last presence timestamp, if seen.
    pub seen: Option<String>,
}

/// One deployed unit instance derived read-only from a group's roster workspaces.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeployedUnit {
    /// Deployed unit instance identifier.
    pub id: String,
    /// Owning group identifier or legacy room name.
    pub group: String,
    /// Storage origin of the owning group.
    pub source: GroupSource,
    /// Lifecycle status of the owning group.
    pub status: GroupStatus,
    /// How this view was derived (never invents persisted unit records).
    pub derived_from: &'static str,
    /// Unique top-level seat within this unit, if one exists.
    pub commander: Option<String>,
    /// Original stored role label of `commander`, if a unique commander exists.
    pub commander_role: Option<String>,
    /// Reporting parent of `commander`, if any.
    pub parent: Option<String>,
    /// Repository name recorded in roster workspace metadata, if any.
    pub repo: Option<String>,
    /// Host-qualified workspace selector recorded in roster metadata, if any.
    pub selector: Option<String>,
    /// Integration branch recorded in roster metadata, if any.
    pub base: Option<String>,
    /// Persisted unit kind (`battalion`, `company`, `platoon`, `squad`), if recorded.
    pub kind: Option<String>,
    /// Effective provider family, if recorded.
    pub provider: Option<String>,
    /// Execution mode (`attack` or `defend`) for a platoon, if recorded.
    pub mode: Option<String>,
    /// Whether this unit instance is currently active (`false` once retired).
    pub active: bool,
    /// Retirement timestamp for a retired unit, if any.
    pub retired_at: Option<String>,
    /// Disjoint write scopes recorded for a squad.
    pub scopes: Vec<String>,
    /// Worktree identifier recorded for a squad, if any.
    pub worktree: Option<String>,
    /// Recorded creation or reinforcement reason, if any.
    pub reason: Option<String>,
    /// Recorded exit condition for a squad or temporary help, if any.
    pub exit_condition: Option<String>,
    /// Superior seat through which reinforcement was consolidated, if any.
    pub via: Option<String>,
    /// Whether this squad is temporary exceptional help.
    pub temporary: bool,
    /// Number of members in this unit (for a squad, sergeant plus active privates).
    pub member_count: usize,
    /// Seats assigned to this unit instance in name order.
    pub members: Vec<UnitMember>,
    /// Temporary private helpers under a squad's sergeant (zero Formation seats).
    pub privates: Vec<UnitPrivateSummary>,
    /// Confirmed retirement pickup details, if retired.
    pub pickup: Option<UnitPickupRecord>,
    /// Reading a unit never grants authority (always `false`).
    pub grants_authority: bool,
    /// Reading a unit never grants routes (always `false`).
    pub grants_routes: bool,
}

/// Result of `unit list --deployed` for one selected group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeployedUnitListing {
    /// Selected group identifier or legacy room name.
    pub group: String,
    /// Storage origin of the selected group.
    pub source: GroupSource,
    /// Lifecycle status of the selected group.
    pub status: GroupStatus,
    /// Reading deployed units never grants authority (always `false`).
    pub grants_authority: bool,
    /// Reading deployed units never grants routes (always `false`).
    pub grants_routes: bool,
    /// Deployed unit instances sorted by ID.
    pub units: Vec<DeployedUnit>,
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("group `{0}` not found")]
    GroupNotFound(String),
    #[error("{0}")]
    AmbiguousGroupId(String),
    #[error("group required: {0}")]
    ActiveGroupRequired(String),
    #[error("group `{0}` has an invalid opening timestamp")]
    InvalidOpenTime(String, #[source] time::error::Parse),
}

impl From<Failure> for Error {
    fn from(error: Failure) -> Self {
        let (kind, code) = match &error {
            Failure::GroupNotFound(_) => (Kind::NotFound, "group_not_found"),
            Failure::AmbiguousGroupId(_) => (Kind::Refused, "ambiguous_group_id"),
            Failure::ActiveGroupRequired(_) => (Kind::Refused, "room_required"),
            Failure::InvalidOpenTime(..) => (Kind::Io, "invalid_open_time"),
        };
        Self::new(kind, code, error)
    }
}

struct CompatEntry {
    dir_name: String,
    logical_id: String,
    format: StoreFormat,
    snapshot: Snapshot,
}

struct LoadedGroup {
    view: GroupView,
    workspaces: BTreeMap<String, Workspace>,
    persisted_units: Vec<GroupUnitRecord>,
    persisted_privates: Vec<GroupUnitPrivateRecord>,
}

/// List groups from the per-home `formation.sqlite3` index and unimported compat rooms.
pub(super) fn list(ctx: &Ctx<'_>, filter: Option<GroupStatus>) -> Result<GroupListing, Error> {
    let now = (ctx.clock)().unix_timestamp();
    let store = composition::open_existing_home_store(ctx.env)?;
    let home = store.as_ref().map(HomeStore::read_compat).transpose()?;
    let home_records = match &home {
        Some(snapshot) => snapshot.groups().list()?,
        None => Vec::new(),
    };
    let home_by_id: BTreeMap<&str, &GroupRecord> = home_records
        .iter()
        .map(|record| (record.id.as_str(), record))
        .collect();

    let (mut compat, mut unreadable) = scan_compat_rooms(ctx.env)?;
    // `None` marks an import whose archive failed to open or verify.
    let mut imports = BTreeMap::new();
    if let (Some(store), Some(snapshot)) = (&store, &home) {
        for record in &home_records {
            if let Some(manifest) = snapshot.import_manifest(&record.id)? {
                let room = manifest.source.room.clone();
                compat.retain(|entry| entry.dir_name != room);
                let archive = match imported_entry(store, manifest) {
                    Ok(archive) => Some(archive),
                    Err(error) => {
                        unreadable.push(Unreadable { room, error });
                        None
                    }
                };
                imports.insert(record.id.as_str(), archive);
            }
        }
    }
    let (deduped_compat, mut conflicts) = partition_compat(&home_by_id, compat);

    if let Some(conflict) = conflicts.pop() {
        return Err(Failure::AmbiguousGroupId(conflict).into());
    }

    let mut entries = Vec::new();
    if let Some(snapshot) = &home {
        for record in &home_records {
            let summary = match imports.get(record.id.as_str()) {
                Some(Some(archive)) => match summarize_compat(archive, now) {
                    Ok(summary) => summary,
                    // An archive can verify and still hold a row no summary can read.
                    Err(error) => {
                        unreadable.push(Unreadable {
                            room: archive.dir_name.clone(),
                            error,
                        });
                        continue;
                    }
                },
                // The index record alone is not verified history.
                Some(None) => continue,
                None => summarize_home_group(snapshot, record, now)?,
            };
            if filter.is_none_or(|status| summary.1.status == status) {
                entries.push(summary);
            }
        }
    }
    for entry in deduped_compat {
        let summary = summarize_compat(&entry, now)?;
        if filter.is_none_or(|status| summary.1.status == status) {
            entries.push(summary);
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

/// List deployed unit instances derived from persisted unit records or roster workspaces.
pub(super) fn list_deployed_units(ctx: &Ctx<'_>) -> Result<DeployedUnitListing, Error> {
    let now = (ctx.clock)().unix_timestamp();
    let loaded = load_selected(ctx, now)?;
    let units = build_deployed_units(&loaded);
    Ok(DeployedUnitListing {
        group: loaded.view.id,
        source: loaded.view.source,
        status: loaded.view.status,
        grants_authority: false,
        grants_routes: false,
        units,
    })
}

/// Show one deployed unit instance by ID from the selected group.
pub(super) fn show_deployed_unit(ctx: &Ctx<'_>, name: &str) -> Result<DeployedUnit, Error> {
    let now = (ctx.clock)().unix_timestamp();
    let loaded = load_selected(ctx, now)?;
    let units = build_deployed_units(&loaded);
    units
        .into_iter()
        .find(|unit| unit.id == name)
        .ok_or_else(|| {
            Error::new(
                Kind::Usage,
                "unknown_unit",
                std::io::Error::other(format!(
                    "unknown unit {name:?} in group `{}`; expected a unit kind ({}) or a deployed unit id",
                    loaded.view.id,
                    catalog::unit_names_list()
                )),
            )
        })
}

fn load_selected(ctx: &Ctx<'_>, now: i64) -> Result<LoadedGroup, Error> {
    match composition::resolve_read_target(ctx.env)? {
        ReadTarget::Path(path) => load_path_group(&path, now),
        ReadTarget::Named(name) => load_named_group(ctx.env, &name, now),
        ReadTarget::SoleActive => load_sole_active_group(ctx.env, now),
    }
}

fn load_path_group(path: &Path, now: i64) -> Result<LoadedGroup, Error> {
    let store = Store::open(path)?;
    let snapshot = store.read_compat()?;
    let format = snapshot.group().store_format()?;
    let label = path.to_string_lossy().into_owned();
    let (id, source, record) = match format {
        StoreFormat::LegacyRoom { closed, .. } => (label, GroupSource::LegacyRoom, closed),
        StoreFormat::VersionedGroup(record) => {
            return load_singleton_snapshot(&snapshot, *record, now);
        }
    };
    load_legacy_snapshot(&snapshot, id, source, record, now)
}

fn imported_entry(
    store: &HomeStore,
    manifest: formation_store::contract::import::ImportManifest,
) -> Result<CompatEntry, Error> {
    let snapshot = store.imported_room(&manifest)?;
    let format = snapshot.group().store_format()?;
    Ok(CompatEntry {
        dir_name: manifest.source.room,
        logical_id: manifest.source.group.to_string(),
        format,
        snapshot,
    })
}

fn load_imported(entry: CompatEntry, now: i64) -> Result<LoadedGroup, Error> {
    match entry.format {
        StoreFormat::LegacyRoom { closed, .. } => load_legacy_snapshot(
            &entry.snapshot,
            entry.logical_id,
            GroupSource::LegacyRoom,
            closed,
            now,
        ),
        StoreFormat::VersionedGroup(record) => {
            load_singleton_snapshot(&entry.snapshot, *record, now)
        }
    }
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

    if let (Some(store), Some(snapshot)) = (&store, &home) {
        let archive = if let Some(record) = &home_record {
            snapshot.import_manifest(&record.id)?
        } else {
            snapshot.import_manifest_for_room(target)?
        };
        if let Some(manifest) = archive {
            return load_imported(imported_entry(store, manifest)?, now);
        }
    }

    let (compat, unreadable) = scan_compat_rooms(env)?;
    let mut matching_compat = Vec::new();
    let mut dir_collisions = Vec::new();

    for entry in compat {
        let id_match = entry.logical_id == target;
        let dir_match = entry.dir_name == target;
        if !id_match && !dir_match {
            continue;
        }
        if let Some(home_rec) = &home_record {
            match &entry.format {
                StoreFormat::VersionedGroup(rec)
                    if rec.id == home_rec.id
                        && rec.opening_attempt == home_rec.opening_attempt
                        && rec.id_origin == home_rec.id_origin =>
                {
                    // Same migrated group; prefer formation.sqlite3 and show it once.
                    continue;
                }
                StoreFormat::VersionedGroup(_) => {
                    return Err(Failure::AmbiguousGroupId(format!(
                        "ambiguous group identity `{target}`: home database record conflicts \
                         with compat room `{}`",
                        entry.dir_name
                    ))
                    .into());
                }
                StoreFormat::LegacyRoom { .. } => {
                    return Err(Failure::AmbiguousGroupId(format!(
                        "ambiguous group identity `{target}`: legacy room `rooms/{}` \
                         conflicts with group in formation.sqlite3",
                        entry.dir_name
                    ))
                    .into());
                }
            }
        }
        if id_match {
            matching_compat.push(entry);
        } else {
            dir_collisions.push(entry);
        }
    }

    if let (Some(snapshot), Some(record)) = (&home, home_record) {
        return load_home_snapshot(snapshot, &record, now);
    }

    if let Some(bad) = unreadable.into_iter().find(|entry| entry.room == target) {
        return Err(bad.error);
    }

    if matching_compat.len() > 1 {
        let names = matching_compat
            .iter()
            .map(|entry| format!("rooms/{}", entry.dir_name))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(Failure::AmbiguousGroupId(format!(
            "ambiguous group identity `{target}`: matched multiple compat rooms ({names})"
        ))
        .into());
    }
    if !matching_compat.is_empty() && !dir_collisions.is_empty() {
        let others = dir_collisions
            .iter()
            .map(|entry| format!("rooms/{} (id `{}`)", entry.dir_name, entry.logical_id))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(Failure::AmbiguousGroupId(format!(
            "ambiguous group identity `{target}`: matches both id `{target}` and \
             directory name of {others}"
        ))
        .into());
    }
    if let Some(entry) = matching_compat.pop() {
        return match entry.format {
            StoreFormat::LegacyRoom { closed, .. } => load_legacy_snapshot(
                &entry.snapshot,
                entry.logical_id,
                GroupSource::LegacyRoom,
                closed,
                now,
            ),
            StoreFormat::VersionedGroup(record) => {
                load_singleton_snapshot(&entry.snapshot, *record, now)
            }
        };
    }
    if dir_collisions.len() == 1 {
        let entry = dir_collisions.remove(0);
        return match entry.format {
            StoreFormat::LegacyRoom { closed, .. } => load_legacy_snapshot(
                &entry.snapshot,
                entry.logical_id,
                GroupSource::LegacyRoom,
                closed,
                now,
            ),
            StoreFormat::VersionedGroup(record) => {
                load_singleton_snapshot(&entry.snapshot, *record, now)
            }
        };
    }
    if dir_collisions.len() > 1 {
        let names = dir_collisions
            .iter()
            .map(|entry| format!("rooms/{} (id `{}`)", entry.dir_name, entry.logical_id))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(Failure::AmbiguousGroupId(format!(
            "ambiguous group identity `{target}`: {names}"
        ))
        .into());
    }

    Err(Failure::GroupNotFound(target.to_owned()).into())
}

fn load_sole_active_group(env: &crate::Env, now: i64) -> Result<LoadedGroup, Error> {
    let home = composition::open_existing_home_store(env)?
        .map(|store| store.read_compat())
        .transpose()?;
    let home_records = match &home {
        Some(snapshot) => snapshot.groups().list()?,
        None => Vec::new(),
    };
    let home_by_id: BTreeMap<&str, &GroupRecord> = home_records
        .iter()
        .map(|record| (record.id.as_str(), record))
        .collect();
    let (compat, unreadable) = scan_compat_rooms(env)?;
    let (deduped_compat, mut conflicts) = partition_compat(&home_by_id, compat);
    if let Some(conflict) = conflicts.pop() {
        return Err(Failure::AmbiguousGroupId(conflict).into());
    }

    enum ActiveCandidate<'a> {
        Home(&'a GroupRecord),
        Compat(CompatEntry),
    }

    let mut active = Vec::new();
    for record in &home_records {
        if !matches!(record.lifecycle, GroupLifecycle::Closed(_)) {
            active.push((record.id.as_str().to_owned(), ActiveCandidate::Home(record)));
        }
    }
    for entry in deduped_compat {
        let is_active = match &entry.format {
            StoreFormat::LegacyRoom { closed, .. } => closed.is_none(),
            StoreFormat::VersionedGroup(record) => {
                !matches!(record.lifecycle, GroupLifecycle::Closed(_))
            }
        };
        if is_active {
            active.push((entry.logical_id.clone(), ActiveCandidate::Compat(entry)));
        }
    }
    active.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));

    if active.len() == 1 && unreadable.is_empty() {
        return match active.remove(0).1 {
            ActiveCandidate::Home(record) => {
                let snapshot = home.as_ref().ok_or_else(|| {
                    Error::new(
                        Kind::Internal,
                        "missing_context",
                        std::io::Error::other("home snapshot unavailable"),
                    )
                })?;
                load_home_snapshot(snapshot, record, now)
            }
            ActiveCandidate::Compat(entry) => match entry.format {
                StoreFormat::LegacyRoom { closed, .. } => load_legacy_snapshot(
                    &entry.snapshot,
                    entry.logical_id,
                    GroupSource::LegacyRoom,
                    closed,
                    now,
                ),
                StoreFormat::VersionedGroup(record) => {
                    load_singleton_snapshot(&entry.snapshot, *record, now)
                }
            },
        };
    }

    let active_names: Vec<String> = active.into_iter().map(|(name, _)| name).collect();
    let mut bad_names: Vec<String> = unreadable.into_iter().map(|entry| entry.room).collect();
    bad_names.sort_unstable();
    let message = match (
        active_names.is_empty(),
        active_names.len(),
        bad_names.is_empty(),
    ) {
        (true, _, true) => "no group is active".to_owned(),
        (true, _, false) => format!(
            "cannot determine active groups; unreadable groups: {}",
            bad_names.join(", ")
        ),
        (false, 1, false) => format!(
            "cannot confirm there is exactly one active group; active group: {}; \
             unreadable groups: {}",
            active_names[0],
            bad_names.join(", ")
        ),
        (false, _, _) => {
            let mut message = format!(
                "multiple groups are active: {}; pass --group NAME|PATH",
                active_names.join(", ")
            );
            if !bad_names.is_empty() {
                message.push_str(&format!("; unreadable groups: {}", bad_names.join(", ")));
            }
            message
        }
    };
    Err(Failure::ActiveGroupRequired(message).into())
}

fn scan_compat_rooms(env: &crate::Env) -> Result<(Vec<CompatEntry>, Vec<Unreadable>), Error> {
    let mut entries = Vec::new();
    let mut unreadable = Vec::new();
    for candidate in composition::discover_rooms(env)? {
        let dir_name = candidate.name;
        match candidate.store {
            Ok(store) => match store.read_compat() {
                Ok(snapshot) => match snapshot.group().store_format() {
                    Ok(format) => {
                        let logical_id = match &format {
                            StoreFormat::LegacyRoom { .. } => dir_name.clone(),
                            StoreFormat::VersionedGroup(record) => record.id.as_str().to_owned(),
                        };
                        entries.push(CompatEntry {
                            dir_name,
                            logical_id,
                            format,
                            snapshot,
                        });
                    }
                    Err(error) => unreadable.push(Unreadable {
                        room: dir_name,
                        error,
                    }),
                },
                Err(error) => unreadable.push(Unreadable {
                    room: dir_name,
                    error,
                }),
            },
            Err(error) => unreadable.push(Unreadable {
                room: dir_name,
                error,
            }),
        }
    }
    Ok((entries, unreadable))
}

fn partition_compat(
    home_by_id: &BTreeMap<&str, &GroupRecord>,
    compat: Vec<CompatEntry>,
) -> (Vec<CompatEntry>, Vec<String>) {
    let mut deduped = Vec::new();
    let mut conflicts = Vec::new();
    let mut seen_ids: BTreeMap<String, String> = BTreeMap::new();

    for entry in compat {
        if let Some(home_rec) = home_by_id.get(entry.logical_id.as_str()) {
            match &entry.format {
                StoreFormat::VersionedGroup(rec)
                    if rec.id == home_rec.id
                        && rec.opening_attempt == home_rec.opening_attempt
                        && rec.id_origin == home_rec.id_origin =>
                {
                    // Migrated group present in both stores; show formation.sqlite3 copy once.
                    continue;
                }
                StoreFormat::VersionedGroup(_) => {
                    conflicts.push(format!(
                        "ambiguous group identity `{}`: home database record conflicts with \
                         rooms/{}",
                        entry.logical_id, entry.dir_name
                    ));
                    continue;
                }
                StoreFormat::LegacyRoom { .. } => {
                    conflicts.push(format!(
                        "ambiguous group identity `{}`: legacy room `rooms/{}` conflicts with \
                         group in formation.sqlite3",
                        entry.logical_id, entry.dir_name
                    ));
                    continue;
                }
            }
        }
        if entry.dir_name != entry.logical_id && home_by_id.contains_key(entry.dir_name.as_str()) {
            conflicts.push(format!(
                "ambiguous group identity `{}`: compat room `rooms/{}` holds group `{}` \
                 but conflicts with home group `{}`",
                entry.dir_name, entry.dir_name, entry.logical_id, entry.dir_name
            ));
            continue;
        }
        if let Some(previous_dir) = seen_ids.get(&entry.logical_id) {
            conflicts.push(format!(
                "ambiguous group identity `{}`: claimed by both `rooms/{previous_dir}` and \
                 `rooms/{}`",
                entry.logical_id, entry.dir_name
            ));
            continue;
        }
        seen_ids.insert(entry.logical_id.clone(), entry.dir_name.clone());
        deduped.push(entry);
    }
    (deduped, conflicts)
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

    let (
        source,
        format_version,
        id_origin,
        revision,
        status,
        title,
        opened,
        opened_at,
        opened_by,
        closed_at,
        closed_by,
        close_kind,
        is_closed,
    ) = match &entry.format {
        StoreFormat::LegacyRoom {
            schema_version: _,
            closed,
        } => {
            let opened_stamp = match application {
                Some((at, _)) => rfc3339(at),
                None => entry.snapshot.first_join()?,
            };
            let parsed = opened_stamp
                .as_deref()
                .map(|stamp| OffsetDateTime::parse(stamp, &Rfc3339))
                .transpose()
                .map_err(|error| Failure::InvalidOpenTime(entry.logical_id.clone(), error))?;
            let (closed_at, closed_by) = lifecycle::closure_fields(closed.clone());
            let is_closed = closed.is_some();
            (
                GroupSource::LegacyRoom,
                formation_store::contract::LEGACY_ROOM_FORMAT_VERSION,
                None,
                None,
                if is_closed {
                    GroupStatus::Closed
                } else {
                    GroupStatus::Active
                },
                None,
                parsed,
                parsed.and_then(|at| rfc3339(at.unix_timestamp())),
                None,
                closed_at,
                closed_by,
                None,
                is_closed,
            )
        }
        StoreFormat::VersionedGroup(record) => {
            let (closed_at, closed_by, close_kind) = match &record.lifecycle {
                GroupLifecycle::Closed(closure) => (
                    rfc3339(closure.at),
                    closure.by.clone(),
                    Some(closure.kind.as_str().to_owned()),
                ),
                GroupLifecycle::Active | GroupLifecycle::Suspended(_) => (None, None, None),
            };
            let is_closed = matches!(record.lifecycle, GroupLifecycle::Closed(_));
            (
                GroupSource::SingletonGroup,
                record.format_version,
                Some(record.id_origin.as_str().to_owned()),
                Some(record.revision),
                GroupStatus::from_lifecycle(&record.lifecycle),
                record.title.clone(),
                OffsetDateTime::from_unix_timestamp(record.opened_at).ok(),
                rfc3339(record.opened_at),
                record.opened_by.clone(),
                closed_at,
                closed_by,
                close_kind,
                is_closed,
            )
        }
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
            id: entry.logical_id.clone(),
            source,
            format_version,
            id_origin,
            revision,
            status,
            title,
            opened_at,
            opened_by,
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
    let is_closed = status == GroupStatus::Closed;
    let (seats, not_on_roster) =
        build_group_seats(roster, mailboxes, Some(&state_by_name), is_closed, now);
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

fn load_singleton_snapshot(
    snapshot: &Snapshot,
    record: GroupRecord,
    now: i64,
) -> Result<LoadedGroup, Error> {
    let roster = snapshot.roster().seats()?;
    let stamp = snapshot.roster().application()?;
    let workspaces = snapshot.roster().workspaces()?;
    let mailboxes = snapshot.seats().mailboxes()?;
    let status = GroupStatus::from_lifecycle(&record.lifecycle);
    let is_closed = status == GroupStatus::Closed;
    let (seats, not_on_roster) = build_group_seats(roster, mailboxes, None, is_closed, now);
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
            source: GroupSource::SingletonGroup,
            format_version: record.format_version,
            id_origin: Some(record.id_origin.as_str().to_owned()),
            revision: Some(record.revision),
            opening_attempt: Some(record.opening_attempt.as_str().to_owned()),
            title: record.title,
            status,
            opened_at: rfc3339(record.opened_at),
            opened_by: record.opened_by,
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
        persisted_units: Vec::new(),
        persisted_privates: Vec::new(),
    })
}

fn load_legacy_snapshot(
    snapshot: &Snapshot,
    id: String,
    source: GroupSource,
    closed: Option<(i64, String)>,
    now: i64,
) -> Result<LoadedGroup, Error> {
    let roster = snapshot.roster().seats()?;
    let stamp = snapshot.roster().application()?;
    let workspaces = snapshot.roster().workspaces()?;
    let mailboxes = snapshot.seats().mailboxes()?;
    let is_closed = closed.is_some();
    let status = if is_closed {
        GroupStatus::Closed
    } else {
        GroupStatus::Active
    };
    let (seats, not_on_roster) = build_group_seats(roster, mailboxes, None, is_closed, now);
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
            source,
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

fn build_group_seats(
    roster: Vec<RosterSeat>,
    mailboxes: Vec<Mailbox>,
    seat_states: Option<&BTreeMap<String, GroupSeatState>>,
    is_closed: bool,
    now: i64,
) -> (Vec<GroupViewSeat>, Vec<GroupUnlistedSeat>) {
    let mut live = crate::app::mail::who::statuses(mailboxes, now);
    live.retain(|seat| seat.name != ADMIRAL);
    if is_closed {
        for seat in &mut live {
            seat.held = Some(false);
        }
    }

    let seats = roster
        .into_iter()
        .map(|seat| {
            let workspaces = seat.assigned_workspaces();
            let state = seat_states.and_then(|map| map.get(&seat.name));
            let generation = state.map(|seat_state| seat_state.generation);
            let retired_at = state
                .and_then(|seat_state| seat_state.retired_at)
                .and_then(rfc3339);
            let mut matched = live
                .iter()
                .position(|item| item.name == seat.name)
                .map(|index| live.remove(index));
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

fn build_deployed_units(loaded: &LoadedGroup) -> Vec<DeployedUnit> {
    if !loaded.persisted_units.is_empty() {
        return build_persisted_units(
            &loaded.view,
            &loaded.workspaces,
            &loaded.persisted_units,
            &loaded.persisted_privates,
        );
    }
    derive_units(&loaded.view, &loaded.workspaces)
}

fn build_persisted_units(
    view: &GroupView,
    metadata: &BTreeMap<String, Workspace>,
    units: &[GroupUnitRecord],
    privates: &[GroupUnitPrivateRecord],
) -> Vec<DeployedUnit> {
    let seats_by_name: BTreeMap<&str, &GroupViewSeat> = view
        .seats
        .iter()
        .map(|seat| (seat.name.as_str(), seat))
        .collect();
    let mut result: Vec<DeployedUnit> = units
        .iter()
        .map(|unit| {
            let commander_seat = unit
                .commander_seat
                .as_deref()
                .and_then(|name| seats_by_name.get(name).copied());
            let mut members = Vec::new();
            if let Some(seat) = commander_seat {
                members.push(unit_member(seat));
            }
            if unit.kind == formation_store::contract::roster::UnitKind::Platoon {
                for child in units.iter().filter(|other| {
                    other.kind == formation_store::contract::roster::UnitKind::Squad
                        && other.parent_id.as_deref() == Some(unit.unit_id.as_str())
                        && other.retired_at.is_none()
                }) {
                    if let Some(seat_name) = child.commander_seat.as_deref()
                        && let Some(seat) = seats_by_name.get(seat_name).copied()
                        && !members.iter().any(|existing| existing.name == seat.name)
                    {
                        members.push(unit_member(seat));
                    }
                }
            }
            members.sort_unstable_by(|left, right| left.name.cmp(&right.name));
            let unit_privates: Vec<UnitPrivateSummary> = privates
                .iter()
                .filter(|helper| helper.squad_id == unit.unit_id)
                .cloned()
                .map(private_summary)
                .collect();
            let active_private_count = unit_privates
                .iter()
                .filter(|helper| helper.status == PrivateStatus::Active.as_str())
                .count();
            let member_count = members.len() + active_private_count;
            let meta = unit
                .repo
                .as_deref()
                .and_then(|repo| metadata.get(repo))
                .or_else(|| metadata.get(&unit.unit_id));
            let pickup = unit.retired_at.map(|_| UnitPickupRecord {
                owner: unit.pickup_owner.clone().unwrap_or_default(),
                claims: unit.pickup_claims.clone().unwrap_or_default(),
                evidence: unit.pickup_evidence.clone(),
                worktree: unit.pickup_worktree.clone().unwrap_or_default(),
                helper_results: unit.pickup_helper_results.clone().unwrap_or_default(),
            });
            DeployedUnit {
                id: unit.unit_id.clone(),
                group: view.id.clone(),
                source: view.source,
                status: view.status,
                derived_from: "group_unit",
                commander: unit.commander_seat.clone(),
                commander_role: commander_seat
                    .map(|seat| seat.role.clone())
                    .or_else(|| Some(catalog::commander_rank(unit.kind).as_str().to_owned())),
                parent: unit.parent_id.clone(),
                repo: unit
                    .repo
                    .clone()
                    .or_else(|| meta.and_then(|workspace| workspace.repo.clone())),
                selector: meta.and_then(|workspace| workspace.selector.clone()),
                base: meta.and_then(|workspace| workspace.base.clone()),
                kind: Some(unit.kind.as_str().to_owned()),
                provider: unit.provider.clone(),
                mode: unit.mode.map(|mode| mode.as_str().to_owned()),
                active: unit.retired_at.is_none() && view.status != GroupStatus::Closed,
                retired_at: unit.retired_at.and_then(rfc3339),
                scopes: unit.scopes.clone(),
                worktree: unit.worktree.clone(),
                reason: unit.reason.clone(),
                exit_condition: unit.exit_condition.clone(),
                via: unit.via_seat.clone(),
                temporary: unit.temporary,
                member_count,
                members,
                privates: unit_privates,
                pickup,
                grants_authority: false,
                grants_routes: false,
            }
        })
        .collect();
    result.sort_unstable_by(|left, right| left.id.cmp(&right.id));
    result
}

fn unit_member(seat: &GroupViewSeat) -> UnitMember {
    UnitMember {
        name: seat.name.clone(),
        role: seat.role.clone(),
        reports_to: seat.reports_to.clone(),
        generation: seat.generation,
        retired_at: seat.retired_at.clone(),
        held: seat.live.as_ref().and_then(|live| live.held),
        seen: seat.live.as_ref().and_then(|live| live.seen.clone()),
    }
}

fn derive_units(view: &GroupView, metadata: &BTreeMap<String, Workspace>) -> Vec<DeployedUnit> {
    let mut by_workspace: BTreeMap<String, Vec<&GroupViewSeat>> = BTreeMap::new();
    for seat in &view.seats {
        for workspace in &seat.workspaces {
            by_workspace
                .entry(workspace.clone())
                .or_default()
                .push(seat);
        }
    }

    by_workspace
        .into_iter()
        .map(|(id, seats)| {
            let member_names: BTreeSet<&str> =
                seats.iter().map(|seat| seat.name.as_str()).collect();
            let roots: Vec<&&GroupViewSeat> = seats
                .iter()
                .filter(|seat| {
                    seat.reports_to
                        .as_deref()
                        .is_none_or(|parent| !member_names.contains(parent))
                })
                .collect();
            let (commander, commander_role, parent) = if roots.len() == 1 {
                let root = roots[0];
                (
                    Some(root.name.clone()),
                    Some(root.role.clone()),
                    root.reports_to.clone(),
                )
            } else {
                (None, None, None)
            };
            let meta = metadata.get(&id);
            let members: Vec<UnitMember> = seats.into_iter().map(unit_member).collect();
            DeployedUnit {
                id,
                group: view.id.clone(),
                source: view.source,
                status: view.status,
                derived_from: "roster_workspace",
                commander,
                commander_role,
                parent,
                repo: meta.and_then(|workspace| workspace.repo.clone()),
                selector: meta.and_then(|workspace| workspace.selector.clone()),
                base: meta.and_then(|workspace| workspace.base.clone()),
                kind: None,
                provider: None,
                mode: None,
                active: view.status != GroupStatus::Closed,
                retired_at: None,
                scopes: Vec::new(),
                worktree: None,
                reason: None,
                exit_condition: None,
                via: None,
                temporary: false,
                member_count: members.len(),
                members,
                privates: Vec::new(),
                pickup: None,
                grants_authority: false,
                grants_routes: false,
            }
        })
        .collect()
}
