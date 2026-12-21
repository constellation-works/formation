//! Version 2 repository platoon creation, squad reinforcement and confirmed unit retirement.
//!
//! Structural writes (`unit add platoon|squad` and `unit retire platoon|squad`) require the
//! colonel's verified session or the general (no agent session), update `formation.sqlite3`
//! atomically without creating or deleting seat folders, model temporary private helpers under a
//! sergeant without allocating Formation seats, and preserve every durable artifact's original
//! author and attribution.

pub(super) mod company;
pub(super) mod mode;

use cw_base::{Error, Kind};
use formation_store::contract::roster::{
    GENERAL, PlanPrivate, PlanUnit, PlatoonMode, PlatoonPlan, Rank, UnitKind,
};
use formation_store::contract::{
    ArtifactId, ArtifactStatus, AuditEvent, AuditInput, AuditStatus, GroupChangeKind,
    GroupLifecycle, GroupRecord, GroupSeatState, GroupUnitPrivateRecord, GroupUnitRecord,
    GroupUpdate, NewGroupUnit, NewGroupUnitPrivate, NewSeatStart, PinnedDuty, PrivateStatus,
    RequestState, RetireGroupUnit, SeatStart, SeatStartState, UpdateGroupUnit,
    UpdateGroupUnitPrivate, rfc3339,
};
use formation_store::{GroupId, GroupSnapshot, GroupTx, HomeStore, RosterSeat, SessionId};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::time::Instant;

use super::catalog;
use super::plan::{self, ExpandedPlan, ExpandedPrivate, ExpandedUnit};
use super::seat::guard_start_in_flight;
use super::staffing::DutyPin;
use crate::app::duty;
use crate::composition::{self, ReadTarget};
use crate::runtime::Ctx;

// Marks a comma kept inside a coordinated list; no pickup word can equal it.
const LIST_COMMA: &str = ",";

/// Unit kinds managed directly by `unit add` and `unit retire`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnitManageKind {
    /// Repository platoon commanded by a lieutenant.
    Platoon,
    /// Feature or worktree squad commanded by a sergeant.
    Squad,
}

impl UnitManageKind {
    /// Stable wire name of this unit kind.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Platoon => "platoon",
            Self::Squad => "squad",
        }
    }

    /// Corresponding catalog [`UnitKind`].
    #[must_use]
    pub const fn unit_kind(self) -> UnitKind {
        match self {
            Self::Platoon => UnitKind::Platoon,
            Self::Squad => UnitKind::Squad,
        }
    }
}

/// One temporary private subagent requested under a squad's sergeant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivateHelperSpec {
    /// Unique non-reserved helper identifier within the group.
    pub id: String,
    /// Optional explicit provider family (inherits platoon provider when omitted).
    pub provider: Option<String>,
    /// Optional external model policy name.
    pub model: Option<String>,
    /// Optional external effort policy string.
    pub effort: Option<String>,
}

/// Request to add a repository platoon or reinforce a platoon with a feature squad.
pub struct AddUnitRequest {
    /// Unit kind (`platoon` or `squad`).
    pub kind: UnitManageKind,
    /// Unique non-reserved unit identifier.
    pub id: String,
    /// Parent unit identifier (battalion/company for platoon; parent platoon for squad).
    pub parent: Option<String>,
    /// Repository owned by a platoon (defaults to `id` when omitted).
    pub repo: Option<String>,
    /// Provider family (required for platoon; optional and must match platoon for squad).
    pub provider: Option<String>,
    /// Platoon execution mode (`attack` or `defend`; platoon only).
    pub mode: Option<PlatoonMode>,
    /// Optional explicit commander seat ID override.
    pub seat: Option<String>,
    /// Optional external model policy string.
    pub model: Option<String>,
    /// Optional external effort policy string.
    pub effort: Option<String>,
    /// Disjoint write scopes (required for squad; optional initial scopes for attack platoon).
    pub scopes: Vec<String>,
    /// Optional worktree identifier for a squad (or initial attack squad).
    pub worktree: Option<String>,
    /// Reason for adding or reinforcing this unit (required for squad).
    pub reason: Option<String>,
    /// Exit condition describing when a squad completes and retires (required for squad).
    pub exit_condition: Option<String>,
    /// Superior seat relaying the request (company captain under a company; colonel otherwise).
    pub via: Option<String>,
    /// Optional idempotency key for replaying a reinforcement request.
    pub request_id: Option<String>,
    /// Temporary same-family private helpers under a squad's sergeant (at most 2; squad only).
    pub privates: Vec<PrivateHelperSpec>,
}

/// Request to permanently retire an active platoon or squad with confirmed pickup.
pub struct RetireUnitRequest {
    /// Unit kind (`platoon` or `squad`).
    pub kind: UnitManageKind,
    /// Deployed unit identifier to retire.
    pub id: String,
    /// Explicit `--confirm` gate required before mutating state.
    pub confirm: bool,
    /// Remaining task claims pickup disposition.
    pub claims: Option<String>,
    /// Verified evidence references picked up before retirement.
    pub evidence: Vec<String>,
    /// Worktree pickup disposition.
    pub worktree: Option<String>,
    /// Private helper results pickup disposition.
    pub helper_results: Option<String>,
    /// Optional accepting owner seat (defaults to direct superior).
    pub pickup_by: Option<String>,
    /// Optional retirement reason.
    pub reason: Option<String>,
}

/// Whether `unit add` created a new unit or returned an existing active matching assignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitAddOutcome {
    /// A new unit and its commander seat(s) were committed.
    Created,
    /// An identical active assignment already existed; no additional seats were created.
    Replayed,
}

impl UnitAddOutcome {
    /// Stable wire token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Replayed => "replayed",
        }
    }
}

/// One seat belonging to a newly created or replayed unit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnitSeatSummary {
    /// Seat ID.
    pub seat: String,
    /// Full rank name (`lieutenant` or `sergeant`).
    pub rank: String,
    /// Unit ID commanded by this seat.
    pub unit: String,
    /// Direct reporting parent seat.
    pub reports_to: String,
    /// Repository covered by this seat.
    pub repo: Option<String>,
    /// Effective provider family.
    pub provider: String,
    /// Optional external model policy name.
    pub model: Option<String>,
    /// Optional external effort policy string.
    pub effort: Option<String>,
    /// Pending or bound start state (`planned`, `starting`, `online`, `joined`, `failed`).
    pub start: String,
    /// Operator action required to complete a pending start, if any.
    pub action: Option<String>,
}

/// One temporary private subagent modeled under a squad's sergeant without a Formation seat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnitPrivateSummary {
    /// Helper identifier.
    pub id: String,
    /// Owning squad unit identifier.
    pub squad: String,
    /// Enclosing platoon unit identifier.
    pub platoon: String,
    /// Sergeant seat this helper reports to.
    pub reports_to: String,
    /// Provider family (always matches the enclosing platoon).
    pub provider: String,
    /// Optional external model policy name.
    pub model: Option<String>,
    /// Optional external effort policy string.
    pub effort: Option<String>,
    /// Lifecycle status (`active` or `reconciled`).
    pub status: String,
    /// Helper result pickup summary recorded at retirement, if any.
    pub result_summary: Option<String>,
    /// Privates never hold a Formation seat (always `false`).
    pub has_seat: bool,
}

/// Result of `unit add platoon` or `unit add squad`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnitAddition {
    /// Whether the unit was created or replayed idempotently.
    pub outcome: UnitAddOutcome,
    /// Owning group identifier.
    pub group: String,
    /// Committed group revision.
    pub revision: u64,
    /// Deployed unit identifier.
    pub unit: String,
    /// Unit kind (`platoon` or `squad`).
    pub kind: String,
    /// Parent unit identifier.
    pub parent: String,
    /// Repository owned by the platoon (or enclosing platoon for a squad).
    pub repo: Option<String>,
    /// Effective provider family.
    pub provider: String,
    /// Platoon mode (`attack` or `defend`), or `null` for a squad.
    pub mode: Option<String>,
    /// Commander seat identifier.
    pub commander: String,
    /// Commander rank name (`lieutenant` or `sergeant`).
    pub commander_rank: String,
    /// Auto-created initial squad ID for an attack platoon, or `null`.
    pub initial_squad: Option<String>,
    /// Disjoint write scopes owned by this squad (or initial attack squad).
    pub scopes: Vec<String>,
    /// Optional worktree identifier owned by this squad.
    pub worktree: Option<String>,
    /// Recorded creation or reinforcement reason.
    pub reason: Option<String>,
    /// Recorded exit condition for a squad or temporary help.
    pub exit_condition: Option<String>,
    /// Superior seat through which the request was consolidated.
    pub via: Option<String>,
    /// Optional idempotency key bound to this unit.
    pub request_id: Option<String>,
    /// Whether this squad is temporary exceptional help (e.g., on a defend platoon).
    pub temporary: bool,
    /// Total members in this unit (for a squad, sergeant plus active privates, at most 3).
    pub member_count: usize,
    /// Number of new Formation seats created by this invocation (`0` on replay).
    pub seats_added: usize,
    /// Commander seat(s) belonging to this unit.
    pub seats: Vec<UnitSeatSummary>,
    /// Temporary private helpers under a squad's sergeant (zero Formation seats).
    pub privates: Vec<UnitPrivateSummary>,
    /// Pinned `duty.toml` snapshot inherited by new seats, if any.
    pub duty: Option<DutyPin>,
    /// Adding a unit grants no authority (always `false`).
    pub grants_authority: bool,
    /// Adding a unit grants no routes (always `false`).
    pub grants_routes: bool,
}

/// Recorded handoff pickup details on a confirmed unit retirement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnitPickupRecord {
    /// Accepting owner seat.
    pub owner: String,
    /// Remaining claims disposition.
    pub claims: String,
    /// Picked-up evidence references.
    pub evidence: Vec<String>,
    /// Worktree disposition.
    pub worktree: String,
    /// Private helper results disposition.
    pub helper_results: String,
}

/// Result of `unit retire platoon` or `unit retire squad`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnitRetirement {
    /// Owning group identifier.
    pub group: String,
    /// Committed group revision.
    pub revision: u64,
    /// Retired target unit identifier.
    pub unit: String,
    /// Unit kind (`platoon` or `squad`).
    pub kind: String,
    /// Parent unit identifier.
    pub parent: String,
    /// Units retired in leaf-first order (includes sole required attack squad when retiring an
    /// attack platoon).
    pub retired_units: Vec<String>,
    /// Commander seats retired in leaf-first order.
    pub retired_seats: Vec<String>,
    /// Temporary private helper IDs reconciled on retirement.
    pub reconciled_privates: Vec<String>,
    /// Retirement timestamp (RFC 3339).
    pub retired_at: String,
    /// Actor credited with retiring the unit.
    pub retired_by: String,
    /// Optional retirement reason.
    pub reason: Option<String>,
    /// Confirmed pickup of remaining claims, evidence, worktree and helper results.
    pub pickup: UnitPickupRecord,
    /// Active sessions released during retirement.
    pub sessions_released: usize,
    /// Original group artifacts and authors remain preserved (always `true`).
    pub artifacts_preserved: bool,
    /// Occupant and unit history remain preserved (always `true`).
    pub history_preserved: bool,
    /// Retiring a unit grants no authority (always `false`).
    pub grants_authority: bool,
    /// Retiring a unit grants no routes (always `false`).
    pub grants_routes: bool,
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("{1}")]
    Usage(&'static str, String),
    #[error("{1}")]
    Refused(&'static str, String),
    #[error("group `{0}` not found")]
    GroupNotFound(String),
}

impl From<Failure> for Error {
    fn from(error: Failure) -> Self {
        let (kind, code) = match &error {
            Failure::Usage(code, _) => (Kind::Usage, *code),
            Failure::Refused(code, _) => (Kind::Refused, *code),
            Failure::GroupNotFound(_) => (Kind::NotFound, "group_not_found"),
        };
        Self::new(kind, code, error)
    }
}

struct PlatoonPlanEntry<'a> {
    unit_id: &'a str,
    parent_id: &'a str,
    repo: &'a str,
    provider: &'a str,
    mode: PlatoonMode,
    lt_seat: &'a str,
    model: Option<&'a str>,
    effort: Option<&'a str>,
    initial_squad: Option<&'a (String, String)>,
    revision: u64,
}

enum PickupToken {
    Word(String),
    Comma,
    Boundary,
}

/// Add a repository platoon or reinforce a platoon with a feature squad.
pub(super) fn add(ctx: &Ctx<'_>, request: AddUnitRequest) -> Result<UnitAddition, Error> {
    match request.kind {
        UnitManageKind::Platoon => add_platoon(ctx, request),
        UnitManageKind::Squad => add_squad(ctx, request),
    }
}

