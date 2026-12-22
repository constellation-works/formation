//! Version 2 individual seat management (`roster add/list/show/update/retire`) and live briefs.
//!
//! Every operation reads and writes strictly within `formation.sqlite3` without creating per-seat
//! directories, room databases or session pointer files. Stored group-scoped card tables hold
//! filed brief text within the 8 KiB budget while live assignment, authority, rule and duty lines
//! are composed on read without inferring authority from any seat name.

use cw_base::{Error, Kind};
use formation_store::contract::roster::{AIDE, GENERAL, Rank};
use formation_store::contract::{
    ADMIRAL, AuditEvent, AuditInput, AuditStatus, FiledCard, GroupChangeKind, GroupLifecycle,
    GroupRecord, GroupSeatState, GroupUpdate, NewSeatStart, RequestState, SeatHistoryEntry,
    SeatStartState, rfc3339,
};
use formation_store::{GroupId, GroupSnapshot, GroupTx, HomeStore, RosterSeat, SessionId};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::time::Instant;

use super::catalog;
use super::group::GroupStatus;
use super::legacy;
use super::plan::{self, ExpandedPlan};
use crate::app::card::rule::{self as card_rule, OwnedEdit};
use crate::app::grant;
use crate::composition::{self, ReadTarget};
use crate::runtime::{self, Ctx, held};

/// Extra brief labels reserved in v2 because they are rendered live from group state.
const V2_RESERVED_LABELS: &[&str] = &["group", "seat", "rank", "unit", "provider", "duties"];

/// Stable line ordering for rendered v2 briefs.
const BRIEF_ORDER: &[&str] = &[
    "group",
    "seat",
    "rank",
    "title",
    "unit",
    "workspace",
    "repo",
    "provider",
    "model",
    "record",
    "crew",
    "reports to",
    "may message",
    "settles",
    "rules",
    "duties",
    "attention",
    "handoff",
    "open items",
];

/// Optional tri-state field change for `roster update`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FieldChange<T> {
    /// Leave the stored value untouched.
    #[default]
    Keep,
    /// Replace the stored value.
    Set(T),
    /// Clear the stored value.
    Clear,
}

impl<T> FieldChange<T> {
    /// Whether this field was explicitly modified.
    #[must_use]
    pub const fn is_changed(&self) -> bool {
        !matches!(self, Self::Keep)
    }
}

/// Request to add one individual seat to a versioned group.
pub struct AddSeatRequest {
    /// Stable seat identifier unique within the group.
    pub seat: String,
    /// Full platoon-command rank name (`colonel`, `major`, `captain`, `lieutenant`, `sergeant`).
    pub rank: String,
    /// Optional deployed unit identifier.
    pub unit: Option<String>,
    /// Assigned workspaces, primary first.
    pub workspaces: Vec<String>,
    /// Reporting parent seat ID (or `general` for colonel).
    pub reports_to: Option<String>,
    /// Optional model preference.
    pub model: Option<String>,
    /// Optional effort preference.
    pub effort: Option<String>,
    /// Optional assignment record.
    pub record: Option<String>,
    /// Optional crew label.
    pub crew: Option<String>,
    /// Optional initial brief title (normalized to one `[<group>]` prefix).
    pub title: Option<String>,
    /// Optional individual `label: text` brief lines.
    pub brief_lines: Vec<String>,
    /// Optional raw `label: text` brief lines from stdin.
    pub brief_stdin: Option<Vec<u8>>,
}

/// Filters for v2 `roster list`.
#[derive(Clone, Debug, Default)]
pub struct SeatListFilter {
    /// Filter by exact full rank name.
    pub rank: Option<String>,
    /// Filter by unit ID (matches exact unit, workspace, or descendant unit in plan).
    pub unit: Option<String>,
    /// Filter by active state (`Some(true)` active only, `Some(false)` retired only, `None` all).
    pub active: Option<bool>,
    /// List seats across every versioned group in `formation.sqlite3` (terminal only).
    pub all_groups: bool,
}

/// Request to partially update one active seat's assignment metadata and/or filed brief.
pub struct UpdateSeatRequest {
    /// Exact seat ID to update.
    pub seat: String,
    /// Optional unit change.
    pub unit: FieldChange<String>,
    /// Optional assigned workspaces change.
    pub workspaces: FieldChange<Vec<String>>,
    /// Optional reporting parent change.
    pub reports_to: FieldChange<String>,
    /// Optional model change.
    pub model: FieldChange<String>,
    /// Optional effort change.
    pub effort: FieldChange<String>,
    /// Optional record change.
    pub record: FieldChange<String>,
    /// Optional crew change.
    pub crew: FieldChange<String>,
    /// Optional title replacement (normalized to one `[<group>]` prefix).
    pub title: Option<String>,
    /// Optional individual `label: text` brief edits (empty value removes the line).
    pub brief_lines: Vec<String>,
    /// Optional raw `label: text` brief edits from stdin.
    pub brief_stdin: Option<Vec<u8>>,
}

/// Request to permanently retire one active seat.
pub struct RetireSeatRequest {
    /// Exact seat ID to retire.
    pub seat: String,
    /// Explicit `--confirm` gate required before mutating state.
    pub confirm: bool,
    /// Optional reason recorded in group history.
    pub reason: Option<String>,
}

/// One seat entry returned by v2 `roster list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeatListEntry {
    /// Owning group ID.
    pub group: String,
    /// Lifecycle status of the owning group.
    pub group_status: GroupStatus,
    /// Stable seat ID.
    pub seat: String,
    /// Full rank name.
    pub rank: String,
    /// Unit ID, if assigned.
    pub unit: Option<String>,
    /// Primary workspace, if assigned.
    pub workspace: Option<String>,
    /// Ordered, deduplicated workspaces assigned to the seat.
    pub workspaces: Vec<String>,
    /// Reporting target (`general` for the colonel).
    pub reports_to: String,
    /// Requested model, if any.
    pub model: Option<String>,
    /// Requested effort, if any.
    pub effort: Option<String>,
    /// Assignment record, if any.
    pub record: Option<String>,
    /// Live title with exactly one `[<group>]` prefix.
    pub title: String,
    /// Whether the seat is active (`false` only when retired; offline seats stay `true`).
    pub active: bool,
    /// Presence/lifecycle state (`online`, `offline`, `planned` or `retired`).
    pub state: &'static str,
    /// Monotonic occupant generation, if the seat has ever joined or retired.
    pub generation: Option<u64>,
    /// Whether a live host session is currently bound to this seat.
    pub session_bound: bool,
    /// Whether the seat's last presence is within the held window.
    pub held: Option<bool>,
    /// Last presence timestamp, if seen.
    pub seen: Option<String>,
    /// Retirement timestamp, if retired.
    pub retired_at: Option<String>,
    /// Roster entries never grant authority (always `false`).
    pub grants_authority: bool,
    /// Roster entries never grant routes (always `false`).
    pub grants_routes: bool,
}

/// Result of v2 `roster list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeatListing {
    /// Selected group ID, or `None` for a listing across all groups.
    pub group: Option<String>,
    /// Whether this listing spans all versioned groups in `formation.sqlite3`.
    pub all_groups: bool,
    /// Applied rank filter, if any.
    pub rank_filter: Option<String>,
    /// Applied unit filter, if any.
    pub unit_filter: Option<String>,
    /// Applied active-state filter, if any.
    pub active_filter: Option<bool>,
    /// Matching seats ordered by group ID then seat ID.
    pub seats: Vec<SeatListEntry>,
    /// Roster listing never grants authority (always `false`).
    pub grants_authority: bool,
    /// Roster listing never grants routes (always `false`).
    pub grants_routes: bool,
}

/// Origin of one line in a v2 live brief.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BriefSource {
    /// Derived live from group roster, grants, rules or pinned duties.
    Group,
    /// Filed in group-scoped seat card storage.
    Filed,
}

/// One line in a v2 seat brief.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeatBriefLine {
    /// Line label.
    pub label: String,
    /// Whether the line is derived live or filed.
    pub source: BriefSource,
    /// Line value.
    pub text: String,
}

