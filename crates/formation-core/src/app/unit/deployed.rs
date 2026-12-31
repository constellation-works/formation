//! Read-only deployed-unit projection over persisted unit records and legacy workspaces.

use cw_base::{Error, Kind};
use formation_store::contract::roster::Workspace;
use formation_store::contract::{GroupUnitPrivateRecord, GroupUnitRecord, PrivateStatus, rfc3339};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

use super::{UnitPickupRecord, UnitPrivateSummary, private_summary};
use crate::app::roster::catalog;
use crate::app::roster::lifecycle::{GroupSource, GroupStatus};
use crate::app::roster::snapshot::{GroupView, GroupViewSeat, LoadedGroup, load_selected};
use crate::runtime::Ctx;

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

/// List deployed unit instances derived from persisted unit records or roster workspaces.
pub(in crate::app::roster) fn list_deployed_units(
    ctx: &Ctx<'_>,
) -> Result<DeployedUnitListing, Error> {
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
pub(in crate::app::roster) fn show_deployed_unit(
    ctx: &Ctx<'_>,
    name: &str,
) -> Result<DeployedUnit, Error> {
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