/// Permanently retire an active platoon or squad after confirming pickup and non-abandonment.
pub(super) fn retire(ctx: &Ctx<'_>, request: RetireUnitRequest) -> Result<UnitRetirement, Error> {
    validate_unit_id(&request.id)?;
    validate_optional_text(request.reason.as_deref(), "reason")?;

    let (store, group_id) = resolve_home_group(ctx.env)?;
    let session = composition::known_session(ctx.env)?;
    let now = (ctx.clock)();
    let at = now.unix_timestamp();
    let start = Instant::now();

    if !request.confirm {
        let snapshot = store.read_compat()?;
        let group = snapshot.group(&group_id)?;
        let record = group.record();
        if matches!(record.lifecycle, GroupLifecycle::Closed(_)) {
            return Err(
                Failure::Refused("group_state", format!("group `{group_id}` is closed")).into(),
            );
        }
        let roster = group.roster().seats()?;
        let _ = authorize_structural(
            session.as_ref(),
            |sess| snapshot.session_route(sess),
            &group_id,
            &roster,
        )?;
        let units = snapshot_units(&group)?;
        let target = find_unit(&units, &request.id, group_id.as_str())?;
        check_unit_kind(target, request.kind)?;
        if target.retired_at.is_some() {
            return Err(Failure::Refused(
                "unit_retired",
                format!(
                    "unit `{}` is already retired in group `{group_id}`",
                    target.unit_id
                ),
            )
            .into());
        }
        return Err(Failure::Refused(
            "confirmation_required",
            format!(
                "retiring {} `{}` in group `{group_id}` is permanent and reserves its ID against \
                 reuse; pass --confirm with pickup details to retire",
                request.kind.as_str(),
                target.unit_id
            ),
        )
        .into());
    }

    let claims = validate_pickup_text(request.claims.as_deref(), "claims", false)?;
    let worktree = validate_pickup_text(request.worktree.as_deref(), "worktree", false)?;
    let helper_results =
        validate_pickup_text(request.helper_results.as_deref(), "helper-results", false)?;
    let evidence = validate_pickup_evidence(&request.evidence)?;

    store.write(|tx| {
        let record = tx
            .groups()
            .get(&group_id)?
            .ok_or_else(|| Failure::GroupNotFound(group_id.to_string()))?;
        if matches!(record.lifecycle, GroupLifecycle::Closed(_)) {
            return Err(
                Failure::Refused("group_state", format!("group `{group_id}` is closed")).into(),
            );
        }
        let group = tx.group(&group_id)?;
        let roster = group.roster().seats()?;
        let actor = authorize_structural(
            session.as_ref(),
            |sess| tx.session_route(sess),
            &group_id,
            &roster,
        )?;
        seed_units_from_plan_tx(&group, at)?;
        let units = group.units()?;
        let target = find_unit(&units, &request.id, group_id.as_str())?.clone();
        check_unit_kind(&target, request.kind)?;
        if target.retired_at.is_some() {
            return Err(Failure::Refused(
                "unit_retired",
                format!(
                    "unit `{}` is already retired in group `{group_id}`",
                    target.unit_id
                ),
            )
            .into());
        }

        mode::guard_pending(
            &group,
            target
                .parent_id
                .as_deref()
                .filter(|_| target.kind == UnitKind::Squad)
                .unwrap_or(&target.unit_id),
        )?;
        verify_artifact_evidence(&group, &evidence)?;

        let (retiring_units, default_owner) = plan_retirement(&units, &target, group_id.as_str())?;
        let retiring_seat_names: Vec<String> = retiring_units
            .iter()
            .filter_map(|unit| unit.commander_seat.clone())
            .collect();
        let retiring_seat_set: HashSet<&str> =
            retiring_seat_names.iter().map(String::as_str).collect();
        let retired_seats_before = retired_set_tx(&group)?;

        let pickup_owner = resolve_pickup_owner(
            request.pickup_by.as_deref(),
            default_owner.as_deref(),
            &roster,
            &retired_seats_before,
            &retiring_seat_set,
        )?;

        let mut active_privates = Vec::new();
        for unit in &retiring_units {
            for helper in group.unit_privates(Some(&unit.unit_id))? {
                if helper.status == PrivateStatus::Active {
                    active_privates.push(helper.private_id);
                }
            }
        }
        if !active_privates.is_empty() && is_empty_helper_pickup(&helper_results) {
            return Err(Failure::Refused(
                "retirement_abandonment",
                format!(
                    "cannot retire {} `{}` without picking up active private helper results ({}); \
                     pass verified --helper-results describing what was collected",
                    request.kind.as_str(),
                    target.unit_id,
                    active_privates.join(", ")
                ),
            )
            .into());
        }

        for seat_name in &retiring_seat_names {
            guard_start_in_flight(&store, &group, seat_name)?;
            let obligations = occupied_obligations(
                &group,
                &roster,
                seat_name,
                &retiring_seat_set,
                &retired_seats_before,
                at,
            )?;
            if !obligations.is_empty() {
                return Err(Failure::Refused(
                    "seat_obligations",
                    format!(
                        "cannot retire {} `{}` while obligations remain on seat `{seat_name}`: {}",
                        request.kind.as_str(),
                        target.unit_id,
                        obligations.join("; ")
                    ),
                )
                .into());
            }
        }

        let mut affected: Vec<String> = retiring_units
            .iter()
            .map(|unit| unit.unit_id.clone())
            .chain(retiring_seat_names.iter().cloned())
            .collect();
        affected.sort_unstable();
        affected.dedup();
        let reason_text = request.reason.as_deref().unwrap_or("unit retire");
        let updated = tx.groups().update(
            &group_id,
            &GroupUpdate {
                expected_revision: record.revision,
                kind: GroupChangeKind::Update,
                title: None,
                actor: Some(&actor),
                reason: reason_text,
                at,
                affected_ids: &affected,
                evidence_refs: &evidence,
            },
        )?;

        let group = tx.group(&group_id)?;
        let mut reconciled_privates = Vec::new();
        let mut sessions_released = 0usize;
        let mut retired_unit_ids = Vec::with_capacity(retiring_units.len());
        let mut retired_seat_ids = Vec::with_capacity(retiring_seat_names.len());

        for unit in &retiring_units {
            let reconciled = group.retire_unit(&RetireGroupUnit {
                unit_id: &unit.unit_id,
                retired_at: at,
                retired_by: &actor,
                retire_reason: request.reason.as_deref(),
                pickup_claims: &claims,
                pickup_evidence: &evidence,
                pickup_worktree: &worktree,
                pickup_helper_results: &helper_results,
                pickup_owner: &pickup_owner,
            })?;
            reconciled_privates.extend(reconciled);
            retired_unit_ids.push(unit.unit_id.clone());

            if let Some(seat_name) = unit.commander_seat.as_deref() {
                let state = group.seats().get(seat_name)?;
                match state {
                    Some(existing) if existing.retired_at.is_some() => {}
                    Some(existing) => {
                        if existing.session_id.is_some() {
                            sessions_released += 1;
                        }
                        let _ = group.seats().retire(seat_name, existing.generation, at)?;
                    }
                    None => {
                        let _ = group.seats().retire_planned(seat_name, at)?;
                    }
                }
                group.drop_planned_starts(&[seat_name.to_owned()])?;
                group.invalidate_start_assignments(&[seat_name.to_owned()])?;
                retired_seat_ids.push(seat_name.to_owned());
            }
        }

        remove_units_from_plan_tx(&group, &retired_unit_ids, updated.revision)?;

        record_audit(
            &group,
            ctx.actor,
            "unit retire",
            &actor,
            session.is_none(),
            &target.unit_id,
            [
                ("kind", AuditInput::Redacted),
                ("confirm", AuditInput::Flag(true)),
            ],
            now,
            start,
        )?;

        Ok(UnitRetirement {
            group: group_id.to_string(),
            revision: updated.revision,
            unit: target.unit_id,
            kind: target.kind.as_str().to_owned(),
            parent: target.parent_id.unwrap_or_default(),
            retired_units: retired_unit_ids,
            retired_seats: retired_seat_ids,
            reconciled_privates,
            retired_at: rfc3339(at).unwrap_or_default(),
            retired_by: actor,
            reason: request.reason,
            pickup: UnitPickupRecord {
                owner: pickup_owner,
                claims,
                evidence,
                worktree,
                helper_results,
            },
            sessions_released,
            artifacts_preserved: true,
            history_preserved: true,
            grants_authority: false,
            grants_routes: false,
        })
    })
}

/// Seed `group_unit` and `group_unit_private` from an expanded opening plan inside a group write
/// transaction. Safe to call on group opening or lazily on first unit write.
pub(super) fn seed_units_from_expanded(
    group: &GroupTx<'_>,
    expanded: &ExpandedPlan,
    at: i64,
    actor: Option<&str>,
) -> Result<(), Error> {
    let existing: HashSet<String> = group
        .units()?
        .into_iter()
        .map(|unit| unit.unit_id)
        .collect();
    let existing_privates: HashSet<String> = group
        .unit_privates(None)?
        .into_iter()
        .map(|helper| helper.private_id)
        .collect();
    let repo_by_unit = repo_map(expanded);

    for unit in &expanded.units {
        if existing.contains(&unit.id) {
            continue;
        }
        let repo = resolved_unit_repo(unit, &repo_by_unit);
        group.insert_unit(&NewGroupUnit {
            unit_id: &unit.id,
            kind: unit.kind,
            parent_id: unit.parent.as_deref(),
            commander_seat: unit.commander_seat.as_deref(),
            repo,
            provider: unit.provider.as_deref(),
            mode: unit.mode,
            scopes: &[],
            worktree: None,
            reason: None,
            exit_condition: None,
            via_seat: None,
            request_id: None,
            temporary: false,
            created_at: at,
            created_by: actor,
        })?;
    }

    for unit in &expanded.units {
        for helper in &unit.privates {
            if existing_privates.contains(&helper.id) {
                continue;
            }
            group.insert_unit_private(&NewGroupUnitPrivate {
                private_id: &helper.id,
                squad_id: &helper.squad,
                platoon_id: &helper.platoon,
                reports_to: &helper.reports_to,
                provider: &helper.provider,
                model: helper.model.as_deref(),
                effort: helper.effort.as_deref(),
                created_at: at,
            })?;
        }
    }
    Ok(())
}

/// Return unit and private helper IDs whose plan-owned fields changed between two plans.
pub(super) fn unit_diff_ids(previous: &ExpandedPlan, proposed: &ExpandedPlan) -> Vec<String> {
    let prev_repos = repo_map(previous);
    let prop_repos = repo_map(proposed);
    let prev_units: BTreeMap<&str, &ExpandedUnit> = previous
        .units
        .iter()
        .map(|unit| (unit.id.as_str(), unit))
        .collect();
    let prop_units: BTreeMap<&str, &ExpandedUnit> = proposed
        .units
        .iter()
        .map(|unit| (unit.id.as_str(), unit))
        .collect();
    let mut changed = BTreeSet::new();

    for (id, next) in &prop_units {
        let next_key = (
            next.kind,
            next.parent.as_deref(),
            next.commander_seat.as_deref(),
            resolved_unit_repo(next, &prop_repos),
            next.provider.as_deref(),
            next.mode,
        );
        match prev_units.get(id) {
            None => {
                changed.insert((*id).to_owned());
            }
            Some(old) => {
                let old_key = (
                    old.kind,
                    old.parent.as_deref(),
                    old.commander_seat.as_deref(),
                    resolved_unit_repo(old, &prev_repos),
                    old.provider.as_deref(),
                    old.mode,
                );
                if old_key != next_key {
                    changed.insert((*id).to_owned());
                }
            }
        }
    }
    for id in prev_units.keys() {
        if !prop_units.contains_key(id) {
            changed.insert((*id).to_owned());
        }
    }

    let prev_privates: BTreeMap<&str, &ExpandedPrivate> = previous
        .units
        .iter()
        .flat_map(|unit| unit.privates.iter())
        .map(|helper| (helper.id.as_str(), helper))
        .collect();
    let prop_privates: BTreeMap<&str, &ExpandedPrivate> = proposed
        .units
        .iter()
        .flat_map(|unit| unit.privates.iter())
        .map(|helper| (helper.id.as_str(), helper))
        .collect();

    for (id, next) in &prop_privates {
        match prev_privates.get(id) {
            None => {
                changed.insert((*id).to_owned());
            }
            Some(old) if old != next => {
                changed.insert((*id).to_owned());
            }
            Some(_) => {}
        }
    }
    for id in prev_privates.keys() {
        if !prop_privates.contains_key(id) {
            changed.insert((*id).to_owned());
        }
    }

    changed.into_iter().collect()
}

fn active_commanders_in_proposed<'a>(
    proposed: &'a ExpandedPlan,
    existing_units: &BTreeMap<&str, &GroupUnitRecord>,
) -> BTreeMap<&'a str, &'a str> {
    let mut commanders = BTreeMap::new();
    for unit in &proposed.units {
        if existing_units
            .get(unit.id.as_str())
            .is_some_and(|row| row.retired_at.is_some())
        {
            continue;
        }
        if let Some(seat) = unit.commander_seat.as_deref() {
            commanders.entry(seat).or_insert(unit.id.as_str());
        }
    }
    commanders
}

fn retained_commander_error(retained_unit: &str, seat: &str, target_unit: &str) -> Failure {
    Failure::Refused(
        "membership_lifecycle",
        format!(
            "cannot move commander {seat} from unit {retained_unit} to unit {target_unit}: \
             {retained_unit} must be retained because a child unit, private helper, or seat \
             history still references it; choose a different commander for {target_unit}"
        ),
    )
}

/// Refuse a plan that assigns an active unit's commander seat to a seat still held by an active
/// unit that stays retained in `group_unit` outside the proposed plan — either because
/// `delete_planned_unit` would retain it during this apply or because an earlier apply retained it
/// without removing its row.
pub(super) fn guard_retained_commanders(
    previous: &ExpandedPlan,
    proposed: &ExpandedPlan,
    existing_units: &[GroupUnitRecord],
    existing_privates: &[GroupUnitPrivateRecord],
    has_seat_row: impl Fn(&str) -> bool,
) -> Result<(), Error> {
    if existing_units.is_empty() {
        return Ok(());
    }
    let units_by_id: BTreeMap<&str, &GroupUnitRecord> = existing_units
        .iter()
        .map(|unit| (unit.unit_id.as_str(), unit))
        .collect();
    let proposed_active_commanders = active_commanders_in_proposed(proposed, &units_by_id);
    if proposed_active_commanders.is_empty() {
        return Ok(());
    }
    let prev_unit_ids: HashSet<&str> = previous.units.iter().map(|unit| unit.id.as_str()).collect();
    let prop_units: BTreeMap<&str, &ExpandedUnit> = proposed
        .units
        .iter()
        .map(|unit| (unit.id.as_str(), unit))
        .collect();

    let removing_unit_ids: BTreeSet<&str> = prev_unit_ids
        .into_iter()
        .filter(|id| {
            !prop_units.contains_key(id)
                && units_by_id
                    .get(id)
                    .is_some_and(|row| row.retired_at.is_none())
        })
        .collect();

    // Track units that remain in `group_unit` after `sync_units_from_expanded` Steps 1-3:
    // anything not being removed (retired, kept in proposed, or previously retained/out-of-plan),
    // plus removing units blocked by a `group_seat` row or a non-active (reconciled) private.
    let mut retained: HashSet<&str> = existing_units
        .iter()
        .map(|unit| unit.unit_id.as_str())
        .filter(|id| !removing_unit_ids.contains(id))
        .collect();
    if !removing_unit_ids.is_empty() {
        let mut parent_of: BTreeMap<&str, &str> = BTreeMap::new();
        for unit in existing_units {
            // Step 1 updates `parent_id` on active units kept in the proposed plan; retired,
            // out-of-plan, and removed units keep their stored `parent_id`.
            let effective_parent = if unit.retired_at.is_none() {
                match prop_units.get(unit.unit_id.as_str()) {
                    Some(next) => next.parent.as_deref(),
                    None => unit.parent_id.as_deref(),
                }
            } else {
                unit.parent_id.as_deref()
            };
            if let Some(parent_id) = effective_parent
                && removing_unit_ids.contains(parent_id)
            {
                parent_of.insert(unit.unit_id.as_str(), parent_id);
            }
        }

        let mut queue: Vec<&str> = retained.iter().copied().collect();
        for id in &removing_unit_ids {
            let Some(unit) = units_by_id.get(id) else {
                continue;
            };
            if unit.commander_seat.as_deref().is_some_and(&has_seat_row) && retained.insert(id) {
                queue.push(id);
            }
        }
        for helper in existing_privates {
            if helper.status != PrivateStatus::Active
                && removing_unit_ids.contains(helper.squad_id.as_str())
                && retained.insert(helper.squad_id.as_str())
            {
                queue.push(helper.squad_id.as_str());
            }
        }
        // Propagate retention upward along effective parent pointers.
        while let Some(child_id) = queue.pop() {
            if let Some(&parent_id) = parent_of.get(child_id)
                && retained.insert(parent_id)
            {
                queue.push(parent_id);
            }
        }
    }

    for (&unit_id, &unit) in &units_by_id {
        if unit.retired_at.is_some()
            || prop_units.contains_key(unit_id)
            || !retained.contains(unit_id)
        {
            continue;
        }
        if let Some(seat) = unit.commander_seat.as_deref()
            && let Some(&target_unit) = proposed_active_commanders.get(seat)
        {
            return Err(retained_commander_error(unit_id, seat, target_unit).into());
        }
    }
    Ok(())
}