/// Reference to the group's pinned duty snapshot for this seat's rank.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeatDutyRef {
    /// `sha256:` digest of the pinned `duty.toml` snapshot.
    pub digest: String,
    /// Command to inspect the rank's duties.
    pub command: String,
}

/// One live brief for a seat within the 8 KiB filed-text budget.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeatBrief {
    /// Time of the last brief filing, if any lines are filed.
    pub filed_at: Option<String>,
    /// Caller who last filed brief lines, if any.
    pub filed_by: Option<String>,
    /// Total filed text bytes currently stored (always `<= 8192`).
    pub filed_bytes: usize,
    /// Maximum filed text bytes permitted (`8192`).
    pub filed_limit_bytes: usize,
    /// Live and filed brief lines in print order.
    pub lines: Vec<SeatBriefLine>,
    /// Rendered single-brief text.
    pub text: String,
}

/// One immutable occupant-generation history entry for a seat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeatHistoryView {
    /// Monotonic occupant generation.
    pub generation: u64,
    /// Transition event wire name.
    pub event: &'static str,
    /// Host session bound at this generation, if any.
    pub session_id: Option<String>,
    /// Prior host session displaced by this transition, if any.
    pub replaced_session_id: Option<String>,
    /// Event timestamp, if non-zero.
    pub at: Option<String>,
}

/// Complete read-only view of one seat and its live brief (`roster show`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeatDetail {
    /// Owning group ID.
    pub group: String,
    /// Lifecycle status of the owning group.
    pub group_status: GroupStatus,
    /// Stable seat ID.
    pub seat: String,
    /// Full rank name.
    pub rank: String,
    /// Unit ID, if assigned.
    pub unit: Option<String>,
    /// Primary workspace, if assigned.
    pub workspace: Option<String>,
    /// Ordered, deduplicated workspaces assigned to the seat.
    pub workspaces: Vec<String>,
    /// Reporting target (`general` for the colonel).
    pub reports_to: String,
    /// Provider family from the group plan, if present.
    pub provider: Option<String>,
    /// Requested model, if any.
    pub model: Option<String>,
    /// Requested effort, if any.
    pub effort: Option<String>,
    /// Assignment record, if any.
    pub record: Option<String>,
    /// Crew label, if any.
    pub crew: Option<String>,
    /// Whether the seat is active (`false` only when retired; offline seats stay `true`).
    pub active: bool,
    /// Presence/lifecycle state (`online`, `offline`, `planned` or `retired`).
    pub state: &'static str,
    /// Monotonic occupant generation, if the seat has ever joined or retired.
    pub generation: Option<u64>,
    /// Whether a live host session is currently bound to this seat.
    pub session_bound: bool,
    /// Whether the seat's last presence is within the held window.
    pub held: Option<bool>,
    /// Last presence timestamp, if seen.
    pub seen: Option<String>,
    /// Retirement timestamp, if retired.
    pub retired_at: Option<String>,
    /// Live title with exactly one `[<group>]` prefix.
    pub title: String,
    /// Reference to the group's pinned duty snapshot, if present.
    pub duty: Option<SeatDutyRef>,
    /// One live brief within the 8 KiB filed-text budget.
    pub brief: SeatBrief,
    /// Immutable occupant-generation history in ascending generation order.
    pub history: Vec<SeatHistoryView>,
    /// Reading a seat never grants authority (always `false`).
    pub grants_authority: bool,
    /// Reading a seat never grants routes (always `false`).
    pub grants_routes: bool,
}

/// Result of `roster add` or `roster update`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeatMutation {
    /// `"added"` or `"updated"`.
    pub action: &'static str,
    /// Committed group revision.
    pub revision: u64,
    /// Brief labels set or replaced.
    pub set: Vec<String>,
    /// Brief labels removed.
    pub removed: Vec<String>,
    /// Brief labels supplied whose stored values already matched.
    pub unchanged: Vec<String>,
    /// Whether one brief-change notice was mailed to the seat.
    pub notified: bool,
    /// Updated seat detail and live brief.
    #[serde(flatten)]
    pub detail: SeatDetail,
}

/// Result of `roster retire --confirm`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeatRetirement {
    /// Owning group ID.
    pub group: String,
    /// Retired seat ID (permanently reserved against reuse in this group).
    pub seat: String,
    /// Full rank name of the retired seat.
    pub rank: String,
    /// Unit ID, if assigned.
    pub unit: Option<String>,
    /// Committed group revision.
    pub revision: u64,
    /// Occupant generation recorded for the retirement event.
    pub generation: u64,
    /// Retirement timestamp.
    pub retired_at: String,
    /// Actor credited with retiring the seat.
    pub retired_by: String,
    /// Optional recorded reason.
    pub reason: Option<String>,
    /// Whether an active host session route was released by retirement.
    pub session_released: bool,
    /// Historical evidence, artifacts and attribution remain intact (`true`).
    pub history_preserved: bool,
    /// Retirement grants no authority (always `false`).
    pub grants_authority: bool,
    /// Retirement grants no routes (always `false`).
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

struct PresenceSummary {
    active: bool,
    state: &'static str,
    generation: Option<u64>,
    session_bound: bool,
    held: Option<bool>,
    seen: Option<String>,
    retired_at: Option<String>,
}

/// Add one individual seat with a stable seat ID to an active versioned group.
pub(super) fn add(ctx: &Ctx<'_>, request: AddSeatRequest) -> Result<SeatMutation, Error> {
    validate_new_seat_id(&request.seat)?;
    let rank = validate_seated_rank(&request.rank)?;
    if let Some(unit) = request.unit.as_deref() {
        validate_unit_id(unit)?;
    }
    let workspaces = validate_workspaces(&request.workspaces)?;
    validate_optional_text(request.model.as_deref(), "model")?;
    validate_optional_text(request.effort.as_deref(), "effort")?;
    validate_optional_text(request.record.as_deref(), "record")?;
    validate_optional_text(request.crew.as_deref(), "crew")?;

    let (store, group_id) = resolve_home_group(ctx.env)?;
    let edits = parse_brief_edits(
        group_id.as_str(),
        &request.seat,
        request.title.as_deref(),
        &request.brief_lines,
        request.brief_stdin.as_deref(),
    )?;
    let session = composition::known_session(ctx.env)?;
    let now = (ctx.clock)();
    let at = now.unix_timestamp();
    let start = Instant::now();

    let (revision, set_labels, removed_labels, unchanged_labels) = store.write(|tx| {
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

        if let Some(existing_state) = group.seats().get(&request.seat)?
            && existing_state.retired_at.is_some()
        {
            return Err(Failure::Refused(
                "seat_retired",
                format!(
                    "seat `{}` is retired in group `{}` and cannot be reused",
                    request.seat, group_id
                ),
            )
            .into());
        }
        if roster.iter().any(|entry| entry.name == request.seat) {
            return Err(Failure::Refused(
                "duplicate_seat",
                format!(
                    "seat `{}` already exists in group `{}`",
                    request.seat, group_id
                ),
            )
            .into());
        }

        let retired = retired_set_tx(&group)?;
        if rank == Rank::Colonel {
            let active_colonel = roster.iter().find(|entry| {
                entry.role == Rank::Colonel.as_str() && !retired.contains(&entry.name)
            });
            if let Some(existing) = active_colonel {
                return Err(Failure::Refused(
                    "colonel_limit",
                    format!(
                        "group `{group_id}` already has active colonel `{}`; \
                         a group holds at most one colonel",
                        existing.name
                    ),
                )
                .into());
            }
        }

        let reports_to = resolve_parent(
            rank,
            &request.seat,
            request.reports_to.as_deref(),
            &roster,
            &retired,
        )?;

        let patch = card_rule::prepare_owned(&[], &edits)?;
        let new_seat = RosterSeat {
            name: request.seat.clone(),
            role: rank.as_str().to_owned(),
            workspace: workspaces.first().cloned(),
            workspaces: workspaces.clone(),
            model: request.model.clone(),
            effort: request.effort.clone(),
            record: request.record.clone(),
            reports_to,
        };

        let affected = [request.seat.clone()];
        let updated = tx.groups().update(
            &group_id,
            &GroupUpdate {
                expected_revision: record.revision,
                kind: GroupChangeKind::Update,
                title: None,
                actor: Some(&actor),
                reason: "roster add",
                at,
                affected_ids: &affected,
                evidence_refs: &[],
            },
        )?;

        let group = tx.group(&group_id)?;
        group
            .roster()
            .upsert_seat(&new_seat, request.unit.as_deref(), request.crew.as_deref())?;
        if group.roster().application()?.is_none() {
            group.roster().stamp(at, Some(&actor))?;
        }
        let action = start_action(&group_id, &request.seat, rank);
        let starts = [NewSeatStart {
            seat: &request.seat,
            action: &action,
        }];
        group.plan_starts(&starts, updated.revision, at)?;

        let set_labels: Vec<String> = patch.set.iter().map(|line| line.label.clone()).collect();
        let removed_labels = patch.removed;
        let unchanged_labels = patch.unchanged;
        if !patch.set.is_empty() {
            let cards = group.cards();
            cards.stamp(&request.seat, at, &actor)?;
            for line in &patch.set {
                cards.set(&request.seat, line)?;
            }
        }

        record_audit(
            &group,
            ctx.actor,
            "roster add",
            &actor,
            session.is_none(),
            &request.seat,
            [
                ("rank", AuditInput::Redacted),
                ("set", AuditInput::Labels(set_labels.clone())),
            ],
            now,
            start,
        )?;
        Ok((
            updated.revision,
            set_labels,
            removed_labels,
            unchanged_labels,
        ))
    })?;

    let snapshot = store.read()?;
    let group = snapshot.group(&group_id)?;
    let detail = build_seat_detail(&group, &request.seat, at)?;
    Ok(SeatMutation {
        action: "added",
        revision,
        set: set_labels,
        removed: removed_labels,
        unchanged: unchanged_labels,
        notified: false,
        detail,
    })
}

