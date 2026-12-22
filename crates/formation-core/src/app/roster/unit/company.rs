//! Revision-fenced changes to the reporting tree.

use super::{
    AssignableKind, AuditInput, BTreeSet, Ctx, Error, ExpandedPlan, Failure, GroupChangeKind,
    GroupTx, GroupUpdate, HOME_GROUP, Instant, NewGroupUnit, PlanUnit, PlatoonPlan, Rank,
    RequestState, RetireGroupUnit, RosterSeat, SEAT_ID_EXAMPLE, STRUCTURAL_RULE, Serialize,
    UNIT_ID_RESERVED, UnitKind, authorize_structural, check_assignable, commit_plan_tx,
    composition, guard_start_in_flight, plan, seed_units_from_plan_tx, unit_diff_ids,
    validate_required_text, validate_seat_id, validate_unit_id,
};
use crate::app::roster::plan_error;
use crate::runtime;

/// Structural operation authorized by the bound colonel.
pub enum CompanyAction {
    /// Activate a joined captain with the first platoon.
    Create {
        /// New company ID.
        company: String,
        /// First member.
        platoon: String,
        /// Prepared seat.
        captain: String,
    },
    /// Reparent an existing platoon.
    Move {
        /// Member to transfer.
        platoon: String,
        /// Receiving company or battalion.
        parent: String,
    },
    /// Return all members to the battalion.
    Dissolve(String),
    /// Requeue missing notices from a committed revision.
    Retry,
}

/// A single group revision and the receiver the colonel checked.
pub struct CompanyRequest {
    /// Requested operation.
    pub action: CompanyAction,
    /// Group revision for this operation.
    pub revision: u64,
    /// Coordination duty or reason for moving.
    pub reason: Option<String>,
    /// Expected receiving occupant generation.
    pub generation: Option<u64>,
    /// Explicit approval of new workspace reach.
    pub authorize_expansion: bool,
}

/// Cutover receipt. Pending recipients can be retried by revision.
#[derive(Serialize)]
pub struct CompanyChange {
    /// Group identifier.
    pub group: String,
    /// Group revision for this operation.
    pub revision: u64,
    /// Changed routes and transferred requests.
    pub affected: Vec<String>,
    /// Seats awaiting notice pickup.
    pub pending: Vec<String>,
}

struct Cutover {
    parent: String,
    platoons: Vec<String>,
    retired: Vec<String>,
}

fn refused(code: &'static str, detail: &str) -> Error {
    Failure::Refused(code, detail.to_owned()).into()
}

fn live(group: &GroupTx<'_>, seat: &str, generation: Option<u64>) -> Result<bool, Error> {
    let Some(state) = group.seats().get(seat)? else {
        return Ok(false);
    };
    let Some(session) = state.session_id else {
        return Ok(false);
    };
    if state.retired_at.is_some() || generation.is_some_and(|expected| expected != state.generation)
    {
        return Ok(false);
    }
    group
        .seats()
        .verify_session_route(seat, state.generation, &session)
}

fn reshape(plan: &mut PlatoonPlan, action: &CompanyAction) -> Result<Cutover, Error> {
    let hq = plan
        .units
        .iter()
        .find(|unit| unit.kind == UnitKind::Battalion)
        .ok_or_else(|| refused("invalid_parent", "missing battalion"))?
        .id
        .clone();
    let (parent, platoons) = match action {
        CompanyAction::Create {
            company,
            platoon,
            captain,
        } => {
            validate_unit_id(company, UNIT_ID_RESERVED)?;
            validate_seat_id(captain, SEAT_ID_EXAMPLE)?;
            plan.units.push(PlanUnit {
                id: company.clone(),
                kind: UnitKind::Company,
                parent: Some(hq),
                seat: Some(captain.clone()),
                repo: None,
                provider: None,
                mode: None,
                model: None,
                effort: None,
                privates: vec![],
            });
            (company.clone(), vec![platoon.clone()])
        }
        CompanyAction::Move { platoon, parent } => (parent.clone(), vec![platoon.clone()]),
        CompanyAction::Dissolve(company) => {
            if !plan
                .units
                .iter()
                .any(|unit| unit.id == *company && unit.kind == UnitKind::Company)
            {
                return Err(refused("invalid_company", "expected an active company"));
            }
            let members = plan
                .units
                .iter()
                .filter(|unit| unit.parent.as_ref() == Some(company))
                .map(|unit| unit.id.clone())
                .collect();
            (hq, members)
        }
        CompanyAction::Retry => {
            return Err(refused("invalid_action", "expected a structural change"));
        }
    };
    let mut sources = BTreeSet::new();
    for id in &platoons {
        let member = plan
            .units
            .iter_mut()
            .find(|unit| unit.kind == UnitKind::Platoon && unit.id == *id)
            .ok_or_else(|| refused("invalid_platoon", "expected an active platoon"))?;
        if member.parent.as_ref() == Some(&parent) {
            return Err(refused(
                "same_parent",
                "platoon already reports to this unit",
            ));
        }
        sources.extend(member.parent.replace(parent.clone()));
    }
    let retired: Vec<_> = plan
        .units
        .iter()
        .filter(|unit| {
            unit.kind == UnitKind::Company
                && sources.contains(&unit.id)
                && !plan
                    .units
                    .iter()
                    .any(|other| other.parent.as_ref() == Some(&unit.id))
        })
        .map(|unit| unit.id.clone())
        .collect();
    plan.units.retain(|unit| !retired.contains(&unit.id));
    Ok(Cutover {
        parent,
        platoons,
        retired,
    })
}