/// Reconcile `group_unit` and `group_unit_private` against an applied plan change.
///
/// Inserts newly added units and privates, updates plan-owned fields on active units and active
/// privates, and deletes unjoined active units and active privates removed from the plan. Retired
/// units (`retired_at IS NOT NULL`) and reconciled privates (`status = 'reconciled'`) are always
/// preserved untouched.
pub(super) fn sync_units_from_expanded(
    group: &GroupTx<'_>,
    previous: &ExpandedPlan,
    proposed: &ExpandedPlan,
    at: i64,
    actor: Option<&str>,
) -> Result<(), Error> {
    let existing_units: BTreeMap<String, GroupUnitRecord> = group
        .units()?
        .into_iter()
        .map(|unit| (unit.unit_id.clone(), unit))
        .collect();
    let existing_privates: BTreeMap<String, GroupUnitPrivateRecord> = group
        .unit_privates(None)?
        .into_iter()
        .map(|helper| (helper.private_id.clone(), helper))
        .collect();
    let units_by_id: BTreeMap<&str, &GroupUnitRecord> = existing_units
        .iter()
        .map(|(id, unit)| (id.as_str(), unit))
        .collect();
    let proposed_active_commanders = active_commanders_in_proposed(proposed, &units_by_id);
    let repo_by_unit = repo_map(proposed);

    let prev_unit_ids: HashSet<&str> = previous.units.iter().map(|unit| unit.id.as_str()).collect();
    let prop_unit_ids: HashSet<&str> = proposed.units.iter().map(|unit| unit.id.as_str()).collect();
    let prev_private_ids: HashSet<&str> = previous
        .units
        .iter()
        .flat_map(|unit| unit.privates.iter())
        .map(|helper| helper.id.as_str())
        .collect();
    let prop_private_squads: BTreeMap<&str, &str> = proposed
        .units
        .iter()
        .flat_map(|unit| unit.privates.iter())
        .map(|helper| (helper.id.as_str(), helper.squad.as_str()))
        .collect();

    let removing_unit_ids: HashSet<&str> = prev_unit_ids
        .difference(&prop_unit_ids)
        .copied()
        .filter(|id| {
            existing_units
                .get(*id)
                .is_some_and(|row| row.retired_at.is_none())
        })
        .collect();

    for existing in existing_units
        .values()
        .filter(|unit| unit.retired_at.is_none())
    {
        let proposed_unit = proposed
            .units
            .iter()
            .find(|unit| unit.id == existing.unit_id);
        if proposed_unit.is_none_or(|unit| {
            unit.mode != existing.mode
                || unit.commander_seat != existing.commander_seat
                || unit.parent != existing.parent_id
        }) {
            let platoon = existing
                .parent_id
                .as_deref()
                .filter(|_| existing.kind == UnitKind::Squad)
                .unwrap_or(&existing.unit_id);
            mode::guard_pending(group, platoon)?;
        }
    }
    // 1. Insert new units and update changed plan-owned fields on active units.
    for unit in &proposed.units {
        let repo = resolved_unit_repo(unit, &repo_by_unit);
        match existing_units.get(&unit.id) {
            None => {
                group.insert_unit(&NewGroupUnit {
                    unit_id: &unit.id,
                    kind: unit.kind,
                    parent_id: unit.parent.as_deref(),
                    commander_seat: unit.commander_seat.as_deref(),
                    repo,
                    provider: unit.provider.as_deref(),
                    mode: unit.mode,
                    scopes: &[],
                    worktree: None,
                    reason: None,
                    exit_condition: None,
                    via_seat: None,
                    request_id: None,
                    temporary: false,
                    created_at: at,
                    created_by: actor,
                })?;
            }
            Some(existing) if existing.retired_at.is_some() => continue,
            Some(existing) => {
                let changed = existing.kind != unit.kind
                    || existing.parent_id.as_deref() != unit.parent.as_deref()
                    || existing.commander_seat.as_deref() != unit.commander_seat.as_deref()
                    || existing.repo.as_deref() != repo
                    || existing.provider.as_deref() != unit.provider.as_deref()
                    || existing.mode != unit.mode;
                if changed {
                    let _ = group.update_unit(&UpdateGroupUnit {
                        unit_id: &unit.id,
                        kind: unit.kind,
                        parent_id: unit.parent.as_deref(),
                        commander_seat: unit.commander_seat.as_deref(),
                        repo,
                        provider: unit.provider.as_deref(),
                        mode: unit.mode,
                    })?;
                }
            }
        }
    }

    // 2. Delete active privates removed from the plan, belonging to removed active squads, or
    // moved from a removed active squad to a retired squad (which Step 3 will not reactivate)
    // before deleting units so foreign keys stay satisfied. Reconciled privates are preserved.
    for helper in existing_privates.values() {
        if helper.status != PrivateStatus::Active {
            continue;
        }
        let id = helper.private_id.as_str();
        let moved_to_retired = prop_private_squads.get(id).is_some_and(|squad| {
            existing_units
                .get(*squad)
                .is_some_and(|row| row.retired_at.is_some())
        });
        if prop_private_squads.contains_key(id)
            && !(moved_to_retired && removing_unit_ids.contains(helper.squad_id.as_str()))
        {
            continue;
        }
        if prev_private_ids.contains(id) || removing_unit_ids.contains(helper.squad_id.as_str()) {
            let _ = group.delete_active_unit_private(id)?;
        }
    }

    // 3. Insert new privates and update changed plan-owned fields on active privates.
    // Reconciled privates and retired squads are never overwritten or reactivated.
    for unit in &proposed.units {
        for helper in &unit.privates {
            if existing_units
                .get(&helper.squad)
                .is_some_and(|squad| squad.retired_at.is_some())
            {
                continue;
            }
            match existing_privates.get(&helper.id) {
                None => {
                    group.insert_unit_private(&NewGroupUnitPrivate {
                        private_id: &helper.id,
                        squad_id: &helper.squad,
                        platoon_id: &helper.platoon,
                        reports_to: &helper.reports_to,
                        provider: &helper.provider,
                        model: helper.model.as_deref(),
                        effort: helper.effort.as_deref(),
                        created_at: at,
                    })?;
                }
                Some(existing) if existing.status != PrivateStatus::Active => continue,
                Some(existing) => {
                    let changed = existing.squad_id != helper.squad
                        || existing.platoon_id != helper.platoon
                        || existing.reports_to != helper.reports_to
                        || existing.provider != helper.provider
                        || existing.model.as_deref() != helper.model.as_deref()
                        || existing.effort.as_deref() != helper.effort.as_deref();
                    if changed {
                        let _ = group.update_unit_private(&UpdateGroupUnitPrivate {
                            private_id: &helper.id,
                            squad_id: &helper.squad,
                            platoon_id: &helper.platoon,
                            reports_to: &helper.reports_to,
                            provider: &helper.provider,
                            model: helper.model.as_deref(),
                            effort: helper.effort.as_deref(),
                        })?;
                    }
                }
            }
        }
    }

    // 4. Delete removed active unjoined units (squads before enclosing units).
    // Retired units, units with remaining child rows, occupied seats, and squads still referenced
    // by reconciled privates are preserved by the guarded store delete.
    let mut to_remove: Vec<&GroupUnitRecord> = removing_unit_ids
        .iter()
        .copied()
        .filter_map(|id| existing_units.get(id))
        .collect();
    to_remove.sort_unstable_by_key(|unit| {
        let leaf_rank = match unit.kind {
            UnitKind::Squad => 0u8,
            UnitKind::Platoon => 1,
            UnitKind::Company => 2,
            UnitKind::Battalion => 3,
            UnitKind::ArmyGroup => 4,
        };
        (leaf_rank, unit.unit_id.as_str())
    });
    for unit in to_remove {
        if !group.delete_planned_unit(&unit.unit_id)?
            && let Some(seat) = unit.commander_seat.as_deref()
            && let Some(&target_unit) = proposed_active_commanders.get(seat)
        {
            return Err(retained_commander_error(&unit.unit_id, seat, target_unit).into());
        }
    }
    for (unit_id, unit) in &existing_units {
        if unit.retired_at.is_some()
            || prop_unit_ids.contains(unit_id.as_str())
            || removing_unit_ids.contains(unit_id.as_str())
        {
            continue;
        }
        if let Some(seat) = unit.commander_seat.as_deref()
            && let Some(&target_unit) = proposed_active_commanders.get(seat)
        {
            return Err(retained_commander_error(unit_id, seat, target_unit).into());
        }
    }

    Ok(())
}

fn repo_map(expanded: &ExpandedPlan) -> BTreeMap<&str, &str> {
    expanded
        .units
        .iter()
        .filter_map(|unit| Some((unit.id.as_str(), unit.repo.as_deref()?)))
        .collect()
}

fn resolved_unit_repo<'a>(
    unit: &'a ExpandedUnit,
    repo_by_unit: &BTreeMap<&str, &'a str>,
) -> Option<&'a str> {
    unit.repo.as_deref().or_else(|| {
        unit.parent
            .as_deref()
            .and_then(|parent| repo_by_unit.get(parent).copied())
    })
}

/// Normalize one write scope token and validate it against path traversal or empty segments.
pub(crate) fn normalize_scope(raw: &str) -> Result<String, Error> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err(Failure::Usage(
            "invalid_scope",
            "write scope must be non-empty single-line text".to_owned(),
        )
        .into());
    }
    if matches!(trimmed, "." | "*" | "/" | "all") {
        return Ok(trimmed.to_owned());
    }
    let stripped = trimmed
        .strip_prefix("./")
        .unwrap_or(trimmed)
        .trim_matches('/');
    if stripped.is_empty() {
        return Ok(".".to_owned());
    }
    let mut segments = Vec::new();
    for segment in stripped.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(Failure::Usage(
                "invalid_scope",
                format!("write scope {raw:?} must not contain parent-directory traversal (`..`)"),
            )
            .into());
        }
        segments.push(segment);
    }
    if segments.is_empty() {
        return Ok(".".to_owned());
    }
    Ok(segments.join("/"))
}

/// Whether two normalized write scopes within the same platoon overlap.
///
/// Wildcard/root scopes (`.`, `*`, `/`, `all`) overlap every scope. Otherwise segment-wise prefix
/// containment detects overlapping directory or feature writers without false positives on sibling
/// prefixes such as `crates/foo` vs `crates/foobar`.
#[must_use]
pub(crate) fn scopes_overlap(left: &str, right: &str) -> bool {
    if matches!(left, "." | "*" | "/" | "all") || matches!(right, "." | "*" | "/" | "all") {
        return true;
    }
    let left_segs: Vec<&str> = left.split('/').collect();
    let right_segs: Vec<&str> = right.split('/').collect();
    let shared = left_segs.len().min(right_segs.len());
    left_segs[..shared] == right_segs[..shared]
}