/// List individual seats in one group or across all versioned groups in `formation.sqlite3`.
pub(super) fn list(ctx: &Ctx<'_>, filter: SeatListFilter) -> Result<SeatListing, Error> {
    if !filter.all_groups
        && let Some(room) = legacy::find(ctx.env)?
    {
        return room.list(filter, (ctx.clock)().unix_timestamp());
    }
    let rank_filter = filter
        .rank
        .as_deref()
        .map(validate_seated_rank)
        .transpose()?
        .map(|rank| rank.as_str().to_owned());
    if let Some(unit) = filter.unit.as_deref() {
        validate_unit_filter(unit)?;
    }

    let now = (ctx.clock)().unix_timestamp();
    let all_groups =
        if filter.all_groups || (ctx.env.is_terminal() && !ctx.env.has_configured_target()) {
            let session = composition::known_session(ctx.env)?;
            session.is_none() && ctx.env.is_terminal()
        } else {
            false
        };
    if filter.all_groups && !all_groups {
        return Err(Failure::Refused(
            "terminal_required",
            "--all-groups is only available from a terminal without an agent session".to_owned(),
        )
        .into());
    }
    if all_groups {
        let Some(store) = composition::open_existing_home_store(ctx.env)? else {
            return Ok(SeatListing {
                group: None,
                all_groups: true,
                rank_filter,
                unit_filter: filter.unit,
                active_filter: filter.active,
                seats: Vec::new(),
                grants_authority: false,
                grants_routes: false,
            });
        };
        let snapshot = store.read_compat()?;
        let mut records = snapshot.groups().list()?;
        records.sort_unstable_by(|left, right| left.id.as_str().cmp(right.id.as_str()));
        let mut seats = Vec::new();
        for record in &records {
            let group = snapshot.group(&record.id)?;
            collect_group_seats(
                &group,
                rank_filter.as_deref(),
                filter.unit.as_deref(),
                filter.active,
                now,
                &mut seats,
            )?;
        }
        return Ok(SeatListing {
            group: None,
            all_groups: true,
            rank_filter,
            unit_filter: filter.unit,
            active_filter: filter.active,
            seats,
            grants_authority: false,
            grants_routes: false,
        });
    }

    let (store, group_id) = resolve_home_group(ctx.env)?;
    let snapshot = store.read_compat()?;
    let group = snapshot.group(&group_id)?;
    let mut seats = Vec::new();
    collect_group_seats(
        &group,
        rank_filter.as_deref(),
        filter.unit.as_deref(),
        filter.active,
        now,
        &mut seats,
    )?;
    Ok(SeatListing {
        group: Some(group_id.to_string()),
        all_groups: false,
        rank_filter,
        unit_filter: filter.unit,
        active_filter: filter.active,
        seats,
        grants_authority: false,
        grants_routes: false,
    })
}

/// Show one seat and its single live brief by exact seat ID.
pub(super) fn show(ctx: &Ctx<'_>, seat_id: &str) -> Result<SeatDetail, Error> {
    if let Some(room) = legacy::find(ctx.env)? {
        return room.show(seat_id, (ctx.clock)().unix_timestamp());
    }
    reject_non_seat_lookup(seat_id)?;
    let (store, group_id) = resolve_home_group(ctx.env)?;
    let snapshot = store.read_compat()?;
    let group = snapshot.group(&group_id)?;
    let now = (ctx.clock)().unix_timestamp();
    build_seat_detail(&group, seat_id, now)
}