fn commander<'a>(tree: &'a ExpandedPlan, id: &str) -> Result<&'a str, Error> {
    tree.units
        .iter()
        .find(|unit| unit.id == id)
        .and_then(|unit| unit.commander_seat.as_deref())
        .ok_or_else(|| refused("invalid_parent", "expected a commanded unit"))
}

pub(in crate::app::roster) fn change(
    ctx: &Ctx<'_>,
    request: CompanyRequest,
) -> Result<CompanyChange, Error> {
    let (store, id) = composition::resolve_home_group(ctx.env, HOME_GROUP)?;
    let session = composition::known_session(ctx.env)?
        .ok_or_else(|| refused("colonel_required", "use the bound colonel session"))?;
    let now = (ctx.clock)();
    let at = now.unix_timestamp();
    let start = Instant::now();
    let (actor, revision, affected, recipients) = store.write(|tx| {
        let group = tx.group(&id)?;
        check_assignable(group.record(), AssignableKind::Unit)?;
        let roster = group.roster().seats()?;
        let actor = authorize_structural(
            Some(&session),
            |seat| tx.session_route(seat),
            &id,
            &roster,
            STRUCTURAL_RULE,
        )?;
        if matches!(request.action, CompanyAction::Retry) {
            let entry = tx
                .groups()
                .history(&id)?
                .into_iter()
                .find(|entry| {
                    entry.revision == request.revision && entry.actor.as_ref() == Some(&actor)
                })
                .ok_or_else(|| refused("invalid_revision", "no matching cutover"))?;
            let recipients: BTreeSet<String> = entry
                .evidence_refs
                .iter()
                .filter_map(|seat| seat.strip_prefix("unit-notice:").map(str::to_owned))
                .collect();
            if recipients.is_empty() {
                return Err(refused(
                    "invalid_revision",
                    "no company notices for revision",
                ));
            }
            return Ok((actor, entry.revision, entry.affected_ids, recipients));
        }
        if group.record().revision != request.revision {
            return Err(refused(
                "stale_revision",
                "read the current group revision before retrying",
            ));
        }
        let reason = validate_required_text(request.reason.as_deref(), "reason", "missing_reason")?;
        let reason = crate::app::redact::persisted(ctx.env, &reason);
        let stored = group
            .plan()?
            .ok_or_else(|| refused("missing_plan", "requires a deployed plan"))?;
        let mut plan = plan::decode_plan(stored.plan.as_bytes()).map_err(plan_error)?;
        let before = plan::validate_plan(&plan).map_err(plan_error)?;
        seed_units_from_plan_tx(&group, at)?;
        if let CompanyAction::Create {
            company, captain, ..
        } = &request.action
            && (group.unit(company)?.is_some() || roster.iter().any(|seat| seat.name == *captain))
        {
            return Err(refused(
                "duplicate_id",
                "company and captain must be available",
            ));
        }
        let cut = reshape(&mut plan, &request.action)?;
        let after = plan::validate_plan(&plan).map_err(plan_error)?;
        let receiver = commander(&after, &cut.parent)?;
        if receiver != actor && !request.authorize_expansion {
            return Err(refused(
                "expansion_required",
                "confirm captain reach with --authorize-expansion",
            ));
        }
        if (receiver != actor && request.generation.is_none())
            || !live(&group, receiver, request.generation)?
        {
            return Err(refused(
                "receiver_required",
                "verify the bound receiver and supply --generation",
            ));
        }
        let mut recipients = BTreeSet::from([receiver.to_owned()]);
        let mut affected = unit_diff_ids(&before, &after);
        if let CompanyAction::Create {
            company, captain, ..
        } = &request.action
        {
            group.insert_unit(&NewGroupUnit {
                unit_id: company,
                kind: UnitKind::Company,
                parent_id: plan
                    .units
                    .iter()
                    .find(|unit| unit.id == *company)
                    .and_then(|unit| unit.parent.as_deref()),
                commander_seat: Some(captain),
                repo: None,
                provider: None,
                mode: None,
                scopes: &[],
                worktree: None,
                reason: Some(&reason),
                exit_condition: None,
                via_seat: Some(&actor),
                request_id: None,
                temporary: false,
                created_at: at,
                created_by: Some(&actor),
            })?;
            group.roster().upsert_seat(
                &RosterSeat {
                    name: captain.clone(),
                    role: Rank::Captain.as_str().to_owned(),
                    workspace: None,
                    workspaces: vec![],
                    model: None,
                    effort: None,
                    record: Some(company.clone()),
                    reports_to: Some(actor.clone()),
                },
                Some(company),
                None,
            )?;
        }
        let retired: BTreeSet<_> = cut
            .retired
            .iter()
            .map(|unit| commander(&before, unit))
            .collect::<Result<_, _>>()?;
        for platoon in &cut.platoons {
            super::mode::guard_pending(&group, platoon)?;
            let lt = commander(&before, platoon)?;
            let old = roster
                .iter()
                .find(|seat| seat.name == lt)
                .and_then(|seat| seat.reports_to.as_deref())
                .ok_or_else(|| refused("missing_route", "lieutenant has no superior"))?;
            let members: BTreeSet<_> = roster
                .iter()
                .filter(|seat| seat.name == lt || seat.reports_to.as_deref() == Some(lt))
                .map(|seat| seat.name.as_str())
                .collect();
            recipients.extend(members.iter().map(|seat| (*seat).to_owned()));
            if !retired.contains(old) {
                recipients.insert(old.to_owned());
            }
            group.move_platoon(platoon, lt, &cut.parent, receiver)?;
            group.invalidate_start_assignments(&[lt.to_owned()])?;
            for mut req in group.requests().list()? {
                if let RequestState::Open {
                    holder: Some(holder),
                } = &req.state
                    && holder == old
                    && old != actor
                    && (members.contains(req.asker.as_str()) || retired.contains(old))
                {
                    let next = if members.contains(req.asker.as_str()) {
                        receiver
                    } else {
                        &actor
                    };
                    affected.push(format!("{}:{old}->{next}", req.id));
                    req.state = RequestState::Open {
                        holder: Some(next.to_owned()),
                    };
                    req.updated_at = now;
                    group.requests().update(&req)?;
                    group.messages().ack_request(old, &req.id)?;
                }
            }
            for watch in group.watch().list()? {
                if watch.recipient == old
                    && (members.contains(watch.added_by.as_str()) || retired.contains(old))
                {
                    group.watch().transfer(old, receiver, &watch.name)?;
                }
            }
        }
        for company in &cut.retired {
            let captain = commander(&before, company)?;
            guard_start_in_flight(&store, &group, captain)?;
            group.retire_unit(&RetireGroupUnit {
                unit_id: company,
                retired_at: at,
                retired_by: &actor,
                retire_reason: Some(&reason),
                pickup_claims: "retained by platoons",
                pickup_evidence: std::slice::from_ref(&reason),
                pickup_worktree: "retained by platoons",
                pickup_helper_results: "no company helpers",
                pickup_owner: &actor,
            })?;
            group.roster().remove_seat(captain)?;
            group.drop_planned_starts(&[captain.to_owned()])?;
            if let Some(seat) = group.seats().get(captain)? {
                group.seats().retire(captain, seat.generation, at)?;
            } else {
                group.seats().retire_planned(captain, at)?;
            }
        }
        let refs: Vec<_> = recipients
            .iter()
            .map(|seat| format!("unit-notice:{seat}"))
            .collect();
        let updated = tx.groups().update(
            &id,
            &GroupUpdate {
                expected_revision: request.revision,
                kind: GroupChangeKind::Update,
                title: None,
                actor: Some(&actor),
                reason: &reason,
                at,
                affected_ids: &affected,
                evidence_refs: &refs,
            },
        )?;
        commit_plan_tx(&group, &plan, updated.revision)?;
        group.roster().stamp(at, Some(&actor))?;
        runtime::record_group_transaction(
            ctx,
            &group,
            runtime::AuditAction::new("unit move", [("reason", AuditInput::Redacted)]),
            runtime::AuditCaller {
                seat: &actor,
                terminal: false,
            },
            &cut.parent,
            now,
            start,
        )?;
        Ok((actor, updated.revision, affected, recipients))
    })?;
    let mut pending = Vec::new();
    for to in recipients {
        let queued = store.write(|tx| {
            let group = tx.group(&id)?;
            let key = format!("unit-move-{revision}-{to}");
            if !live(&group, &to, None)? {
                return Ok(false);
            }
            let body = format!(
                "Group {id} revision {revision} changed reporting routes. \
                 Review group history and current requests before acting."
            );
            let mail = group.messages();
            if let Some(prior) = mail.prior_delivery(&actor, &key)? {
                return Ok(prior.recipient == to && prior.body == body);
            }
            mail.insert(&actor, &to, &key, &body, at)?;
            Ok(true)
        });
        if !matches!(queued, Ok(true)) {
            pending.push(to);
        }
    }
    Ok(CompanyChange {
        group: id.to_string(),
        revision,
        affected,
        pending,
    })
}