fn add_platoon(ctx: &Ctx<'_>, request: AddUnitRequest) -> Result<UnitAddition, Error> {
    validate_unit_id(&request.id)?;
    if request.exit_condition.is_some() {
        return Err(Failure::Usage(
            "unexpected_field",
            "unit add platoon does not accept `--exit-condition`".to_owned(),
        )
        .into());
    }
    if !request.privates.is_empty() {
        return Err(Failure::Usage(
            "unexpected_field",
            "unit add platoon does not accept `--private`; add private helpers to a squad"
                .to_owned(),
        )
        .into());
    }
    let mode = request.mode.ok_or_else(|| {
        Failure::Usage(
            "missing_mode",
            format!(
                "platoon `{}` requires `--mode attack` or `--mode defend`",
                request.id
            ),
        )
    })?;
    if mode == PlatoonMode::Defend && (!request.scopes.is_empty() || request.worktree.is_some()) {
        return Err(Failure::Usage(
            "unexpected_field",
            "defend platoon starts with a lieutenant alone and does not accept `--scope` or \
             `--worktree`"
                .to_owned(),
        )
        .into());
    }
    let provider = request
        .provider
        .as_deref()
        .ok_or_else(|| {
            Failure::Usage(
                "missing_provider",
                format!("platoon `{}` requires `--provider <family>`", request.id),
            )
        })?
        .to_owned();
    validate_provider(&request.id, &provider)?;

    let repo = request
        .repo
        .as_deref()
        .unwrap_or(&request.id)
        .trim()
        .to_owned();
    if repo.is_empty()
        || repo.chars().any(char::is_control)
        || repo.chars().any(char::is_whitespace)
    {
        return Err(Failure::Usage(
            "invalid_repo",
            format!(
                "platoon `{}` has invalid repository name {repo:?}",
                request.id
            ),
        )
        .into());
    }
    if let Some(seat) = request.seat.as_deref() {
        validate_seat_id(seat)?;
    }
    validate_optional_text(request.model.as_deref(), "model")?;
    validate_optional_text(request.effort.as_deref(), "effort")?;
    validate_optional_text(request.reason.as_deref(), "reason")?;
    validate_optional_text(request.worktree.as_deref(), "worktree")?;
    if let Some(req_id) = request.request_id.as_deref() {
        validate_request_id(req_id)?;
    }
    let scopes = normalize_scopes(&request.scopes)?;

    let (store, group_id) = resolve_home_group(ctx.env)?;
    let session = composition::known_session(ctx.env)?;
    let now = (ctx.clock)();
    let at = now.unix_timestamp();
    let start = Instant::now();

    let (outcome, unit_id) = store.write(|tx| {
        let record = tx
            .groups()
            .get(&group_id)?
            .ok_or_else(|| Failure::GroupNotFound(group_id.to_string()))?;
        check_assignable(&record)?;
        let group = tx.group(&group_id)?;
        let roster = group.roster().seats()?;
        let actor = authorize_structural(
            session.as_ref(),
            |sess| tx.session_route(sess),
            &group_id,
            &roster,
        )?;
        seed_units_from_plan_tx(&group, at)?;
        let units = group.units()?;
        let all_privates = group.unit_privates(None)?;

        let parent = resolve_platoon_parent(&units, request.parent.as_deref(), group_id.as_str())?;
        let superior = parent.commander_seat.as_deref().ok_or_else(|| {
            Failure::Refused(
                "invalid_parent",
                format!("parent unit `{}` has no commander seat", parent.unit_id),
            )
        })?;
        let retired_seats = retired_set_tx(&group)?;
        if retired_seats.contains(superior) {
            return Err(Failure::Refused(
                "invalid_parent",
                format!("parent commander seat `{superior}` is retired"),
            )
            .into());
        }
        let via = resolve_platoon_via(request.via.as_deref(), superior, &parent.unit_id)?;

        let requested_lt_seat = request
            .seat
            .clone()
            .unwrap_or_else(|| format!("{}-lt", request.id));
        validate_seat_id(&requested_lt_seat)?;

        if let Some(req_id) = request.request_id.as_deref()
            && let Some(existing) = group.unit_by_request_id(req_id)?
        {
            if existing.retired_at.is_some() {
                return Err(Failure::Refused(
                    "unit_retired",
                    format!(
                        "request `{req_id}` belongs to retired unit `{}` and cannot reactivate it",
                        existing.unit_id
                    ),
                )
                .into());
            }
            if existing.unit_id == request.id
                && existing.kind == UnitKind::Platoon
                && platoon_matches(
                    &existing,
                    &units,
                    &parent.unit_id,
                    &repo,
                    &provider,
                    mode,
                    &requested_lt_seat,
                    &scopes,
                    &request,
                    &via,
                    &roster,
                )
            {
                return Ok((UnitAddOutcome::Replayed, existing.unit_id));
            }
            return Err(Failure::Refused(
                "unit_conflict",
                format!(
                    "request `{req_id}` is already bound to unit `{}` with a different assignment",
                    existing.unit_id
                ),
            )
            .into());
        }

        if let Some(existing) = units.iter().find(|unit| unit.unit_id == request.id) {
            if existing.retired_at.is_some() {
                return Err(Failure::Refused(
                    "unit_retired",
                    format!(
                        "unit `{}` is retired in group `{group_id}` and cannot be reactivated",
                        existing.unit_id
                    ),
                )
                .into());
            }
            if existing.kind == UnitKind::Platoon
                && platoon_matches(
                    existing,
                    &units,
                    &parent.unit_id,
                    &repo,
                    &provider,
                    mode,
                    &requested_lt_seat,
                    &scopes,
                    &request,
                    &via,
                    &roster,
                )
                && existing.request_id.as_deref() == request.request_id.as_deref()
            {
                return Ok((UnitAddOutcome::Replayed, existing.unit_id.clone()));
            }
            return Err(Failure::Refused(
                "unit_conflict",
                format!(
                    "unit `{}` already exists in group `{group_id}` with a different assignment",
                    existing.unit_id
                ),
            )
            .into());
        }

        if all_privates
            .iter()
            .any(|helper| helper.private_id == request.id)
        {
            return Err(Failure::Refused(
                "duplicate_id",
                format!(
                    "identifier `{}` is already used by a private helper",
                    request.id
                ),
            )
            .into());
        }
        if plan_has_advisor(&group, &request.id)? {
            return Err(Failure::Refused(
                "duplicate_id",
                format!("identifier `{}` is already used by an advisor", request.id),
            )
            .into());
        }

        if parent.kind == UnitKind::Company {
            let count = units
                .iter()
                .filter(|unit| {
                    unit.kind == UnitKind::Platoon
                        && unit.parent_id.as_deref() == Some(parent.unit_id.as_str())
                        && unit.retired_at.is_none()
                })
                .count();
            if count >= catalog::COMPANY_MAX_PLATOONS {
                return Err(Failure::Refused(
                    "company_platoon_limit",
                    format!(
                        "company `{}` already has {count} platoons; at most {} are allowed",
                        parent.unit_id,
                        catalog::COMPANY_MAX_PLATOONS
                    ),
                )
                .into());
            }
        }

        if let Some(other) = units.iter().find(|unit| {
            unit.kind == UnitKind::Platoon
                && unit.retired_at.is_none()
                && unit.repo.as_deref() == Some(repo.as_str())
        }) {
            return Err(Failure::Refused(
                "duplicate_repo",
                format!(
                    "repository `{repo}` is already owned by active platoon `{}`",
                    other.unit_id
                ),
            )
            .into());
        }

        ensure_seat_available(&group, &roster, &units, &requested_lt_seat)?;

        let initial_squad = if mode == PlatoonMode::Attack {
            let squad_id = format!("{}-squad-1", request.id);
            validate_unit_id(&squad_id)?;
            if units.iter().any(|unit| unit.unit_id == squad_id)
                || all_privates
                    .iter()
                    .any(|helper| helper.private_id == squad_id)
                || plan_has_advisor(&group, &squad_id)?
            {
                return Err(Failure::Refused(
                    "duplicate_id",
                    format!("initial attack squad identifier `{squad_id}` is already in use"),
                )
                .into());
            }
            let sgt_seat = allocate_sergeant_seat(&group, &roster, &units, &request.id)?;
            if sgt_seat == requested_lt_seat {
                return Err(Failure::Refused(
                    "duplicate_id",
                    format!("seat `{sgt_seat}` collides with the lieutenant seat"),
                )
                .into());
            }
            Some((squad_id, sgt_seat))
        } else {
            None
        };

        let mut affected = vec![request.id.clone(), requested_lt_seat.clone()];
        if let Some((ref squad_id, ref sgt_seat)) = initial_squad {
            affected.push(squad_id.clone());
            affected.push(sgt_seat.clone());
        }
        affected.sort_unstable();
        let reason_text = request.reason.as_deref().unwrap_or("unit add platoon");
        let updated = tx.groups().update(
            &group_id,
            &GroupUpdate {
                expected_revision: record.revision,
                kind: GroupChangeKind::Update,
                title: None,
                actor: Some(&actor),
                reason: reason_text,
                at,
                affected_ids: &affected,
                evidence_refs: &[],
            },
        )?;

        let group = tx.group(&group_id)?;
        group.insert_unit(&NewGroupUnit {
            unit_id: &request.id,
            kind: UnitKind::Platoon,
            parent_id: Some(&parent.unit_id),
            commander_seat: Some(&requested_lt_seat),
            repo: Some(&repo),
            provider: Some(&provider),
            mode: Some(mode),
            scopes: &[],
            worktree: None,
            reason: request.reason.as_deref(),
            exit_condition: None,
            via_seat: Some(&via),
            request_id: request.request_id.as_deref(),
            temporary: false,
            created_at: at,
            created_by: Some(&actor),
        })?;

        let lt_roster = RosterSeat {
            name: requested_lt_seat.clone(),
            role: Rank::Lieutenant.as_str().to_owned(),
            workspace: Some(repo.clone()),
            workspaces: vec![repo.clone()],
            model: request.model.clone(),
            effort: request.effort.clone(),
            record: Some(request.id.clone()),
            reports_to: Some(superior.to_owned()),
        };
        group
            .roster()
            .upsert_seat(&lt_roster, Some(&request.id), None)?;
        let lt_action = start_action(&group_id, &requested_lt_seat, &provider);
        let mut starts = vec![NewSeatStart {
            seat: &requested_lt_seat,
            action: &lt_action,
        }];
        let sgt_action;
        if let Some((ref squad_id, ref sgt_seat)) = initial_squad {
            group.insert_unit(&NewGroupUnit {
                unit_id: squad_id,
                kind: UnitKind::Squad,
                parent_id: Some(&request.id),
                commander_seat: Some(sgt_seat),
                repo: Some(&repo),
                provider: Some(&provider),
                mode: None,
                scopes: &scopes,
                worktree: request.worktree.as_deref(),
                reason: request.reason.as_deref(),
                exit_condition: None,
                via_seat: Some(&via),
                request_id: None,
                temporary: false,
                created_at: at,
                created_by: Some(&actor),
            })?;
            let sgt_roster = RosterSeat {
                name: sgt_seat.clone(),
                role: Rank::Sergeant.as_str().to_owned(),
                workspace: Some(repo.clone()),
                workspaces: vec![repo.clone()],
                model: None,
                effort: None,
                record: Some(squad_id.clone()),
                reports_to: Some(requested_lt_seat.clone()),
            };
            group
                .roster()
                .upsert_seat(&sgt_roster, Some(squad_id), None)?;
            sgt_action = start_action(&group_id, sgt_seat, &provider);
            starts.push(NewSeatStart {
                seat: sgt_seat,
                action: &sgt_action,
            });
        }
        group.plan_starts(&starts, updated.revision, at)?;
        group.roster().stamp(at, Some(&actor))?;

        add_platoon_to_plan_tx(
            &group,
            PlatoonPlanEntry {
                unit_id: &request.id,
                parent_id: &parent.unit_id,
                repo: &repo,
                provider: &provider,
                mode,
                lt_seat: &requested_lt_seat,
                model: request.model.as_deref(),
                effort: request.effort.as_deref(),
                initial_squad: initial_squad.as_ref(),
                revision: updated.revision,
            },
        )?;

        record_audit(
            &group,
            ctx.actor,
            "unit add",
            &actor,
            session.is_none(),
            &request.id,
            [("kind", AuditInput::Redacted)],
            now,
            start,
        )?;

        Ok((UnitAddOutcome::Created, request.id))
    })?;

    build_unit_addition(&store, &group_id, &unit_id, outcome)
}