/// Partially update one active seat's assignment fields and/or filed brief.
pub(super) fn update(ctx: &Ctx<'_>, request: UpdateSeatRequest) -> Result<SeatMutation, Error> {
    reject_non_seat_lookup(&request.seat)?;
    if let FieldChange::Set(unit) = &request.unit {
        validate_unit_id(unit)?;
    }
    let new_workspaces = match &request.workspaces {
        FieldChange::Set(list) => Some(validate_workspaces(list)?),
        FieldChange::Keep | FieldChange::Clear => None,
    };
    if let FieldChange::Set(model) = &request.model {
        validate_optional_text(Some(model.as_str()), "model")?;
    }
    if let FieldChange::Set(effort) = &request.effort {
        validate_optional_text(Some(effort.as_str()), "effort")?;
    }
    if let FieldChange::Set(record) = &request.record {
        validate_optional_text(Some(record.as_str()), "record")?;
    }
    if let FieldChange::Set(crew) = &request.crew {
        validate_optional_text(Some(crew.as_str()), "crew")?;
    }

    let (store, group_id) = resolve_home_group(ctx.env)?;
    let edits = parse_brief_edits(
        group_id.as_str(),
        &request.seat,
        request.title.as_deref(),
        &request.brief_lines,
        request.brief_stdin.as_deref(),
    )?;
    let session = composition::known_session(ctx.env)?;
    let now = (ctx.clock)();
    let at = now.unix_timestamp();
    let start = Instant::now();

    let (revision, set_labels, removed_labels, unchanged_labels, notified) = store.write(|tx| {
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
        let target = find_exact_seat(&roster, &request.seat, group_id.as_str())?;
        let actor = authorize_update(
            session.as_ref(),
            |sess| tx.session_route(sess),
            &group_id,
            &roster,
            target,
        )?;
        let seat_state = group.seats().get(&target.name)?;
        if seat_state
            .as_ref()
            .is_some_and(|state| state.retired_at.is_some())
        {
            return Err(Failure::Refused(
                "seat_retired",
                format!(
                    "seat `{}` is retired in group `{}` and cannot be updated",
                    target.name, group_id
                ),
            )
            .into());
        }

        let current_units = group.roster().units()?;
        let current_crews = group.roster().crews()?;
        let old_unit = current_units.get(&target.name).cloned();
        let old_crew = current_crews.get(&target.name).cloned();

        let next_unit = match &request.unit {
            FieldChange::Keep => old_unit.clone(),
            FieldChange::Set(value) => Some(value.clone()),
            FieldChange::Clear => None,
        };
        let next_workspaces = match &request.workspaces {
            FieldChange::Keep => target.assigned_workspaces(),
            FieldChange::Set(_) => new_workspaces.clone().unwrap_or_default(),
            FieldChange::Clear => Vec::new(),
        };
        let next_model = match &request.model {
            FieldChange::Keep => target.model.clone(),
            FieldChange::Set(value) => Some(value.clone()),
            FieldChange::Clear => None,
        };
        let next_effort = match &request.effort {
            FieldChange::Keep => target.effort.clone(),
            FieldChange::Set(value) => Some(value.clone()),
            FieldChange::Clear => None,
        };
        let next_record = match &request.record {
            FieldChange::Keep => target.record.clone(),
            FieldChange::Set(value) => Some(value.clone()),
            FieldChange::Clear => None,
        };
        let next_crew = match &request.crew {
            FieldChange::Keep => old_crew.clone(),
            FieldChange::Set(value) => Some(value.clone()),
            FieldChange::Clear => None,
        };

        let retired = retired_set_tx(&group)?;
        let next_reports_to = match &request.reports_to {
            FieldChange::Keep => target.reports_to.clone(),
            FieldChange::Set(parent) => {
                let rank = Rank::from_wire(&target.role).ok_or_else(|| {
                    Failure::Refused(
                        "invalid_rank",
                        format!(
                            "seat `{}` has non-platoon rank `{}`",
                            target.name, target.role
                        ),
                    )
                })?;
                let resolved =
                    resolve_parent(rank, &target.name, Some(parent.as_str()), &roster, &retired)?;
                ensure_no_cycle(&roster, &target.name, resolved.as_deref())?;
                resolved
            }
            FieldChange::Clear => {
                if target.role != Rank::Colonel.as_str() {
                    return Err(Failure::Refused(
                        "invalid_parent",
                        format!(
                            "only a colonel reports directly to `{GENERAL}`; \
                             seat `{}` ({}) requires a reporting parent",
                            target.name, target.role
                        ),
                    )
                    .into());
                }
                None
            }
        };

        let next_seat = RosterSeat {
            name: target.name.clone(),
            role: target.role.clone(),
            workspace: next_workspaces.first().cloned(),
            workspaces: next_workspaces,
            model: next_model,
            effort: next_effort,
            record: next_record,
            reports_to: next_reports_to,
        };
        let metadata_changed =
            next_seat != *target || next_unit != old_unit || next_crew != old_crew;
        if metadata_changed && matches!(record.lifecycle, GroupLifecycle::Suspended(_)) {
            return Err(Failure::Refused(
                "group_state",
                format!("group `{group_id}` is suspended and takes no new seat assignments"),
            )
            .into());
        }

        let old_card = group.cards().get(&target.name)?;
        let existing_lines = old_card
            .as_ref()
            .map_or(&[][..], |card: &FiledCard| card.lines.as_slice());
        let patch = card_rule::prepare_owned(existing_lines, &edits)?;
        let set_labels: Vec<String> = patch.set.iter().map(|line| line.label.clone()).collect();
        let removed_labels = patch.removed;
        let unchanged_labels = patch.unchanged;
        let brief_changed = !set_labels.is_empty() || !removed_labels.is_empty();

        if !metadata_changed && !brief_changed {
            return Ok((
                record.revision,
                set_labels,
                removed_labels,
                unchanged_labels,
                false,
            ));
        }

        let affected = [target.name.clone()];
        let updated = tx.groups().update(
            &group_id,
            &GroupUpdate {
                expected_revision: record.revision,
                kind: GroupChangeKind::Update,
                title: None,
                actor: Some(&actor),
                reason: "roster update",
                at,
                affected_ids: &affected,
                evidence_refs: &[],
            },
        )?;
        let group = tx.group(&group_id)?;
        if metadata_changed {
            group
                .roster()
                .upsert_seat(&next_seat, next_unit.as_deref(), next_crew.as_deref())?;
            let launch_changed = next_seat.assigned_workspaces().first()
                != target.assigned_workspaces().first()
                || next_seat.model != target.model
                || next_seat.effort != target.effort;
            if launch_changed {
                group.invalidate_start_assignments(std::slice::from_ref(&target.name))?;
            }
        }
        let mut notified = false;
        if brief_changed {
            let cards = group.cards();
            cards.stamp(&target.name, at, &actor)?;
            for line in &patch.set {
                cards.set(&target.name, line)?;
            }
            for label in &removed_labels {
                cards.remove(&target.name, label)?;
            }
            if seat_state.is_some() {
                let terminal = session.is_none();
                notified = notify_brief_change(
                    &group,
                    &group_id,
                    &target.name,
                    &set_labels,
                    &removed_labels,
                    &actor,
                    terminal,
                    at,
                )?;
            }
        }
        record_audit(
            &group,
            ctx.actor,
            "roster update",
            &actor,
            session.is_none(),
            &target.name,
            [
                ("set", AuditInput::Labels(set_labels.clone())),
                ("removed", AuditInput::Labels(removed_labels.clone())),
            ],
            now,
            start,
        )?;
        Ok((
            updated.revision,
            set_labels,
            removed_labels,
            unchanged_labels,
            notified,
        ))
    })?;

    let snapshot = store.read()?;
    let group = snapshot.group(&group_id)?;
    let detail = build_seat_detail(&group, &request.seat, at)?;
    Ok(SeatMutation {
        action: "updated",
        revision,
        set: set_labels,
        removed: removed_labels,
        unchanged: unchanged_labels,
        notified,
        detail,
    })
}

/// Permanently retire one active seat after verifying `--confirm` and zero occupied obligations.
pub(super) fn retire(ctx: &Ctx<'_>, request: RetireSeatRequest) -> Result<SeatRetirement, Error> {
    reject_non_seat_lookup(&request.seat)?;
    validate_optional_text(request.reason.as_deref(), "reason")?;

    let (store, group_id) = resolve_home_group(ctx.env)?;
    let session = composition::known_session(ctx.env)?;
    let now = (ctx.clock)();
    let at = now.unix_timestamp();
    let start = Instant::now();

    if !request.confirm {
        // Still validate existence and authorization read-only so error signals stay honest.
        let snapshot = store.read()?;
        let group = snapshot.group(&group_id)?;
        let roster = group.roster().seats()?;
        let target = find_exact_seat(&roster, &request.seat, group_id.as_str())?;
        let _ = authorize_structural(
            session.as_ref(),
            |sess| snapshot.session_route(sess),
            &group_id,
            &roster,
        )?;
        return Err(Failure::Refused(
            "confirmation_required",
            format!(
                "retiring seat `{}` in group `{}` is permanent and reserves its ID against reuse; \
                 pass --confirm to retire",
                target.name, group_id
            ),
        )
        .into());
    }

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
        let target = find_exact_seat(&roster, &request.seat, group_id.as_str())?.clone();
        let actor = authorize_structural(
            session.as_ref(),
            |sess| tx.session_route(sess),
            &group_id,
            &roster,
        )?;

        let current_state = group.seats().get(&target.name)?;
        if current_state
            .as_ref()
            .is_some_and(|state| state.retired_at.is_some())
        {
            return Err(Failure::Refused(
                "seat_retired",
                format!(
                    "seat `{}` is already retired in group `{}`",
                    target.name, group_id
                ),
            )
            .into());
        }

        guard_start_in_flight(&store, &group, &target.name)?;
        let obligations = occupied_obligations(&group, &roster, &target.name, at)?;
        if !obligations.is_empty() {
            return Err(Failure::Refused(
                "seat_obligations",
                format!(
                    "cannot retire seat `{}` in group `{}` while obligations remain: {}",
                    target.name,
                    group_id,
                    obligations.join("; ")
                ),
            )
            .into());
        }

        let unit = group
            .roster()
            .units()?
            .remove(&target.name)
            .or_else(|| plan_unit_for_tx(&group, &target.name));
        let session_released = current_state
            .as_ref()
            .is_some_and(|state| state.session_id.is_some());
        let retired_state = match current_state {
            Some(state) => group.seats().retire(&target.name, state.generation, at)?,
            None => group.seats().retire_planned(&target.name, at)?,
        };
        group.drop_planned_starts(std::slice::from_ref(&target.name))?;

        let reason_text = request.reason.as_deref().unwrap_or("roster retire");
        let affected = [target.name.clone()];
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
        record_audit(
            &group,
            ctx.actor,
            "roster retire",
            &actor,
            session.is_none(),
            &target.name,
            [("confirm", AuditInput::Flag(true))],
            now,
            start,
        )?;

        Ok(SeatRetirement {
            group: group_id.to_string(),
            seat: target.name,
            rank: target.role,
            unit,
            revision: updated.revision,
            generation: retired_state.generation,
            retired_at: rfc3339(at).unwrap_or_default(),
            retired_by: actor,
            reason: request.reason,
            session_released,
            history_preserved: true,
            grants_authority: false,
            grants_routes: false,
        })
    })
}