fn add_squad(ctx: &Ctx<'_>, request: AddUnitRequest) -> Result<UnitAddition, Error> {
    validate_unit_id(&request.id)?;
    if request.mode.is_some() {
        return Err(Failure::Usage(
            "unexpected_field",
            "unit add squad does not accept `--mode`".to_owned(),
        )
        .into());
    }
    if request.repo.is_some() {
        return Err(Failure::Usage(
            "unexpected_field",
            "unit add squad inherits repository ownership from its parent platoon and does not \
             accept `--repo`"
                .to_owned(),
        )
        .into());
    }
    let parent_id = request
        .parent
        .as_deref()
        .ok_or_else(|| {
            Failure::Usage(
                "missing_parent",
                format!("squad `{}` requires `--parent <platoon>`", request.id),
            )
        })?
        .to_owned();
    let reason = validate_required_text(request.reason.as_deref(), "reason", "missing_reason")?;
    let exit_condition = validate_required_text(
        request.exit_condition.as_deref(),
        "exit-condition",
        "missing_exit_condition",
    )?;
    if request.scopes.is_empty() {
        return Err(Failure::Usage(
            "missing_scope",
            format!(
                "squad `{}` requires at least one disjoint `--scope <path|feature>`",
                request.id
            ),
        )
        .into());
    }
    let scopes = normalize_scopes(&request.scopes)?;
    if let Some(provider) = request.provider.as_deref() {
        validate_provider(&request.id, provider)?;
    }
    if let Some(seat) = request.seat.as_deref() {
        validate_seat_id(seat)?;
    }
    validate_optional_text(request.model.as_deref(), "model")?;
    validate_optional_text(request.effort.as_deref(), "effort")?;
    validate_optional_text(request.worktree.as_deref(), "worktree")?;
    if let Some(req_id) = request.request_id.as_deref() {
        validate_request_id(req_id)?;
    }

    if request.privates.len() > catalog::SQUAD_MAX_PRIVATES {
        return Err(Failure::Refused(
            "squad_member_limit",
            format!(
                "squad `{}` requested {} privates; at most {} concurrent privates are allowed \
                 within the {}-member squad limit",
                request.id,
                request.privates.len(),
                catalog::SQUAD_MAX_PRIVATES,
                catalog::SQUAD_MAX_MEMBERS
            ),
        )
        .into());
    }
    let mut seen_helpers = HashSet::new();
    for helper in &request.privates {
        validate_private_id(&helper.id)?;
        if helper.id == request.id || !seen_helpers.insert(helper.id.as_str()) {
            return Err(Failure::Refused(
                "duplicate_id",
                format!("duplicate private helper id `{}`", helper.id),
            )
            .into());
        }
        if let Some(provider) = helper.provider.as_deref() {
            validate_provider(&helper.id, provider)?;
        }
        validate_optional_text(helper.model.as_deref(), "model")?;
        validate_optional_text(helper.effort.as_deref(), "effort")?;
    }

    let (store, group_id) = resolve_home_group(ctx.env)?;
    let session = composition::known_session(ctx.env)?;
    let now = (ctx.clock)();
    let at = now.unix_timestamp();
    let start = Instant::now();

    let (outcome, unit_id) = store.write(|tx| {
        let record = tx
            .groups()
            .get(&group_id)?
            .ok_or_else(|| Failure::GroupNotFound(group_id.to_string()))?;
        check_assignable(&record)?;
        let group = tx.group(&group_id)?;
        let roster = group.roster().seats()?;
        let actor = authorize_structural(
            session.as_ref(),
            |sess| tx.session_route(sess),
            &group_id,
            &roster,
        )?;
        seed_units_from_plan_tx(&group, at)?;
        let units = group.units()?;
        let all_privates = group.unit_privates(None)?;
        let retired_seats = retired_set_tx(&group)?;

        let platoon = units
            .iter()
            .find(|unit| unit.unit_id == parent_id)
            .ok_or_else(|| {
                Failure::Refused(
                    "unknown_parent",
                    format!("parent platoon `{parent_id}` does not exist in group `{group_id}`"),
                )
            })?
            .clone();
        if platoon.retired_at.is_some() {
            return Err(Failure::Refused(
                "unit_retired",
                format!("parent platoon `{parent_id}` is retired in group `{group_id}`"),
            )
            .into());
        }
        if platoon.kind != UnitKind::Platoon {
            return Err(Failure::Refused(
                "invalid_parent",
                format!(
                    "squad `{}` requires a platoon parent, not `{parent_id}` ({})",
                    request.id,
                    platoon.kind.as_str()
                ),
            )
            .into());
        }
        let lt_seat = platoon.commander_seat.as_deref().ok_or_else(|| {
            Failure::Refused(
                "invalid_parent",
                format!("platoon `{parent_id}` has no lieutenant seat"),
            )
        })?;
        if retired_seats.contains(lt_seat) {
            return Err(Failure::Refused(
                "invalid_parent",
                format!("platoon `{parent_id}` lieutenant `{lt_seat}` is retired"),
            )
            .into());
        }
        let platoon_provider = platoon.provider.as_deref().ok_or_else(|| {
            Failure::Refused(
                "invalid_parent",
                format!("platoon `{parent_id}` has no recorded provider family"),
            )
        })?;
        if let Some(actual) = request.provider.as_deref()
            && actual != platoon_provider
        {
            return Err(Failure::Refused(
                "mixed_platoon_provider",
                format!(
                    "platoon `{parent_id}` uses provider family `{platoon_provider}`, so squad \
                     `{}` cannot use `{actual}`",
                    request.id
                ),
            )
            .into());
        }
        for helper in &request.privates {
            if let Some(actual) = helper.provider.as_deref()
                && actual != platoon_provider
            {
                return Err(Failure::Refused(
                    "mixed_platoon_provider",
                    format!(
                        "platoon `{parent_id}` uses provider family `{platoon_provider}`, so \
                         private helper `{}` cannot use `{actual}`",
                        helper.id
                    ),
                )
                .into());
            }
        }

        let via = resolve_squad_via(
            &units,
            &platoon,
            request.via.as_deref(),
            &retired_seats,
            group_id.as_str(),
        )?;
        let temporary = platoon.mode == Some(PlatoonMode::Defend);

        if let Some(req_id) = request.request_id.as_deref()
            && let Some(existing) = group.unit_by_request_id(req_id)?
        {
            if existing.retired_at.is_some() {
                return Err(Failure::Refused(
                    "unit_retired",
                    format!(
                        "request `{req_id}` belongs to retired unit `{}` and cannot reactivate it",
                        existing.unit_id
                    ),
                )
                .into());
            }
            let existing_privates = group.unit_privates(Some(&existing.unit_id))?;
            if existing.unit_id == request.id
                && existing.kind == UnitKind::Squad
                && squad_matches(
                    &existing,
                    &existing_privates,
                    &parent_id,
                    platoon_provider,
                    &scopes,
                    request.worktree.as_deref(),
                    &reason,
                    &exit_condition,
                    &via,
                    request.seat.as_deref(),
                    request.model.as_deref(),
                    request.effort.as_deref(),
                    &request.privates,
                    &roster,
                )
            {
                return Ok((UnitAddOutcome::Replayed, existing.unit_id));
            }
            return Err(Failure::Refused(
                "unit_conflict",
                format!(
                    "request `{req_id}` is already bound to unit `{}` with a different assignment",
                    existing.unit_id
                ),
            )
            .into());
        }

        if let Some(existing) = units.iter().find(|unit| unit.unit_id == request.id) {
            if existing.retired_at.is_some() {
                return Err(Failure::Refused(
                    "unit_retired",
                    format!(
                        "unit `{}` is retired in group `{group_id}` and cannot be reactivated",
                        existing.unit_id
                    ),
                )
                .into());
            }
            let existing_privates = group.unit_privates(Some(&existing.unit_id))?;
            if existing.kind == UnitKind::Squad
                && existing.request_id.as_deref() == request.request_id.as_deref()
                && squad_matches(
                    existing,
                    &existing_privates,
                    &parent_id,
                    platoon_provider,
                    &scopes,
                    request.worktree.as_deref(),
                    &reason,
                    &exit_condition,
                    &via,
                    request.seat.as_deref(),
                    request.model.as_deref(),
                    request.effort.as_deref(),
                    &request.privates,
                    &roster,
                )
            {
                return Ok((UnitAddOutcome::Replayed, existing.unit_id.clone()));
            }
            return Err(Failure::Refused(
                "unit_conflict",
                format!(
                    "unit `{}` already exists in group `{group_id}` with a different assignment",
                    existing.unit_id
                ),
            )
            .into());
        }

        if all_privates
            .iter()
            .any(|helper| helper.private_id == request.id)
        {
            return Err(Failure::Refused(
                "duplicate_id",
                format!(
                    "identifier `{}` is already used by a private helper",
                    request.id
                ),
            )
            .into());
        }
        if plan_has_advisor(&group, &request.id)? {
            return Err(Failure::Refused(
                "duplicate_id",
                format!("identifier `{}` is already used by an advisor", request.id),
            )
            .into());
        }

        check_disjoint_writers(
            &units,
            &parent_id,
            &request.id,
            &scopes,
            request.worktree.as_deref(),
        )?;

        let sgt_seat = match request.seat.as_deref() {
            Some(explicit) => {
                ensure_seat_available(&group, &roster, &units, explicit)?;
                explicit.to_owned()
            }
            None => allocate_sergeant_seat(&group, &roster, &units, &parent_id)?,
        };

        for helper in &request.privates {
            if units.iter().any(|unit| unit.unit_id == helper.id)
                || all_privates
                    .iter()
                    .any(|existing| existing.private_id == helper.id)
                || roster.iter().any(|seat| seat.name == helper.id)
                || helper.id == sgt_seat
                || plan_has_advisor(&group, &helper.id)?
            {
                return Err(Failure::Refused(
                    "duplicate_id",
                    format!(
                        "private helper identifier `{}` collides with an existing group identifier",
                        helper.id
                    ),
                )
                .into());
            }
        }

        let mut affected = vec![request.id.clone(), sgt_seat.clone()];
        affected.sort_unstable();
        let updated = tx.groups().update(
            &group_id,
            &GroupUpdate {
                expected_revision: record.revision,
                kind: GroupChangeKind::Update,
                title: None,
                actor: Some(&actor),
                reason: &reason,
                at,
                affected_ids: &affected,
                evidence_refs: &[],
            },
        )?;

        let group = tx.group(&group_id)?;
        group.insert_unit(&NewGroupUnit {
            unit_id: &request.id,
            kind: UnitKind::Squad,
            parent_id: Some(&parent_id),
            commander_seat: Some(&sgt_seat),
            repo: platoon.repo.as_deref(),
            provider: Some(platoon_provider),
            mode: None,
            scopes: &scopes,
            worktree: request.worktree.as_deref(),
            reason: Some(&reason),
            exit_condition: Some(&exit_condition),
            via_seat: Some(&via),
            request_id: request.request_id.as_deref(),
            temporary,
            created_at: at,
            created_by: Some(&actor),
        })?;

        for helper in &request.privates {
            group.insert_unit_private(&NewGroupUnitPrivate {
                private_id: &helper.id,
                squad_id: &request.id,
                platoon_id: &parent_id,
                reports_to: &sgt_seat,
                provider: platoon_provider,
                model: helper.model.as_deref(),
                effort: helper.effort.as_deref(),
                created_at: at,
            })?;
        }

        let sgt_roster = RosterSeat {
            name: sgt_seat.clone(),
            role: Rank::Sergeant.as_str().to_owned(),
            workspace: platoon.repo.clone(),
            workspaces: platoon.repo.clone().into_iter().collect(),
            model: request.model.clone(),
            effort: request.effort.clone(),
            record: Some(request.id.clone()),
            reports_to: Some(lt_seat.to_owned()),
        };
        group
            .roster()
            .upsert_seat(&sgt_roster, Some(&request.id), None)?;
        let action = start_action(&group_id, &sgt_seat, platoon_provider);
        group.plan_starts(
            &[NewSeatStart {
                seat: &sgt_seat,
                action: &action,
            }],
            updated.revision,
            at,
        )?;
        group.roster().stamp(at, Some(&actor))?;

        add_squad_to_plan_tx(
            &group,
            &units,
            &request,
            &parent_id,
            platoon_provider,
            &sgt_seat,
            updated.revision,
        )?;

        record_audit(
            &group,
            ctx.actor,
            "unit add",
            &actor,
            session.is_none(),
            &request.id,
            [("kind", AuditInput::Redacted)],
            now,
            start,
        )?;

        Ok((UnitAddOutcome::Created, request.id))
    })?;

    build_unit_addition(&store, &group_id, &unit_id, outcome)
}

fn build_unit_addition(
    store: &HomeStore,
    group_id: &GroupId,
    unit_id: &str,
    outcome: UnitAddOutcome,
) -> Result<UnitAddition, Error> {
    let snapshot = store.read_compat()?;
    let group = snapshot.group(group_id)?;
    let record = group.record();
    let units = group.units()?;
    let unit = units
        .iter()
        .find(|entry| entry.unit_id == unit_id)
        .ok_or_else(|| {
            Failure::Refused(
                "unit_not_found",
                format!("unit `{unit_id}` not found in group `{group_id}`"),
            )
        })?;
    let roster: BTreeMap<String, RosterSeat> = group
        .roster()
        .seats()?
        .into_iter()
        .map(|seat| (seat.name.clone(), seat))
        .collect();
    let seat_states: BTreeMap<String, GroupSeatState> = group
        .seats()
        .list()?
        .into_iter()
        .map(|state| (state.name.clone(), state))
        .collect();
    let starts: BTreeMap<String, SeatStart> = group
        .seat_starts()?
        .into_iter()
        .map(|start| (start.seat.clone(), start))
        .collect();
    let duty = group.pinned_duty()?.map(|pin: PinnedDuty| DutyPin {
        digest: pin.digest,
        source: pin.source,
        pinned_at: rfc3339(pin.pinned_at),
    });

    let provider = unit.provider.clone().unwrap_or_default();
    let commander = unit.commander_seat.clone().unwrap_or_default();
    let commander_rank = catalog::commander_rank(unit.kind).as_str().to_owned();

    let mut unit_seats = Vec::new();
    if let Some(seat) = roster.get(&commander) {
        unit_seats.push(build_seat_summary(
            group_id,
            seat,
            &unit.unit_id,
            &provider,
            seat_states.get(&seat.name),
            starts.get(&seat.name),
        ));
    }

    let mut initial_squad = None;
    let mut reported_scopes = unit.scopes.clone();
    let mut reported_worktree = unit.worktree.clone();
    if unit.kind == UnitKind::Platoon && unit.mode == Some(PlatoonMode::Attack) {
        let expected_squad = format!("{}-squad-1", unit.unit_id);
        if let Some(squad) = units.iter().find(|entry| {
            entry.unit_id == expected_squad
                && entry.parent_id.as_deref() == Some(unit.unit_id.as_str())
                && entry.retired_at.is_none()
        }) {
            initial_squad = Some(squad.unit_id.clone());
            if reported_scopes.is_empty() {
                reported_scopes = squad.scopes.clone();
            }
            if reported_worktree.is_none() {
                reported_worktree = squad.worktree.clone();
            }
            if let Some(sgt_name) = squad.commander_seat.as_deref()
                && let Some(seat) = roster.get(sgt_name)
            {
                unit_seats.push(build_seat_summary(
                    group_id,
                    seat,
                    &squad.unit_id,
                    &provider,
                    seat_states.get(&seat.name),
                    starts.get(&seat.name),
                ));
            }
        }
    }

    let privates: Vec<UnitPrivateSummary> = if unit.kind == UnitKind::Squad {
        group
            .unit_privates(Some(&unit.unit_id))?
            .into_iter()
            .map(private_summary)
            .collect()
    } else {
        Vec::new()
    };

    let member_count = if unit.kind == UnitKind::Squad {
        1 + privates
            .iter()
            .filter(|helper| helper.status == PrivateStatus::Active.as_str())
            .count()
    } else {
        unit_seats.len()
    };
    let seats_added = match outcome {
        UnitAddOutcome::Created => unit_seats.len(),
        UnitAddOutcome::Replayed => 0,
    };

    Ok(UnitAddition {
        outcome,
        group: record.id.to_string(),
        revision: record.revision,
        unit: unit.unit_id.clone(),
        kind: unit.kind.as_str().to_owned(),
        parent: unit.parent_id.clone().unwrap_or_default(),
        repo: unit.repo.clone(),
        provider,
        mode: unit.mode.map(|mode| mode.as_str().to_owned()),
        commander,
        commander_rank,
        initial_squad,
        scopes: reported_scopes,
        worktree: reported_worktree,
        reason: unit.reason.clone(),
        exit_condition: unit.exit_condition.clone(),
        via: unit.via_seat.clone(),
        request_id: unit.request_id.clone(),
        temporary: unit.temporary,
        member_count,
        seats_added,
        seats: unit_seats,
        privates,
        duty,
        grants_authority: false,
        grants_routes: false,
    })
}

fn build_seat_summary(
    group_id: &GroupId,
    seat: &RosterSeat,
    unit_id: &str,
    provider: &str,
    state: Option<&GroupSeatState>,
    start: Option<&SeatStart>,
) -> UnitSeatSummary {
    let bound = state.filter(|entry| entry.retired_at.is_none() && entry.session_id.is_some());
    let joined = bound.is_some();
    let online = bound.zip(start).is_some_and(|(seat_state, start_row)| {
        start_row.state == SeatStartState::Online
            && start_row.session_id == seat_state.session_id
            && start_row.generation == Some(seat_state.generation)
    });
    let start_label = if online {
        "online"
    } else if joined {
        "joined"
    } else {
        start.map_or("planned", |row| row.state.as_str())
    };
    let action = if joined {
        None
    } else {
        Some(start.map_or_else(
            || start_action(group_id, &seat.name, provider),
            |row| row.action.clone(),
        ))
    };
    UnitSeatSummary {
        seat: seat.name.clone(),
        rank: seat.role.clone(),
        unit: unit_id.to_owned(),
        reports_to: seat
            .reports_to
            .clone()
            .unwrap_or_else(|| GENERAL.to_owned()),
        repo: seat.workspace.clone(),
        provider: provider.to_owned(),
        model: seat.model.clone(),
        effort: seat.effort.clone(),
        start: start_label.to_owned(),
        action,
    }
}

pub(super) fn private_summary(record: GroupUnitPrivateRecord) -> UnitPrivateSummary {
    UnitPrivateSummary {
        id: record.private_id,
        squad: record.squad_id,
        platoon: record.platoon_id,
        reports_to: record.reports_to,
        provider: record.provider,
        model: record.model,
        effort: record.effort,
        status: record.status.as_str().to_owned(),
        result_summary: record.result_summary,
        has_seat: false,
    }
}

fn seed_units_from_plan_tx(group: &GroupTx<'_>, now: i64) -> Result<(), Error> {
    if !group.units()?.is_empty() {
        return Ok(());
    }
    let Some(stored) = group.plan()? else {
        return Ok(());
    };
    let decoded = plan::decode_plan(stored.plan.as_bytes()).map_err(|error| {
        Failure::Refused(
            "group_corrupt",
            format!("stored group plan is unreadable: {error}"),
        )
    })?;
    let expanded = plan::validate_plan(&decoded).map_err(|error| {
        Failure::Refused(
            "group_corrupt",
            format!("stored group plan is invalid: {error}"),
        )
    })?;
    let opened_at = group.record().opened_at.min(now);
    let opened_by = group.record().opened_by.as_deref();
    seed_units_from_expanded(group, &expanded, opened_at, opened_by)
}

fn snapshot_units(group: &GroupSnapshot<'_>) -> Result<Vec<GroupUnitRecord>, Error> {
    let stored = group.units()?;
    if !stored.is_empty() {
        return Ok(stored);
    }
    let Some(plan_record) = group.plan()? else {
        return Ok(Vec::new());
    };
    let Ok(decoded) = plan::decode_plan(plan_record.plan.as_bytes()) else {
        return Ok(Vec::new());
    };
    let Ok(expanded) = plan::validate_plan(&decoded) else {
        return Ok(Vec::new());
    };
    let repo_by_unit: BTreeMap<String, String> = expanded
        .units
        .iter()
        .filter_map(|unit| Some((unit.id.clone(), unit.repo.clone()?)))
        .collect();
    Ok(expanded
        .units
        .into_iter()
        .map(|unit| {
            let repo = unit.repo.or_else(|| {
                unit.parent
                    .as_deref()
                    .and_then(|parent| repo_by_unit.get(parent).cloned())
            });
            GroupUnitRecord {
                group_id: group.group_id().clone(),
                unit_id: unit.id,
                kind: unit.kind,
                parent_id: unit.parent,
                commander_seat: unit.commander_seat,
                repo,
                provider: unit.provider,
                mode: unit.mode,
                scopes: Vec::new(),
                worktree: None,
                reason: None,
                exit_condition: None,
                via_seat: None,
                request_id: None,
                temporary: false,
                created_at: group.record().opened_at,
                created_by: group.record().opened_by.clone(),
                retired_at: None,
                retired_by: None,
                retire_reason: None,
                pickup_claims: None,
                pickup_evidence: Vec::new(),
                pickup_worktree: None,
                pickup_helper_results: None,
                pickup_owner: None,
            }
        })
        .collect())
}

fn resolve_platoon_parent<'a>(
    units: &'a [GroupUnitRecord],
    requested: Option<&str>,
    group_id: &str,
) -> Result<&'a GroupUnitRecord, Error> {
    match requested {
        Some(parent_id) => {
            let parent = units
                .iter()
                .find(|unit| unit.unit_id == parent_id)
                .ok_or_else(|| {
                    Failure::Refused(
                        "unknown_parent",
                        format!("parent unit `{parent_id}` does not exist in group `{group_id}`"),
                    )
                })?;
            if parent.retired_at.is_some() {
                return Err(Failure::Refused(
                    "unit_retired",
                    format!("parent unit `{parent_id}` is retired in group `{group_id}`"),
                )
                .into());
            }
            if !matches!(parent.kind, UnitKind::Battalion | UnitKind::Company) {
                return Err(Failure::Refused(
                    "invalid_parent",
                    format!(
                        "platoon parent `{parent_id}` must be a battalion or company, not `{}`",
                        parent.kind.as_str()
                    ),
                )
                .into());
            }
            Ok(parent)
        }
        None => units
            .iter()
            .find(|unit| unit.kind == UnitKind::Battalion && unit.retired_at.is_none())
            .ok_or_else(|| {
                Failure::Refused(
                    "group_unstaffed",
                    format!(
                        "group `{group_id}` has no active battalion; open the group with \
                         `formation --cli-version 2 group add` first"
                    ),
                )
                .into()
            }),
    }
}

fn resolve_platoon_via(
    requested: Option<&str>,
    superior: &str,
    parent_id: &str,
) -> Result<String, Error> {
    match requested {
        Some(via) if via == superior => Ok(via.to_owned()),
        Some(via) => Err(Failure::Refused(
            "invalid_superior",
            format!(
                "parent unit `{parent_id}` is commanded by `{superior}`, not `{via}`; pass \
                 `--via {superior}`"
            ),
        )
        .into()),
        None => Ok(superior.to_owned()),
    }
}

fn resolve_squad_via(
    units: &[GroupUnitRecord],
    platoon: &GroupUnitRecord,
    requested: Option<&str>,
    retired_seats: &BTreeSet<String>,
    group_id: &str,
) -> Result<String, Error> {
    let parent_id = platoon.parent_id.as_deref().ok_or_else(|| {
        Failure::Refused(
            "invalid_parent",
            format!(
                "platoon `{}` in group `{group_id}` has no superior unit",
                platoon.unit_id
            ),
        )
    })?;
    let parent = units
        .iter()
        .find(|unit| unit.unit_id == parent_id && unit.retired_at.is_none())
        .ok_or_else(|| {
            Failure::Refused(
                "invalid_parent",
                format!(
                    "platoon `{}` superior unit `{parent_id}` is not active in group `{group_id}`",
                    platoon.unit_id
                ),
            )
        })?;
    let superior = parent.commander_seat.as_deref().ok_or_else(|| {
        Failure::Refused(
            "invalid_parent",
            format!("superior unit `{parent_id}` has no commander seat"),
        )
    })?;
    if retired_seats.contains(superior) {
        return Err(Failure::Refused(
            "invalid_superior",
            format!("superior seat `{superior}` is retired in group `{group_id}`"),
        )
        .into());
    }
    match (parent.kind, requested) {
        (UnitKind::Company, None) => Err(Failure::Refused(
            "superior_required",
            format!(
                "platoon `{}` reports to company `{}` (`{superior}`); pass `--via {superior}` to \
                 record consolidation through the current superior",
                platoon.unit_id, parent.unit_id
            ),
        )
        .into()),
        (_, Some(via)) if via != superior => Err(Failure::Refused(
            "invalid_superior",
            format!(
                "platoon `{}` currently reports to `{superior}`, not `{via}`; pass `--via \
                 {superior}`",
                platoon.unit_id
            ),
        )
        .into()),
        (_, Some(via)) => Ok(via.to_owned()),
        (UnitKind::Battalion, None) => Ok(superior.to_owned()),
        (other, None) => Err(Failure::Refused(
            "invalid_parent",
            format!(
                "platoon `{}` has unsupported parent kind `{}`",
                platoon.unit_id,
                other.as_str()
            ),
        )
        .into()),
    }
}

fn check_disjoint_writers(
    units: &[GroupUnitRecord],
    platoon_id: &str,
    new_squad: &str,
    scopes: &[String],
    worktree: Option<&str>,
) -> Result<(), Error> {
    for other in units.iter().filter(|unit| {
        unit.kind == UnitKind::Squad
            && unit.parent_id.as_deref() == Some(platoon_id)
            && unit.retired_at.is_none()
            && unit.unit_id != new_squad
    }) {
        for proposed in scopes {
            for existing in &other.scopes {
                if scopes_overlap(proposed, existing) {
                    return Err(Failure::Refused(
                        "overlapping_scope",
                        format!(
                            "squad `{new_squad}` scope `{proposed}` overlaps active squad `{}` \
                             scope `{existing}` in platoon `{platoon_id}`; assign a disjoint write \
                             scope",
                            other.unit_id
                        ),
                    )
                    .into());
                }
            }
        }
        if let (Some(proposed_wt), Some(existing_wt)) = (worktree, other.worktree.as_deref())
            && proposed_wt == existing_wt
        {
            return Err(Failure::Refused(
                "overlapping_scope",
                format!(
                    "squad `{new_squad}` worktree `{proposed_wt}` is already owned by active \
                     squad `{}` in platoon `{platoon_id}`",
                    other.unit_id
                ),
            )
            .into());
        }
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "matches every normalized platoon parameter to verify idempotent replay"
)]
fn platoon_matches(
    existing: &GroupUnitRecord,
    units: &[GroupUnitRecord],
    parent_id: &str,
    repo: &str,
    provider: &str,
    mode: PlatoonMode,
    lt_seat: &str,
    scopes: &[String],
    request: &AddUnitRequest,
    via: &str,
    roster: &[RosterSeat],
) -> bool {
    let roster_seat = roster.iter().find(|seat| seat.name == lt_seat);
    let initial_squad_matches = if mode == PlatoonMode::Attack {
        let squad_id = format!("{}-squad-1", existing.unit_id);
        units
            .iter()
            .find(|unit| unit.unit_id == squad_id && unit.retired_at.is_none())
            .is_some_and(|squad| {
                squad.scopes == scopes && squad.worktree.as_deref() == request.worktree.as_deref()
            })
    } else {
        true
    };
    existing.parent_id.as_deref() == Some(parent_id)
        && existing.repo.as_deref() == Some(repo)
        && existing.provider.as_deref() == Some(provider)
        && existing.mode == Some(mode)
        && existing.commander_seat.as_deref() == Some(lt_seat)
        && existing.reason.as_deref() == request.reason.as_deref()
        && existing.via_seat.as_deref() == Some(via)
        && initial_squad_matches
        && roster_seat.is_some_and(|seat| {
            seat.model.as_deref() == request.model.as_deref()
                && seat.effort.as_deref() == request.effort.as_deref()
        })
}

#[expect(
    clippy::too_many_arguments,
    reason = "matches every normalized squad reinforcement parameter to verify idempotent replay"
)]
fn squad_matches(
    existing: &GroupUnitRecord,
    existing_privates: &[GroupUnitPrivateRecord],
    parent_id: &str,
    provider: &str,
    scopes: &[String],
    worktree: Option<&str>,
    reason: &str,
    exit_condition: &str,
    via: &str,
    seat_override: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    privates: &[PrivateHelperSpec],
    roster: &[RosterSeat],
) -> bool {
    if let Some(expected_seat) = seat_override
        && existing.commander_seat.as_deref() != Some(expected_seat)
    {
        return false;
    }
    let roster_seat = existing
        .commander_seat
        .as_deref()
        .and_then(|name| roster.iter().find(|seat| seat.name == name));
    if !roster_seat
        .is_some_and(|seat| seat.model.as_deref() == model && seat.effort.as_deref() == effort)
    {
        return false;
    }
    if existing_privates.len() != privates.len() {
        return false;
    }
    let existing_by_id: BTreeMap<&str, &GroupUnitPrivateRecord> = existing_privates
        .iter()
        .map(|helper| (helper.private_id.as_str(), helper))
        .collect();
    for spec in privates {
        let Some(stored) = existing_by_id.get(spec.id.as_str()) else {
            return false;
        };
        if stored.provider != spec.provider.as_deref().unwrap_or(provider)
            || stored.model.as_deref() != spec.model.as_deref()
            || stored.effort.as_deref() != spec.effort.as_deref()
        {
            return false;
        }
    }
    existing.parent_id.as_deref() == Some(parent_id)
        && existing.provider.as_deref() == Some(provider)
        && existing.scopes == scopes
        && existing.worktree.as_deref() == worktree
        && existing.reason.as_deref() == Some(reason)
        && existing.exit_condition.as_deref() == Some(exit_condition)
        && existing.via_seat.as_deref() == Some(via)
}

fn ensure_seat_available(
    group: &GroupTx<'_>,
    roster: &[RosterSeat],
    units: &[GroupUnitRecord],
    seat_name: &str,
) -> Result<(), Error> {
    if let Some(state) = group.seats().get(seat_name)? {
        if state.retired_at.is_some() {
            return Err(Failure::Refused(
                "seat_retired",
                format!("seat `{seat_name}` is retired and cannot be reused"),
            )
            .into());
        }
        return Err(Failure::Refused(
            "duplicate_id",
            format!("seat `{seat_name}` already exists in this group"),
        )
        .into());
    }
    if roster.iter().any(|seat| seat.name == seat_name)
        || units
            .iter()
            .any(|unit| unit.commander_seat.as_deref() == Some(seat_name))
    {
        return Err(Failure::Refused(
            "duplicate_id",
            format!("seat `{seat_name}` already exists on this group's roster"),
        )
        .into());
    }
    Ok(())
}

fn allocate_sergeant_seat(
    group: &GroupTx<'_>,
    roster: &[RosterSeat],
    units: &[GroupUnitRecord],
    platoon_id: &str,
) -> Result<String, Error> {
    let mut used: HashSet<String> = roster.iter().map(|seat| seat.name.clone()).collect();
    used.extend(group.seats().all_names()?);
    used.extend(group.seat_starts()?.into_iter().map(|start| start.seat));
    used.extend(units.iter().filter_map(|unit| unit.commander_seat.clone()));

    for index in 1usize..=10_000 {
        let candidate = format!("{platoon_id}-sgt-{index}");
        if !used.contains(&candidate) {
            validate_seat_id(&candidate)?;
            return Ok(candidate);
        }
    }
    Err(Failure::Refused(
        "seat_allocation_failed",
        format!("could not allocate a free sergeant seat under platoon `{platoon_id}`"),
    )
    .into())
}

fn plan_retirement(
    units: &[GroupUnitRecord],
    target: &GroupUnitRecord,
    group_id: &str,
) -> Result<(Vec<GroupUnitRecord>, Option<String>), Error> {
    match target.kind {
        UnitKind::Squad => {
            let parent_id = target.parent_id.as_deref().ok_or_else(|| {
                Failure::Refused(
                    "invalid_parent",
                    format!("squad `{}` has no parent platoon", target.unit_id),
                )
            })?;
            let platoon = units
                .iter()
                .find(|unit| unit.unit_id == parent_id)
                .ok_or_else(|| {
                    Failure::Refused(
                        "unknown_parent",
                        format!("parent platoon `{parent_id}` not found in group `{group_id}`"),
                    )
                })?;
            if platoon.mode == Some(PlatoonMode::Attack) && platoon.retired_at.is_none() {
                let active_squads = units
                    .iter()
                    .filter(|unit| {
                        unit.kind == UnitKind::Squad
                            && unit.parent_id.as_deref() == Some(parent_id)
                            && unit.retired_at.is_none()
                    })
                    .count();
                if active_squads <= 1 {
                    return Err(Failure::Refused(
                        "last_attack_squad",
                        format!(
                            "cannot retire the last required squad `{}` of attack platoon \
                             `{parent_id}`; retire the platoon or switch it to defend mode first",
                            target.unit_id
                        ),
                    )
                    .into());
                }
            }
            Ok((vec![target.clone()], platoon.commander_seat.clone()))
        }
        UnitKind::Platoon => {
            let parent_id = target.parent_id.as_deref().ok_or_else(|| {
                Failure::Refused(
                    "invalid_parent",
                    format!("platoon `{}` has no parent unit", target.unit_id),
                )
            })?;
            let parent = units
                .iter()
                .find(|unit| unit.unit_id == parent_id)
                .ok_or_else(|| {
                    Failure::Refused(
                        "unknown_parent",
                        format!("parent unit `{parent_id}` not found in group `{group_id}`"),
                    )
                })?;
            if parent.kind == UnitKind::Company && parent.retired_at.is_none() {
                let remaining = units
                    .iter()
                    .filter(|unit| {
                        unit.kind == UnitKind::Platoon
                            && unit.parent_id.as_deref() == Some(parent_id)
                            && unit.retired_at.is_none()
                            && unit.unit_id != target.unit_id
                    })
                    .count();
                if remaining < catalog::COMPANY_MIN_PLATOONS {
                    return Err(Failure::Refused(
                        "company_platoon_limit",
                        format!(
                            "cannot retire the last platoon `{}` in active company `{parent_id}`",
                            target.unit_id
                        ),
                    )
                    .into());
                }
            }
            let active_squads: Vec<GroupUnitRecord> = units
                .iter()
                .filter(|unit| {
                    unit.kind == UnitKind::Squad
                        && unit.parent_id.as_deref() == Some(target.unit_id.as_str())
                        && unit.retired_at.is_none()
                })
                .cloned()
                .collect();
            let mut order = Vec::new();
            match (target.mode, active_squads.len()) {
                (_, 0) => {}
                (Some(PlatoonMode::Attack), 1) => {
                    order.push(active_squads[0].clone());
                }
                _ => {
                    let names: Vec<&str> = active_squads
                        .iter()
                        .map(|unit| unit.unit_id.as_str())
                        .collect();
                    return Err(Failure::Refused(
                        "active_child_units",
                        format!(
                            "retire active squad(s) ({}) before retiring platoon `{}`",
                            names.join(", "),
                            target.unit_id
                        ),
                    )
                    .into());
                }
            }
            order.push(target.clone());
            Ok((order, parent.commander_seat.clone()))
        }
        other @ (UnitKind::ArmyGroup | UnitKind::Battalion | UnitKind::Company) => {
            Err(Failure::Usage(
                "unsupported_unit_kind",
                format!("unit retire does not support kind `{}`", other.as_str()),
            )
            .into())
        }
    }
}