fn collect_group_seats(
    group: &GroupSnapshot<'_>,
    rank_filter: Option<&str>,
    unit_filter: Option<&str>,
    active_filter: Option<bool>,
    now: i64,
    out: &mut Vec<SeatListEntry>,
) -> Result<(), Error> {
    let record = group.record();
    let group_status = GroupStatus::from_lifecycle(&record.lifecycle);
    let group_closed = group_status == GroupStatus::Closed;
    let roster = group.roster().seats()?;
    let stored_units = group.roster().units()?;
    let plan = load_expanded_plan(group);
    let seat_states: BTreeMap<String, GroupSeatState> = group
        .seats()
        .list()?
        .into_iter()
        .map(|state| (state.name.clone(), state))
        .collect();

    for seat in &roster {
        if rank_filter.is_some_and(|rank| seat.role != rank) {
            continue;
        }
        let unit = effective_unit(seat, &stored_units, plan.as_ref());
        if let Some(wanted_unit) = unit_filter
            && !matches_unit(seat, unit.as_deref(), plan.as_ref(), wanted_unit)
        {
            continue;
        }
        let state_row = seat_states.get(&seat.name);
        let status = seat_presence(state_row, group_closed, now);
        if active_filter.is_some_and(|want_active| status.active != want_active) {
            continue;
        }
        let card = group.cards().get(&seat.name)?;
        let title = resolve_live_title(
            record.id.as_str(),
            seat,
            unit.as_deref(),
            record.title.as_deref(),
            card.as_ref(),
        );
        out.push(SeatListEntry {
            group: record.id.to_string(),
            group_status,
            seat: seat.name.clone(),
            rank: seat.role.clone(),
            unit,
            workspace: seat.workspace.clone(),
            workspaces: seat.assigned_workspaces(),
            reports_to: seat
                .reports_to
                .clone()
                .unwrap_or_else(|| GENERAL.to_owned()),
            model: seat.model.clone(),
            effort: seat.effort.clone(),
            record: seat.record.clone(),
            title,
            active: status.active,
            state: status.state,
            generation: status.generation,
            session_bound: status.session_bound,
            held: status.held,
            seen: status.seen,
            retired_at: status.retired_at,
            grants_authority: false,
            grants_routes: false,
        });
    }
    Ok(())
}