fn resolve_pickup_owner(
    requested: Option<&str>,
    default_owner: Option<&str>,
    roster: &[RosterSeat],
    retired_seats: &BTreeSet<String>,
    retiring_seats: &HashSet<&str>,
) -> Result<String, Error> {
    let owner = requested
        .or(default_owner)
        .ok_or_else(|| {
            Failure::Refused(
                "invalid_pickup_owner",
                "no active superior seat is available for pickup; pass `--pickup-by <seat>`"
                    .to_owned(),
            )
        })?
        .trim();
    if owner.is_empty() {
        return Err(Failure::Usage(
            "invalid_pickup_owner",
            "`--pickup-by` must name an active accepting seat".to_owned(),
        )
        .into());
    }
    if owner == GENERAL {
        return Ok(GENERAL.to_owned());
    }
    if retiring_seats.contains(owner) {
        return Err(Failure::Refused(
            "invalid_pickup_owner",
            format!("retiring seat `{owner}` cannot accept its own handoff pickup"),
        )
        .into());
    }
    if !roster.iter().any(|seat| seat.name == owner) || retired_seats.contains(owner) {
        return Err(Failure::Refused(
            "invalid_pickup_owner",
            format!("pickup owner `{owner}` must be an active seat on this group's roster"),
        )
        .into());
    }
    Ok(owner.to_owned())
}

fn verify_artifact_evidence(group: &GroupTx<'_>, evidence: &[String]) -> Result<(), Error> {
    for item in evidence {
        if item.starts_with("art-") {
            let id = ArtifactId::try_new(item.as_str()).map_err(|error| {
                Failure::Usage("invalid_artifact_id", format!("{item:?}: {error}"))
            })?;
            let record = group.artifacts().get(&id)?.ok_or_else(|| {
                Failure::Refused(
                    "artifact_not_found",
                    format!(
                        "evidence artifact `{item}` does not exist in group `{}`",
                        group.group_id()
                    ),
                )
            })?;
            if record.status != ArtifactStatus::Ready {
                return Err(Failure::Refused(
                    "artifact_not_ready",
                    format!(
                        "evidence artifact `{item}` is `{}` and not ready for pickup",
                        record.status.as_str()
                    ),
                )
                .into());
            }
        }
    }
    Ok(())
}

fn add_platoon_to_plan_tx(group: &GroupTx<'_>, entry: PlatoonPlanEntry<'_>) -> Result<(), Error> {
    let Some(stored) = group.plan()? else {
        return Ok(());
    };
    let mut plan = plan::decode_plan(stored.plan.as_bytes()).map_err(|error| {
        Failure::Refused(
            "group_corrupt",
            format!("stored group plan is unreadable: {error}"),
        )
    })?;
    plan.units.push(PlanUnit {
        id: entry.unit_id.to_owned(),
        kind: UnitKind::Platoon,
        parent: Some(entry.parent_id.to_owned()),
        repo: Some(entry.repo.to_owned()),
        provider: Some(entry.provider.to_owned()),
        mode: Some(entry.mode),
        seat: Some(entry.lt_seat.to_owned()),
        model: entry.model.map(str::to_owned),
        effort: entry.effort.map(str::to_owned),
        privates: Vec::new(),
    });
    if let Some((squad_id, sgt_seat)) = entry.initial_squad {
        plan.units.push(PlanUnit {
            id: squad_id.clone(),
            kind: UnitKind::Squad,
            parent: Some(entry.unit_id.to_owned()),
            repo: None,
            provider: Some(entry.provider.to_owned()),
            mode: None,
            seat: Some(sgt_seat.clone()),
            model: None,
            effort: None,
            privates: Vec::new(),
        });
    }
    commit_plan_tx(group, &plan, entry.revision)
}

fn add_squad_to_plan_tx(
    group: &GroupTx<'_>,
    units: &[GroupUnitRecord],
    request: &AddUnitRequest,
    parent_id: &str,
    provider: &str,
    sgt_seat: &str,
    revision: u64,
) -> Result<(), Error> {
    let Some(stored) = group.plan()? else {
        return Ok(());
    };
    let mut plan = plan::decode_plan(stored.plan.as_bytes()).map_err(|error| {
        Failure::Refused(
            "group_corrupt",
            format!("stored group plan is unreadable: {error}"),
        )
    })?;
    // Materialize any implicit initial squad of this platoon before adding another explicit squad
    // so `plan::validate_plan` preserves every existing squad's seat ID verbatim.
    for existing in units.iter().filter(|unit| {
        unit.kind == UnitKind::Squad
            && unit.parent_id.as_deref() == Some(parent_id)
            && unit.retired_at.is_none()
    }) {
        if !plan.units.iter().any(|node| node.id == existing.unit_id) {
            let existing_privates: Vec<PlanPrivate> = group
                .unit_privates(Some(&existing.unit_id))?
                .into_iter()
                .filter(|helper| helper.status == PrivateStatus::Active)
                .map(|helper| PlanPrivate {
                    id: helper.private_id,
                    provider: Some(helper.provider),
                    model: helper.model,
                    effort: helper.effort,
                })
                .collect();
            plan.units.push(PlanUnit {
                id: existing.unit_id.clone(),
                kind: UnitKind::Squad,
                parent: Some(parent_id.to_owned()),
                repo: None,
                provider: existing.provider.clone(),
                mode: None,
                seat: existing.commander_seat.clone(),
                model: None,
                effort: None,
                privates: existing_privates,
            });
        }
    }
    let privates: Vec<PlanPrivate> = request
        .privates
        .iter()
        .map(|helper| PlanPrivate {
            id: helper.id.clone(),
            provider: Some(
                helper
                    .provider
                    .clone()
                    .unwrap_or_else(|| provider.to_owned()),
            ),
            model: helper.model.clone(),
            effort: helper.effort.clone(),
        })
        .collect();
    plan.units.push(PlanUnit {
        id: request.id.clone(),
        kind: UnitKind::Squad,
        parent: Some(parent_id.to_owned()),
        repo: None,
        provider: Some(provider.to_owned()),
        mode: None,
        seat: Some(sgt_seat.to_owned()),
        model: request.model.clone(),
        effort: request.effort.clone(),
        privates,
    });
    commit_plan_tx(group, &plan, revision)
}

fn remove_units_from_plan_tx(
    group: &GroupTx<'_>,
    retired_ids: &[String],
    revision: u64,
) -> Result<(), Error> {
    let Some(stored) = group.plan()? else {
        return Ok(());
    };
    let mut plan = plan::decode_plan(stored.plan.as_bytes()).map_err(|error| {
        Failure::Refused(
            "group_corrupt",
            format!("stored group plan is unreadable: {error}"),
        )
    })?;
    let removed: HashSet<&str> = retired_ids.iter().map(String::as_str).collect();
    plan.units
        .retain(|unit| !removed.contains(unit.id.as_str()));
    commit_plan_tx(group, &plan, revision)
}

fn commit_plan_tx(group: &GroupTx<'_>, plan: &PlatoonPlan, revision: u64) -> Result<(), Error> {
    let _ = plan::validate_plan(plan).map_err(super::plan_error)?;
    let canonical = serde_json::to_string(plan).unwrap_or_default();
    let digest = duty::digest(canonical.as_bytes());
    group.replace_plan(&digest, &canonical, revision)
}

fn plan_has_advisor(group: &GroupTx<'_>, id: &str) -> Result<bool, Error> {
    let Some(stored) = group.plan()? else {
        return Ok(false);
    };
    let Ok(decoded) = plan::decode_plan(stored.plan.as_bytes()) else {
        return Ok(false);
    };
    Ok(decoded.advisors.iter().any(|advisor| advisor.id == id))
}

fn find_unit<'a>(
    units: &'a [GroupUnitRecord],
    unit_id: &str,
    group_id: &str,
) -> Result<&'a GroupUnitRecord, Error> {
    units
        .iter()
        .find(|unit| unit.unit_id == unit_id)
        .ok_or_else(|| {
            Failure::Refused(
                "unit_not_found",
                format!("unit `{unit_id}` does not exist in group `{group_id}`"),
            )
            .into()
        })
}

fn check_unit_kind(unit: &GroupUnitRecord, expected: UnitManageKind) -> Result<(), Error> {
    if unit.kind != expected.unit_kind() {
        return Err(Failure::Refused(
            "unit_kind_mismatch",
            format!(
                "unit `{}` is a `{}`, not a `{}`",
                unit.unit_id,
                unit.kind.as_str(),
                expected.as_str()
            ),
        )
        .into());
    }
    Ok(())
}

fn occupied_obligations(
    group: &GroupTx<'_>,
    roster: &[RosterSeat],
    seat: &str,
    retiring_seats: &HashSet<&str>,
    retired: &BTreeSet<String>,
    now: i64,
) -> Result<Vec<String>, Error> {
    let mut blockers = Vec::new();

    let active_reports: Vec<&str> = roster
        .iter()
        .filter(|entry| {
            entry.name != seat
                && entry.reports_to.as_deref() == Some(seat)
                && !retired.contains(&entry.name)
                && !retiring_seats.contains(entry.name.as_str())
        })
        .map(|entry| entry.name.as_str())
        .collect();
    if !active_reports.is_empty() {
        blockers.push(format!(
            "active direct reports: {}",
            active_reports.join(", ")
        ));
    }

    let open_requests: Vec<String> = group
        .requests()
        .list()?
        .into_iter()
        .filter(|req| match &req.state {
            RequestState::Open { holder } => holder.as_deref() == Some(seat) || req.asker == seat,
            RequestState::Settled(_) => false,
        })
        .map(|req| req.id)
        .collect();
    if !open_requests.is_empty() {
        blockers.push(format!("open requests: {}", open_requests.join(", ")));
    }

    let watches: Vec<String> = group
        .watch()
        .list()?
        .into_iter()
        .filter(|watch| watch.recipient == seat)
        .map(|watch| watch.name)
        .collect();
    if !watches.is_empty() {
        blockers.push(format!("watches targeting seat: {}", watches.join(", ")));
    }

    let lease = group.watch().readers(now)?;
    if lease
        .reader
        .as_ref()
        .is_some_and(|reader| reader.seat == seat && reader.expires_at > now)
    {
        blockers.push("active watch reader lease".to_owned());
    }
    if lease
        .standbys
        .iter()
        .any(|standby| standby.seat == seat && standby.expires_at > now)
    {
        blockers.push("active watch standby lease".to_owned());
    }

    Ok(blockers)
}

fn retired_set_tx(group: &GroupTx<'_>) -> Result<BTreeSet<String>, Error> {
    let all = group.seats().all_names()?;
    let active: HashSet<String> = group.seats().all_active_names()?.into_iter().collect();
    Ok(all
        .into_iter()
        .filter(|name| !active.contains(name))
        .collect())
}

fn resolve_home_group(env: &crate::Env) -> Result<(HomeStore, GroupId), Error> {
    match composition::resolve_read_target(env)? {
        ReadTarget::Path(_) => Err(Failure::Usage(
            "invalid_group_id",
            "v2 unit commands require a group ID in formation.sqlite3, not a directory path"
                .to_owned(),
        )
        .into()),
        ReadTarget::Named(name) => {
            let id = GroupId::try_new(name)
                .map_err(|error| Failure::Usage("invalid_group_id", error.to_string()))?;
            if let Some(store) = composition::open_existing_home_store(env)?
                && store.read_compat()?.groups().get(&id)?.is_some()
            {
                return Ok((store, id));
            }
            if composition::legacy_room_exists(env, id.as_str())? {
                return Err(Failure::Refused(
                    "legacy_writer",
                    format!(
                        "`{id}` is a legacy room; it stays on its existing v1 writer until it \
                         closes"
                    ),
                )
                .into());
            }
            Err(Failure::GroupNotFound(id.to_string()).into())
        }
        ReadTarget::SoleActive => {
            let Some(store) = composition::open_existing_home_store(env)? else {
                return Err(Failure::Refused(
                    "room_required",
                    "group required: no group is active".to_owned(),
                )
                .into());
            };
            let records = store.read_compat()?.groups().list()?;
            let mut active: Vec<GroupId> = records
                .into_iter()
                .filter(|record| !matches!(record.lifecycle, GroupLifecycle::Closed(_)))
                .map(|record| record.id)
                .collect();
            active.sort_unstable_by(|left, right| left.as_str().cmp(right.as_str()));
            match active.len() {
                0 => Err(Failure::Refused(
                    "room_required",
                    "group required: no group is active".to_owned(),
                )
                .into()),
                1 => Ok((store, active.remove(0))),
                _ => {
                    let names: Vec<&str> = active.iter().map(GroupId::as_str).collect();
                    Err(Failure::Refused(
                        "room_required",
                        format!(
                            "group required: multiple groups are active: {}; pass --group <id>",
                            names.join(", ")
                        ),
                    )
                    .into())
                }
            }
        }
    }
}

fn check_assignable(record: &GroupRecord) -> Result<(), Error> {
    match record.lifecycle {
        GroupLifecycle::Active => Ok(()),
        GroupLifecycle::Suspended(_) => Err(Failure::Refused(
            "group_state",
            format!(
                "group `{}` is suspended and takes no new unit assignments",
                record.id
            ),
        )
        .into()),
        GroupLifecycle::Closed(_) => {
            Err(Failure::Refused("group_state", format!("group `{}` is closed", record.id)).into())
        }
    }
}

pub(super) fn authorize_structural(
    session: Option<&SessionId>,
    route: impl FnOnce(&SessionId) -> Result<Option<GroupSeatState>, Error>,
    group_id: &GroupId,
    roster: &[RosterSeat],
) -> Result<String, Error> {
    let Some(session) = session else {
        return Ok(GENERAL.to_owned());
    };
    let Some(bound) = route(session)? else {
        return Err(Failure::Refused(
            "unauthorized_session",
            "session is not bound to an active seat".to_owned(),
        )
        .into());
    };
    let is_colonel = bound.group_id == *group_id
        && roster
            .iter()
            .any(|entry| entry.name == bound.name && entry.role == Rank::Colonel.as_str());
    if is_colonel {
        return Ok(bound.name);
    }
    Err(Failure::Refused(
        "colonel_required",
        format!(
            "this session holds seat `{}` in group `{}`; only the colonel or the general changes \
             units in group `{group_id}`",
            bound.name, bound.group_id
        ),
    )
    .into())
}

fn validate_unit_id(unit: &str) -> Result<(), Error> {
    if catalog::is_reserved_id(unit) {
        return Err(Failure::Usage(
            "reserved_id",
            format!("unit ID `{unit}` is reserved and cannot be used for a deployed instance"),
        )
        .into());
    }
    if !formation_store::contract::bounded_identifier(unit) {
        return Err(Failure::Usage(
            "invalid_identifier",
            format!(
                "invalid unit ID {unit:?} (use 1-{} ASCII letters, digits, hyphens or underscores)",
                formation_store::contract::MAX_IDENTIFIER_LEN
            ),
        )
        .into());
    }
    Ok(())
}

fn validate_seat_id(seat: &str) -> Result<(), Error> {
    if seat == Rank::Private.as_str() {
        return Err(Failure::Refused(
            "private_no_seat",
            "private subagents hold no Formation seat, mailbox, grant or independent assignment"
                .to_owned(),
        )
        .into());
    }
    if catalog::is_reserved_id(seat) || Rank::from_wire(seat).is_some() {
        return Err(Failure::Usage(
            "reserved_id",
            format!("seat ID `{seat}` is reserved; use a stable instance ID such as `orbit-sgt-2`"),
        )
        .into());
    }
    if !formation_store::contract::bounded_identifier(seat) {
        return Err(Failure::Usage(
            "invalid_identifier",
            format!(
                "invalid seat ID {seat:?} (use 1-{} ASCII letters, digits, hyphens or underscores)",
                formation_store::contract::MAX_IDENTIFIER_LEN
            ),
        )
        .into());
    }
    Ok(())
}

fn validate_private_id(id: &str) -> Result<(), Error> {
    if catalog::is_reserved_id(id) || Rank::from_wire(id).is_some() {
        return Err(Failure::Usage(
            "reserved_id",
            format!("private helper ID `{id}` is reserved; choose a distinct helper identifier"),
        )
        .into());
    }
    if !formation_store::contract::bounded_identifier(id) {
        return Err(Failure::Usage(
            "invalid_identifier",
            format!(
                "invalid private helper ID {id:?} (use 1-{} ASCII letters, digits, hyphens or \
                 underscores)",
                formation_store::contract::MAX_IDENTIFIER_LEN
            ),
        )
        .into());
    }
    Ok(())
}

fn validate_provider(owner: &str, provider: &str) -> Result<(), Error> {
    if !formation_store::contract::bounded_identifier(provider)
        || provider.bytes().any(|byte| byte.is_ascii_uppercase())
    {
        return Err(Failure::Usage(
            "invalid_provider",
            format!(
                "{owner:?} has invalid provider family {provider:?} (use lowercase ASCII letters, \
                 digits, hyphens or underscores)"
            ),
        )
        .into());
    }
    Ok(())
}

fn validate_request_id(request_id: &str) -> Result<(), Error> {
    if !formation_store::contract::bounded_identifier(request_id) {
        return Err(Failure::Usage(
            "invalid_identifier",
            format!(
                "invalid request ID {request_id:?} (use 1-{} ASCII letters, digits, hyphens or \
                 underscores)",
                formation_store::contract::MAX_IDENTIFIER_LEN
            ),
        )
        .into());
    }
    Ok(())
}

fn validate_required_text(
    value: Option<&str>,
    field: &str,
    missing_code: &'static str,
) -> Result<String, Error> {
    let Some(raw) = value else {
        return Err(Failure::Usage(missing_code, format!("`--{field}` is required")).into());
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || raw.chars().any(char::is_control) {
        return Err(Failure::Usage(
            "invalid_text",
            format!("field `{field}` must be non-empty single-line text"),
        )
        .into());
    }
    Ok(trimmed.to_owned())
}

fn validate_optional_text(value: Option<&str>, field: &str) -> Result<(), Error> {
    let Some(raw) = value else {
        return Ok(());
    };
    if raw.trim().is_empty() || raw.chars().any(char::is_control) {
        return Err(Failure::Usage(
            "invalid_text",
            format!("field `{field}` must be non-empty single-line text"),
        )
        .into());
    }
    Ok(())
}

fn normalize_scopes(raw_scopes: &[String]) -> Result<Vec<String>, Error> {
    let mut normalized = Vec::with_capacity(raw_scopes.len());
    for raw in raw_scopes {
        let scope = normalize_scope(raw)?;
        if !normalized.iter().any(|existing| existing == &scope) {
            normalized.push(scope);
        }
    }
    Ok(normalized)
}

fn validate_pickup_text(
    value: Option<&str>,
    field: &str,
    reject_none: bool,
) -> Result<String, Error> {
    let Some(raw) = value else {
        return Err(Failure::Refused(
            "pickup_required",
            format!("confirmed retirement requires `--{field} <text>` documenting pickup"),
        )
        .into());
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || raw.chars().any(char::is_control) {
        return Err(Failure::Usage(
            "invalid_text",
            format!("field `{field}` must be non-empty single-line text"),
        )
        .into());
    }
    if indicates_abandonment(trimmed) || (reject_none && is_empty_helper_pickup(trimmed)) {
        return Err(Failure::Refused(
            "retirement_abandonment",
            format!(
                "refusing retirement with abandoned or uncollected `{field}` ({trimmed:?}); \
                 complete pickup before retiring"
            ),
        )
        .into());
    }
    Ok(trimmed.to_owned())
}

fn validate_pickup_evidence(items: &[String]) -> Result<Vec<String>, Error> {
    if items.is_empty() {
        return Err(Failure::Refused(
            "pickup_required",
            "confirmed retirement requires at least one `--evidence <ref>`".to_owned(),
        )
        .into());
    }
    let mut collected = Vec::with_capacity(items.len());
    for raw in items {
        let value = validate_pickup_text(Some(raw.as_str()), "evidence", true)?;
        if !collected.iter().any(|existing| existing == &value) {
            collected.push(value);
        }
    }
    Ok(collected)
}

fn indicates_abandonment(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let tokens = tokens_for_negation(tokenize_pickup(&lower));

    let is_negator = |token: &str| {
        matches!(
            token,
            "0" | "never"
                | "neither"
                | "no"
                | "nobody"
                | "none"
                | "nor"
                | "not"
                | "nothing"
                | "zero"
        )
    };
    // A negator covers only the previous four tokens of the same clause. Inside
    // a coordinated list, the window restarts at each list comma, so one
    // negator reaches every item of the list.
    let is_negated = |index: usize| {
        let mut words = 0;
        for slot in tokens[..index].iter().rev() {
            match slot {
                None => return false,
                Some(token) if token == LIST_COMMA => words = 0,
                Some(token) if token == "but" || token == "however" => return false,
                Some(token) if is_negator(token) => return true,
                Some(_) => {
                    words += 1;
                    if words >= 4 {
                        return false;
                    }
                }
            }
        }
        false
    };

    for index in 0..tokens.len() {
        let Some(token) = &tokens[index] else {
            continue;
        };
        if is_abandonment_word(token) && !is_negated(index) {
            return true;
        }
        for phrase in abandonment_phrases() {
            let mut cursor = index;
            let matches_phrase = phrase.iter().all(|word| {
                while tokens[cursor..]
                    .first()
                    .is_some_and(|slot| slot.as_deref() == Some(LIST_COMMA))
                {
                    cursor += 1;
                }
                let hit = tokens
                    .get(cursor)
                    .is_some_and(|slot| slot.as_deref() == Some(*word));
                cursor += 1;
                hit
            });
            if matches_phrase && !is_negated(index) {
                return true;
            }
        }
    }
    false
}

fn is_abandonment_word(token: &str) -> bool {
    matches!(
        token,
        "abandon"
            | "abandoned"
            | "abandoning"
            | "abandons"
            | "unclaimed"
            | "dropped"
            | "lost"
            | "discarded"
            | "unverified"
            | "skipped"
            | "pending"
            | "unresolved"
            | "unfinished"
            | "dirty"
            | "missing"
    )
}

fn abandonment_phrases() -> &'static [&'static [&'static str]] {
    &[
        &["left", "behind"],
        &["not", "collected"],
        &["not", "verified"],
        &["not", "picked", "up"],
        &["still", "open"],
        &["still", "active"],
    ]
}

fn tokenize_pickup(lower: &str) -> Vec<PickupToken> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in lower.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            current.push(ch);
        } else {
            if !current.is_empty() {
                tokens.push(PickupToken::Word(std::mem::take(&mut current)));
            }
            if ch == ',' {
                tokens.push(PickupToken::Comma);
            } else if matches!(ch, '.' | ';' | ':' | '!' | '?') {
                tokens.push(PickupToken::Boundary);
            }
        }
    }
    if !current.is_empty() {
        tokens.push(PickupToken::Word(current));
    }
    tokens
}

fn tokens_for_negation(raw: Vec<PickupToken>) -> Vec<Option<String>> {
    let mut out = Vec::new();
    let mut clause = Vec::new();
    for token in raw {
        if matches!(token, PickupToken::Boundary) {
            push_pickup_clause(&mut out, &mut clause);
            out.push(None);
        } else {
            clause.push(token);
        }
    }
    push_pickup_clause(&mut out, &mut clause);
    out
}

fn push_pickup_clause(out: &mut Vec<Option<String>>, clause: &mut Vec<PickupToken>) {
    let keep_commas = commas_keep_negation(clause);
    for token in clause.drain(..) {
        match token {
            PickupToken::Word(word) => out.push(Some(word)),
            PickupToken::Comma if keep_commas => out.push(Some(LIST_COMMA.to_owned())),
            PickupToken::Comma => out.push(None),
            PickupToken::Boundary => {}
        }
    }
}

// A comma keeps the surrounding negation only inside one coordinated list:
// the last item opens with `and`, `or` or `nor`, and each later item is a
// noun phrase (`no pending cleanup, unresolved claims, or losses`). A
// predicative item (`cleanup pending`), an abandonment phrase, or a small
// clause stays a boundary, so `No conflicts, cleanup pending.` still refuses.
// A two-item `, and` (`No conflicts, and dirty files.`) is two clauses and
// also stays a boundary.
fn commas_keep_negation(clause: &[PickupToken]) -> bool {
    if !clause
        .iter()
        .any(|token| matches!(token, PickupToken::Comma))
    {
        return false;
    }
    let mut segments: Vec<Vec<&str>> = vec![Vec::new()];
    for token in clause {
        match token {
            PickupToken::Word(word) => {
                if let Some(segment) = segments.last_mut() {
                    segment.push(word.as_str());
                }
            }
            PickupToken::Comma => segments.push(Vec::new()),
            PickupToken::Boundary => {}
        }
    }
    match segments.split_last() {
        Some((last, earlier)) if !earlier.is_empty() => {
            // `No conflicts, and dirty files.` is two clauses, not a list: a
            // list needs a second comma before `and`, while `or` and `nor`
            // may join the two items of a negated alternative.
            if earlier.len() == 1 && last.first() == Some(&"and") {
                return false;
            }
            last.first().is_some_and(|word| is_list_coordinator(word))
                && segments.iter().skip(1).all(|segment| is_list_item(segment))
        }
        _ => false,
    }
}

fn is_list_coordinator(word: &str) -> bool {
    matches!(word, "and" | "or" | "nor")
}

fn is_list_item(segment: &[&str]) -> bool {
    let content = match segment.first().copied() {
        Some(word) if is_list_coordinator(word) => &segment[1..],
        _ => segment,
    };
    if content.is_empty() || content.iter().any(|word| is_clause_breaker(word)) {
        return false;
    }
    if (0..content.len()).any(|index| abandonment_phrase_at(content, index)) {
        return false;
    }
    let mut seen_head = false;
    for word in content {
        if is_abandonment_word(word) && seen_head {
            return false;
        }
        if !is_abandonment_word(word) {
            seen_head = true;
        }
    }
    true
}

fn abandonment_phrase_at(tokens: &[&str], index: usize) -> bool {
    abandonment_phrases().iter().any(|phrase| {
        phrase.iter().enumerate().all(|(offset, word)| {
            tokens
                .get(index + offset)
                .is_some_and(|token| *token == *word)
        })
    })
}

fn is_clause_breaker(word: &str) -> bool {
    matches!(
        word,
        "although"
            | "am"
            | "are"
            | "be"
            | "because"
            | "been"
            | "before"
            | "being"
            | "but"
            | "continue"
            | "continued"
            | "continues"
            | "did"
            | "do"
            | "does"
            | "during"
            | "get"
            | "gets"
            | "got"
            | "had"
            | "has"
            | "have"
            | "however"
            | "if"
            | "is"
            | "leave"
            | "leaves"
            | "leaving"
            | "need"
            | "needed"
            | "needs"
            | "remain"
            | "remained"
            | "remains"
            | "stay"
            | "stayed"
            | "stays"
            | "still"
            | "that"
            | "these"
            | "this"
            | "those"
            | "though"
            | "until"
            | "wait"
            | "waited"
            | "waits"
            | "was"
            | "were"
            | "when"
            | "where"
            | "which"
            | "while"
            | "with"
            | "without"
    )
}

fn is_empty_helper_pickup(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "none" | "n/a" | "na" | "no" | "no helpers" | "nothing" | "-"
    )
}

fn start_action(group: &GroupId, seat: &str, provider: &str) -> String {
    format!(
        "join in a {provider} session: formation --cli-version 2 mail join {seat} --group {group}"
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "matches the group audit event payload shape"
)]
fn record_audit<const N: usize>(
    group: &GroupTx<'_>,
    os_actor: Option<&str>,
    command: &str,
    caller: &str,
    terminal: bool,
    target: &str,
    inputs: [(&str, AuditInput); N],
    now: time::OffsetDateTime,
    start: Instant,
) -> Result<(), Error> {
    let mut map = BTreeMap::new();
    for (key, value) in inputs {
        map.insert(key.to_owned(), value);
    }
    let event = AuditEvent {
        at: now,
        actor: os_actor.map(str::to_owned),
        caller: Some(caller.to_owned()),
        terminal,
        command: command.to_owned(),
        inputs: Some(map),
        status: AuditStatus::Success,
        target: Some(target.to_owned()),
        error_code: None,
        duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    };
    let _ = group.audit().append(&event)?;
    Ok(())
}