fn build_seat_detail(
    group: &GroupSnapshot<'_>,
    seat_id: &str,
    now: i64,
) -> Result<SeatDetail, Error> {
    let record = group.record();
    let group_status = GroupStatus::from_lifecycle(&record.lifecycle);
    let group_closed = group_status == GroupStatus::Closed;
    let roster = group.roster().seats()?;
    let seat = find_exact_seat(&roster, seat_id, record.id.as_str())?;
    let stored_units = group.roster().units()?;
    let plan = load_expanded_plan(group);
    let plan_seat = plan
        .as_ref()
        .and_then(|expanded| expanded.seats.iter().find(|entry| entry.name == seat.name));
    let unit = effective_unit(seat, &stored_units, plan.as_ref());
    let details = group.roster().card_context(seat)?;
    let seat_state = group.seats().get(&seat.name)?;
    let status = seat_presence(seat_state.as_ref(), group_closed, now);
    let card = group.cards().get(&seat.name)?;
    let pinned_duty = group.pinned_duty()?;

    let duty = pinned_duty.as_ref().map(|pin| SeatDutyRef {
        digest: pin.digest.clone(),
        command: format!("formation duty show {}", seat.role),
    });

    let effective_grants = grant::effective_seat_group(group, seat, &roster)?;
    let rule_count = grant::active_rule_count_group(group, seat)?;
    let rule_noun = if rule_count == 1 { "rule" } else { "rules" };

    let title = resolve_live_title(
        record.id.as_str(),
        seat,
        unit.as_deref(),
        record.title.as_deref(),
        card.as_ref(),
    );
    let filed_title_present = card
        .as_ref()
        .is_some_and(|filed| filed.lines.iter().any(|line| line.label == "title"));

    let mut lines = Vec::new();
    push_live(&mut lines, "group", Some(record.id.to_string()));
    push_live(&mut lines, "seat", Some(seat.name.clone()));
    push_live(&mut lines, "rank", Some(seat.role.clone()));
    lines.push(SeatBriefLine {
        label: "title".to_owned(),
        source: if filed_title_present {
            BriefSource::Filed
        } else {
            BriefSource::Group
        },
        text: title.clone(),
    });
    push_live(&mut lines, "unit", unit.clone());
    let workspaces = seat.assigned_workspaces();
    if !workspaces.is_empty() {
        push_live(&mut lines, "workspace", Some(workspaces.join(", ")));
    }
    let repo_text = details
        .workspace
        .as_ref()
        .map(|ws| {
            [
                ws.repo.clone().filter(|value| !value.trim().is_empty()),
                ws.base
                    .as_deref()
                    .filter(|value| !value.trim().is_empty())
                    .map(|value| format!("base {value}")),
                ws.selector
                    .as_deref()
                    .filter(|value| !value.trim().is_empty())
                    .map(|value| format!("selector {value}")),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ")
        })
        .filter(|value| !value.is_empty())
        .or_else(|| plan_seat.and_then(|entry| entry.repo.clone()));
    push_live(&mut lines, "repo", repo_text);
    let provider = plan_seat.and_then(|entry| entry.provider.clone());
    push_live(&mut lines, "provider", provider.clone());
    let model_text = [seat.model.as_deref(), seat.effort.as_deref()]
        .into_iter()
        .flatten()
        .filter(|value| !value.trim().is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    push_live(
        &mut lines,
        "model",
        (!model_text.is_empty()).then_some(model_text),
    );
    push_live(&mut lines, "record", seat.record.clone());
    push_live(&mut lines, "crew", details.crew.clone());
    let reports_to = seat
        .reports_to
        .clone()
        .unwrap_or_else(|| GENERAL.to_owned());
    push_live(&mut lines, "reports to", Some(reports_to.clone()));
    if !details.recipients.is_empty() {
        push_live(
            &mut lines,
            "may message",
            Some(details.recipients.join(", ")),
        );
    }
    push_live(
        &mut lines,
        "settles",
        Some(format_settles(&effective_grants)),
    );
    push_live(
        &mut lines,
        "rules",
        Some(format!(
            "`formation rule list --seat {}` ({rule_count} {rule_noun})",
            seat.name
        )),
    );
    if let Some(ref pin) = duty {
        push_live(
            &mut lines,
            "duties",
            Some(format!("`{}` (pinned {})", pin.command, pin.digest)),
        );
    }

    let mut filed_bytes = 0usize;
    let (filed_at, filed_by) = if let Some(filed) = card.filter(|filed| !filed.lines.is_empty()) {
        for line in &filed.lines {
            if line.label == "title" {
                filed_bytes += title.len();
            } else {
                filed_bytes += line.text.len();
                lines.push(SeatBriefLine {
                    label: line.label.clone(),
                    source: BriefSource::Filed,
                    text: line.text.clone(),
                });
            }
        }
        (rfc3339(filed.filed_at), Some(filed.filed_by))
    } else {
        (None, None)
    };

    lines.sort_by_key(|line| {
        BRIEF_ORDER
            .iter()
            .position(|&label| label == line.label)
            .unwrap_or(BRIEF_ORDER.len())
    });

    let brief_text = render_brief_text(&seat.name, &seat.role, record.id.as_str(), &lines);
    let history = group
        .seats()
        .history(&seat.name)?
        .into_iter()
        .map(history_view)
        .collect();

    Ok(SeatDetail {
        group: record.id.to_string(),
        group_status,
        seat: seat.name.clone(),
        rank: seat.role.clone(),
        unit,
        workspace: seat.workspace.clone(),
        workspaces,
        reports_to,
        provider,
        model: seat.model.clone(),
        effort: seat.effort.clone(),
        record: seat.record.clone(),
        crew: details.crew,
        active: status.active,
        state: status.state,
        generation: status.generation,
        session_bound: status.session_bound,
        held: status.held,
        seen: status.seen,
        retired_at: status.retired_at,
        title,
        duty,
        brief: SeatBrief {
            filed_at,
            filed_by,
            filed_bytes,
            filed_limit_bytes: card_rule::MAX_CARD_BYTES,
            lines,
            text: brief_text,
        },
        history,
        grants_authority: false,
        grants_routes: false,
    })
}

fn seat_presence(state: Option<&GroupSeatState>, group_closed: bool, now: i64) -> PresenceSummary {
    let Some(state) = state else {
        return PresenceSummary {
            active: true,
            state: "planned",
            generation: None,
            session_bound: false,
            held: None,
            seen: None,
            retired_at: None,
        };
    };
    if let Some(retired) = state.retired_at {
        return PresenceSummary {
            active: false,
            state: "retired",
            generation: Some(state.generation),
            session_bound: false,
            held: Some(false),
            seen: (state.seen > 0).then(|| rfc3339(state.seen)).flatten(),
            retired_at: rfc3339(retired),
        };
    }
    let is_held = !group_closed && state.seen > 0 && held(state.seen, now);
    PresenceSummary {
        active: true,
        state: if is_held { "online" } else { "offline" },
        generation: Some(state.generation),
        session_bound: !group_closed && state.session_id.is_some(),
        held: Some(is_held),
        seen: (state.seen > 0).then(|| rfc3339(state.seen)).flatten(),
        retired_at: None,
    }
}

fn resolve_home_group(env: &crate::Env) -> Result<(HomeStore, GroupId), Error> {
    match composition::resolve_read_target(env)? {
        ReadTarget::Path(_) => Err(Failure::Usage(
            "invalid_group_id",
            "v2 roster commands require a group ID in formation.sqlite3, not a directory path"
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
                        "`{id}` is a legacy room; use v1 `formation roster` / `formation card` \
                         for legacy rooms"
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

fn validate_new_seat_id(seat: &str) -> Result<(), Error> {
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
            format!("seat ID `{seat}` is reserved; use a stable instance ID such as `orbit-sgt-1`"),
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

fn validate_seated_rank(raw: &str) -> Result<Rank, Error> {
    if raw == Rank::Private.as_str() {
        return Err(Failure::Refused(
            "private_no_seat",
            "private subagents hold no Formation seat, mailbox, grant or independent assignment"
                .to_owned(),
        )
        .into());
    }
    if raw == GENERAL || raw == ADMIRAL {
        return Err(Failure::Usage(
            "reserved_seat",
            format!("`{raw}` is the human operator and holds no agent seat"),
        )
        .into());
    }
    let Some(rank) = Rank::from_wire(raw) else {
        return Err(Failure::Usage(
            "unknown_rank",
            format!(
                "unknown rank {raw:?}; expected one of: colonel, major, captain, lieutenant, sergeant"
            ),
        )
        .into());
    };
    if !catalog::rank_of(rank).has_seat {
        return Err(Failure::Usage(
            "unknown_rank",
            format!("rank `{raw}` does not hold a Formation seat"),
        )
        .into());
    }
    Ok(rank)
}

fn validate_unit_id(unit: &str) -> Result<(), Error> {
    if catalog::is_reserved_id(unit) {
        return Err(Failure::Usage(
            "reserved_id",
            format!("unit ID `{unit}` is reserved for a unit kind definition"),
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

fn validate_unit_filter(unit: &str) -> Result<(), Error> {
    if !formation_store::contract::bounded_identifier(unit) {
        return Err(Failure::Usage(
            "invalid_identifier",
            format!(
                "invalid unit filter {unit:?} (use 1-{} ASCII letters, digits, hyphens or underscores)",
                formation_store::contract::MAX_IDENTIFIER_LEN
            ),
        )
        .into());
    }
    Ok(())
}

fn validate_workspaces(workspaces: &[String]) -> Result<Vec<String>, Error> {
    let mut deduped = Vec::new();
    for workspace in workspaces {
        if !formation_store::contract::bounded_identifier(workspace) {
            return Err(Failure::Usage(
                "invalid_identifier",
                format!(
                    "invalid workspace {workspace:?} (use 1-{} ASCII letters, digits, hyphens or underscores)",
                    formation_store::contract::MAX_IDENTIFIER_LEN
                ),
            )
            .into());
        }
        if !deduped.iter().any(|existing| existing == workspace) {
            deduped.push(workspace.clone());
        }
    }
    Ok(deduped)
}

fn validate_optional_text(value: Option<&str>, field: &str) -> Result<(), Error> {
    let Some(value) = value else {
        return Ok(());
    };
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(Failure::Usage(
            "invalid_text",
            format!("field `{field}` must be non-empty single-line text"),
        )
        .into());
    }
    Ok(())
}

fn reject_non_seat_lookup(seat_id: &str) -> Result<(), Error> {
    if seat_id == Rank::Private.as_str() {
        return Err(Failure::Refused(
            "private_no_seat",
            "private subagents hold no Formation seat, mailbox, grant or independent assignment"
                .to_owned(),
        )
        .into());
    }
    if seat_id == GENERAL || seat_id == ADMIRAL || seat_id == AIDE {
        return Err(Failure::Refused(
            "reserved_seat",
            format!("`{seat_id}` is not a roster seat ID"),
        )
        .into());
    }
    Ok(())
}

fn find_exact_seat<'a>(
    roster: &'a [RosterSeat],
    seat_id: &str,
    group_id: &str,
) -> Result<&'a RosterSeat, Error> {
    if let Some(found) = roster.iter().find(|entry| entry.name == seat_id) {
        return Ok(found);
    }
    if let Some(rank_name) = rank_lookup_alias(seat_id) {
        let matching: Vec<&str> = roster
            .iter()
            .filter(|entry| entry.role == rank_name)
            .map(|entry| entry.name.as_str())
            .collect();
        let hint = if matching.is_empty() {
            String::new()
        } else {
            format!(" (matching seats: {})", matching.join(", "))
        };
        return Err(Failure::Refused(
            "ambiguous_rank_lookup",
            format!(
                "rank `{seat_id}` is repeatable and cannot select one seat; pass an exact seat ID \
                 from `formation --cli-version 2 roster list --rank {rank_name} \
                 --group {group_id}`{hint}"
            ),
        )
        .into());
    }
    let names = roster
        .iter()
        .map(|entry| entry.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    Err(Failure::Refused(
        "seat_not_on_roster",
        if names.is_empty() {
            format!("seat `{seat_id}` is not in group `{group_id}`; the roster has no seats")
        } else {
            format!("seat `{seat_id}` is not in group `{group_id}`; the roster names {names}")
        },
    )
    .into())
}

fn rank_lookup_alias(raw: &str) -> Option<&'static str> {
    if let Some(rank) = Rank::from_wire(raw) {
        return Some(rank.as_str());
    }
    match raw {
        "lt" => Some("lieutenant"),
        "sgt" => Some("sergeant"),
        "capt" => Some("captain"),
        "maj" => Some("major"),
        "chief" => Some("colonel"),
        "advisor" => Some("major"),
        _ => None,
    }
}

fn resolve_parent(
    rank: Rank,
    seat: &str,
    requested: Option<&str>,
    roster: &[RosterSeat],
    retired: &BTreeSet<String>,
) -> Result<Option<String>, Error> {
    if rank == Rank::Colonel {
        return match requested {
            None | Some(GENERAL) => Ok(None),
            Some(other) => Err(Failure::Refused(
                "invalid_parent",
                format!("colonel `{seat}` reports only to `{GENERAL}`, not `{other}`"),
            )
            .into()),
        };
    }
    let allowed = catalog::rank_of(rank).reports_to;
    let parent_name = match requested {
        Some(name) => name.to_owned(),
        None => {
            if allowed.contains(&Rank::Colonel.as_str()) {
                let colonels: Vec<&str> = roster
                    .iter()
                    .filter(|entry| {
                        entry.role == Rank::Colonel.as_str() && !retired.contains(&entry.name)
                    })
                    .map(|entry| entry.name.as_str())
                    .collect();
                if colonels.len() == 1 {
                    colonels[0].to_owned()
                } else {
                    return Err(Failure::Refused(
                        "invalid_parent",
                        format!(
                            "seat `{seat}` ({}) requires `--reports-to <seat>` naming an active {}",
                            rank.as_str(),
                            allowed.join(" or ")
                        ),
                    )
                    .into());
                }
            } else {
                return Err(Failure::Refused(
                    "invalid_parent",
                    format!(
                        "seat `{seat}` ({}) requires `--reports-to <seat>` naming an active {}",
                        rank.as_str(),
                        allowed.join(" or ")
                    ),
                )
                .into());
            }
        }
    };
    if parent_name == seat {
        return Err(Failure::Refused(
            "roster_cycle",
            format!("seat `{seat}` cannot report to itself"),
        )
        .into());
    }
    let Some(parent) = roster.iter().find(|entry| entry.name == parent_name) else {
        return Err(Failure::Refused(
            "unknown_parent",
            format!("parent seat `{parent_name}` is not on this group's roster"),
        )
        .into());
    };
    if retired.contains(&parent.name) {
        return Err(Failure::Refused(
            "invalid_parent",
            format!("parent seat `{parent_name}` is retired and cannot accept new reports"),
        )
        .into());
    }
    if !allowed.contains(&parent.role.as_str()) {
        return Err(Failure::Refused(
            "invalid_parent",
            format!(
                "seat `{seat}` ({}) cannot report to `{parent_name}` ({}); expected {}",
                rank.as_str(),
                parent.role,
                allowed.join(" or ")
            ),
        )
        .into());
    }
    Ok(Some(parent_name))
}

fn ensure_no_cycle(
    roster: &[RosterSeat],
    seat: &str,
    next_parent: Option<&str>,
) -> Result<(), Error> {
    let mut current = next_parent;
    let mut visited = HashSet::new();
    visited.insert(seat);
    while let Some(name) = current {
        if !visited.insert(name) {
            return Err(Failure::Refused(
                "roster_cycle",
                format!("setting `{seat}` to report to `{name}` would create a reporting cycle"),
            )
            .into());
        }
        current = roster
            .iter()
            .find(|entry| entry.name == name)
            .and_then(|entry| entry.reports_to.as_deref());
    }
    Ok(())
}

fn check_assignable(record: &GroupRecord) -> Result<(), Error> {
    match record.lifecycle {
        GroupLifecycle::Active => Ok(()),
        GroupLifecycle::Suspended(_) => Err(Failure::Refused(
            "group_state",
            format!(
                "group `{}` is suspended and takes no new assignments",
                record.id
            ),
        )
        .into()),
        GroupLifecycle::Closed(_) => {
            Err(Failure::Refused("group_state", format!("group `{}` is closed", record.id)).into())
        }
    }
}

/// Authorize structural membership writes (`roster add`, `roster retire`).
///
/// Only the general (no agent session) or a verified session holding a seat whose stored roster
/// rank is `colonel` may mutate membership; authority is never inferred from a seat's name.
fn authorize_structural(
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
            "this session holds seat `{}` in group `{}`; only a seat with rank `colonel` or \
             the general changes membership in group `{group_id}`",
            bound.name, bound.group_id
        ),
    )
    .into())
}

/// Authorize `roster update`: general, a verified session strictly above `target` on the
/// reporting chain, or a verified session whose stored roster rank is `colonel` (never self).
fn authorize_update(
    session: Option<&SessionId>,
    route: impl FnOnce(&SessionId) -> Result<Option<GroupSeatState>, Error>,
    group_id: &GroupId,
    roster: &[RosterSeat],
    target: &RosterSeat,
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
    if bound.group_id != *group_id {
        return Err(Failure::Refused(
            "card_writer_not_on_line",
            format!(
                "this session is bound in group `{}`, not `{group_id}`",
                bound.group_id
            ),
        )
        .into());
    }
    let is_colonel = roster
        .iter()
        .any(|entry| entry.name == bound.name && entry.role == Rank::Colonel.as_str());
    if bound.name != target.name && (is_colonel || card_rule::above(roster, &bound.name, target)) {
        return Ok(bound.name);
    }
    Err(Failure::Refused(
        "card_writer_not_on_line",
        format!(
            "only a seat above `{}` on the reporting line, the colonel, or the general can \
             update this seat",
            target.name
        ),
    )
    .into())
}

fn parse_brief_edits(
    group: &str,
    seat: &str,
    title: Option<&str>,
    brief_lines: &[String],
    brief_stdin: Option<&[u8]>,
) -> Result<Vec<OwnedEdit>, Error> {
    let mut seen_labels = HashSet::new();
    let mut edits = Vec::new();

    if let Some(raw_title) = title {
        let normalized = normalize_title(group, seat, raw_title)?;
        seen_labels.insert("title".to_owned());
        edits.push(OwnedEdit {
            label: "title".to_owned(),
            text: normalized,
        });
    }

    for (index, raw_line) in brief_lines.iter().enumerate() {
        let (label, text) = card_rule::parse_line(raw_line, index + 1, V2_RESERVED_LABELS)?;
        if !seen_labels.insert(label.to_owned()) {
            return Err(Failure::Refused(
                "card_label_repeated",
                format!("brief label `{label}` occurs more than once"),
            )
            .into());
        }
        let text = if label == "title" && !text.is_empty() {
            normalize_title(group, seat, text)?
        } else {
            text.to_owned()
        };
        edits.push(OwnedEdit {
            label: label.to_owned(),
            text,
        });
    }

    if let Some(bytes) = brief_stdin {
        let parsed =
            card_rule::into_owned(card_rule::parse_with_reserved(bytes, V2_RESERVED_LABELS)?);
        for mut edit in parsed {
            if !seen_labels.insert(edit.label.clone()) {
                return Err(Failure::Refused(
                    "card_label_repeated",
                    format!("brief label `{}` occurs more than once", edit.label),
                )
                .into());
            }
            if edit.label == "title" && !edit.text.is_empty() {
                edit.text = normalize_title(group, seat, &edit.text)?;
            }
            edits.push(edit);
        }
    }

    Ok(edits)
}

/// Normalize a seat title to have exactly one `[<group>]` prefix and `<seat>:` label.
pub(crate) fn normalize_title(group: &str, seat: &str, raw: &str) -> Result<String, Error> {
    if raw.chars().any(char::is_control) {
        return Err(Failure::Usage(
            "invalid_title",
            "seat title must be single-line text without control characters".to_owned(),
        )
        .into());
    }
    let mut rest = raw.trim();
    while let Some(after_open) = rest.strip_prefix('[') {
        let Some(close) = after_open.find(']') else {
            break;
        };
        let tag = &after_open[..close];
        if tag.is_empty()
            || !tag
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            break;
        }
        rest = after_open[close + 1..].trim_start();
    }
    if rest.is_empty() {
        return Err(Failure::Usage(
            "invalid_title",
            "seat title must include a short scope after the group prefix".to_owned(),
        )
        .into());
    }
    let seat_prefix = format!("{seat}:");
    if rest.starts_with(&seat_prefix) {
        Ok(format!("[{group}] {rest}"))
    } else {
        Ok(format!("[{group}] {seat}: {rest}"))
    }
}

/// The live chat title of one seat, with exactly one `[<group>]` prefix.
pub(super) fn live_title(group: &GroupSnapshot<'_>, seat_id: &str) -> Result<String, Error> {
    let record = group.record();
    let roster = group.roster().seats()?;
    let seat = find_exact_seat(&roster, seat_id, record.id.as_str())?;
    let stored_units = group.roster().units()?;
    let plan = load_expanded_plan(group);
    let unit = effective_unit(seat, &stored_units, plan.as_ref());
    let card = group.cards().get(&seat.name)?;
    Ok(resolve_live_title(
        record.id.as_str(),
        seat,
        unit.as_deref(),
        record.title.as_deref(),
        card.as_ref(),
    ))
}

fn resolve_live_title(
    group: &str,
    seat: &RosterSeat,
    unit: Option<&str>,
    group_title: Option<&str>,
    card: Option<&FiledCard>,
) -> String {
    if let Some(filed) = card
        && let Some(line) = filed.lines.iter().find(|entry| entry.label == "title")
        && let Ok(normalized) = normalize_title(group, &seat.name, &line.text)
    {
        return normalized;
    }
    let scope = if seat.role == Rank::Colonel.as_str() {
        group_title
            .or(unit)
            .or(seat.record.as_deref())
            .unwrap_or(seat.role.as_str())
    } else {
        unit.or(seat.workspace.as_deref())
            .or(seat.record.as_deref())
            .unwrap_or(seat.role.as_str())
    };
    format!("[{group}] {}: {scope}", seat.name)
}

/// Refuse retiring `seat` while a live `group start` run is sending its host requests.
///
/// A run holds the seat's start lock from before it reserves a start until the host's last reply is
/// recorded, and it reserves only inside a write transaction. Probing the lock from the retiring
/// transaction is therefore enough: no reservation can appear before the retirement commits, and a
/// later run finds the seat retired. The probe never waits, so it cannot deadlock with a run that
/// holds the lock and waits to write. A request left by a run that died holds no lock.
pub(super) fn guard_start_in_flight(
    store: &HomeStore,
    group: &GroupTx<'_>,
    seat: &str,
) -> Result<(), Error> {
    let starting = group
        .seat_start(seat)?
        .is_some_and(|start| start.state == SeatStartState::Starting);
    if starting {
        store.hold_seat_start(group.group_id(), seat, || Ok(()))?;
    }
    Ok(())
}

fn occupied_obligations(
    group: &GroupTx<'_>,
    roster: &[RosterSeat],
    seat: &str,
    now: i64,
) -> Result<Vec<String>, Error> {
    let mut blockers = Vec::new();
    let retired = retired_set_tx(group)?;

    let active_reports: Vec<&str> = roster
        .iter()
        .filter(|entry| {
            entry.name != seat
                && entry.reports_to.as_deref() == Some(seat)
                && !retired.contains(&entry.name)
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

fn load_expanded_plan(group: &GroupSnapshot<'_>) -> Option<ExpandedPlan> {
    let stored = group.plan().ok().flatten()?;
    let decoded = plan::decode_plan(stored.plan.as_bytes()).ok()?;
    plan::validate_plan(&decoded).ok()
}

fn plan_unit_for_tx(group: &GroupTx<'_>, seat: &str) -> Option<String> {
    let stored = group.plan().ok().flatten()?;
    let decoded = plan::decode_plan(stored.plan.as_bytes()).ok()?;
    let expanded = plan::validate_plan(&decoded).ok()?;
    expanded
        .seats
        .into_iter()
        .find(|entry| entry.name == seat)
        .and_then(|entry| entry.unit)
}

fn effective_unit(
    seat: &RosterSeat,
    stored_units: &BTreeMap<String, String>,
    plan: Option<&ExpandedPlan>,
) -> Option<String> {
    if let Some(unit) = stored_units.get(&seat.name) {
        return Some(unit.clone());
    }
    if let Some(expanded) = plan
        && let Some(entry) = expanded.seats.iter().find(|entry| entry.name == seat.name)
    {
        return entry.unit.clone();
    }
    None
}

fn matches_unit(
    seat: &RosterSeat,
    unit: Option<&str>,
    plan: Option<&ExpandedPlan>,
    wanted: &str,
) -> bool {
    if unit == Some(wanted) {
        return true;
    }
    if seat.assigned_workspace_names().any(|ws| ws == wanted) {
        return true;
    }
    let (Some(mut current), Some(expanded)) = (unit, plan) else {
        return false;
    };
    let mut hops = 0usize;
    while hops < expanded.units.len() {
        let Some(node) = expanded.units.iter().find(|entry| entry.id == current) else {
            break;
        };
        let Some(parent) = node.parent.as_deref() else {
            break;
        };
        if parent == wanted {
            return true;
        }
        current = parent;
        hops += 1;
    }
    false
}

fn push_live(lines: &mut Vec<SeatBriefLine>, label: &str, text: Option<String>) {
    if let Some(text) = text.filter(|value| !value.trim().is_empty()) {
        lines.push(SeatBriefLine {
            label: label.to_owned(),
            source: BriefSource::Group,
            text,
        });
    }
}

fn format_settles(effective: &grant::EffectiveSeat) -> String {
    if effective.settles.is_empty() {
        return "nothing".to_owned();
    }
    effective
        .settles
        .iter()
        .map(|entry| {
            let mut clause = format!("{} ({})", entry.class, entry.workspace);
            if let Some(limit) = &entry.limit {
                clause.push_str(": ");
                clause.push_str(limit);
            }
            clause
        })
        .collect::<Vec<_>>()
        .join("; ")
}

pub(super) fn render_brief_text(
    seat: &str,
    rank: &str,
    group: &str,
    lines: &[SeatBriefLine],
) -> String {
    let mut text = format!("Seat `{seat}` ({rank}) in group `{group}`.\n\n");
    for line in lines {
        let label = format!("{}:", line.label);
        let _ = writeln!(text, "{label:13} {}", line.text);
    }
    text
}

fn history_view(entry: SeatHistoryEntry) -> SeatHistoryView {
    SeatHistoryView {
        generation: entry.generation,
        event: entry.event.as_str(),
        session_id: entry.session_id.map(|id| id.as_str().to_owned()),
        replaced_session_id: entry.replaced_session_id.map(|id| id.as_str().to_owned()),
        at: (entry.at > 0).then(|| rfc3339(entry.at)).flatten(),
    }
}

fn start_action(group: &GroupId, seat: &str, rank: Rank) -> String {
    let opener = if rank == Rank::Colonel {
        "from the opening chat"
    } else {
        "in an agent session"
    };
    format!("join {opener}: formation --cli-version 2 mail join {seat} --group {group}")
}

#[allow(clippy::too_many_arguments)]
fn notify_brief_change(
    group: &GroupTx<'_>,
    group_id: &GroupId,
    seat: &str,
    set_labels: &[String],
    removed_labels: &[String],
    caller: &str,
    terminal: bool,
    at: i64,
) -> Result<bool, Error> {
    let labels = set_labels
        .iter()
        .chain(removed_labels)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let body = format!(
        "Your seat brief changed: {labels}. Run `formation --cli-version 2 roster show {seat} \
         --group {group_id}` to read it."
    );
    let messages = group.messages();
    let mut next = messages.next_receipt()?;
    let id = runtime::reserve_group_envelope_id(group, caller, &mut next, "roster-update")?;
    let receipt = messages.insert(caller, seat, &id, &body, at)?;
    if terminal {
        messages.mark_terminal(receipt)?;
    }
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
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
