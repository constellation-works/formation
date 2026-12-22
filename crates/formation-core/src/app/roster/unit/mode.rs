//! An external owner fences admission and supplies the inventory. A bound recipient
//! accepts that exact revision before the effective mode and plan change together.

use formation_store::contract::{WatchState, bounded_identifier};
use serde::{Deserialize, Serialize};

use super::{
    AssignableKind, BTreeSet, Ctx, Error, Failure, GroupChangeKind, GroupTx, GroupUnitRecord,
    GroupUpdate, HOME_GROUP, HashSet, HomeStore, Instant, PlatoonMode, PrivateStatus,
    RetireGroupUnit, STRUCTURAL_RULE, UnitManageKind, UpdateGroupUnit, authorize_structural,
    check_assignable, check_unit_kind, commit_plan_tx, composition, find_unit,
    guard_start_in_flight, occupied_obligations, plan, retired_set_tx, seed_units_from_plan_tx,
};
use crate::app::redact::persisted;
use crate::runtime;

/// A structural request, an owner inventory or a receiver acknowledgement.
pub struct ModeRequest {
    /// Deployed platoon.
    pub id: String,
    /// Requested mode.
    pub mode: PlatoonMode,
    /// Revision against which the owner reconciled the inventory.
    pub receipt_revision: Option<u64>,
    /// Bounded JSON inventory.
    pub receipt: Vec<u8>,
    /// Exact inventory revision accepted by the receiver.
    pub accept: Option<u64>,
}

/// Last durable checkpoint, including the original owners and retained holds.
#[derive(Serialize, Deserialize)]
pub struct ModeState {
    group: String,
    unit: String,
    revision: u64,
    requested: PlatoonMode,
    effective: PlatoonMode,
    lieutenant: String,
    inventory: Option<Inventory>,
    blockers: Vec<String>,
    release_holds: Vec<String>,
    accepted_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    receiver_generation: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lieutenant_generation: Option<u64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {
    id: String,
    owner: String,
    running: bool,
    handoff: Option<String>,
    worktree: String,
    candidate: Option<Candidate>,
    holds: BTreeSet<String>,
    reservation: Option<String>,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Candidate {
    branch: String,
    head: String,
    checks: String,
    next_action: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    attention_owner: String,
    receiver: String,
    drain_idle: bool,
    attention_watch: String,
    ci_watch: String,
    admission_fence: String,
    #[serde(default)]
    helper_results: std::collections::BTreeMap<String, String>,
    tasks: Vec<Task>,
}

impl Inventory {
    fn reconcile(
        &self,
        previous: Option<&Self>,
        state: &ModeState,
        squads: &[&GroupUnitRecord],
    ) -> Result<Vec<String>, Error> {
        if empty(&self.admission_fence)
            || !bounded_identifier(&self.receiver)
            || !bounded_identifier(&self.attention_owner)
            || self
                .helper_results
                .keys()
                .any(|name| !bounded_identifier(name))
        {
            return Err(refuse(
                "supply the external admission fence, attention owner and receiver",
            ));
        }
        let mut blockers = Vec::new();
        if self.attention_owner != state.lieutenant {
            blockers.push(format!(
                "coordinate attention with {}",
                self.attention_owner
            ));
        }
        if empty(&self.attention_watch) || empty(&self.ci_watch) {
            blockers.push("verify attention and ci coverage on the lieutenant".into());
        }
        let attack = state.requested == PlatoonMode::Attack;
        if attack {
            if !squads
                .iter()
                .any(|squad| squad.commander_seat.as_ref() == Some(&self.receiver))
            {
                blockers.push("stage a receiving squad under the platoon".into());
            }
        } else {
            if self.receiver != state.lieutenant {
                return Err(refuse("the lieutenant must receive defensive work"));
            }
            if self.drain_idle {
                blockers.push("drain idle: confirm external operator policy".into());
            }
        }
        let mut ids = BTreeSet::new();
        let mut reservations = BTreeSet::new();
        for task in &self.tasks {
            if !bounded_identifier(&task.id)
                || !ids.insert(&task.id)
                || !bounded_identifier(&task.owner)
                || empty(&task.worktree)
                || task
                    .holds
                    .iter()
                    .any(|hold| empty(hold) || hold == &self.admission_fence)
                || task.candidate.as_ref().is_some_and(|candidate| {
                    [
                        &candidate.branch,
                        &candidate.head,
                        &candidate.checks,
                        &candidate.next_action,
                    ]
                    .iter()
                    .any(|value| empty(value))
                })
            {
                return Err(refuse("incomplete or duplicate task, hold or candidate"));
            }
            if task.running || task.handoff.as_deref().is_none_or(empty) {
                blockers.push(format!(
                    "{} remains with {} pending handoff evidence",
                    task.id, task.owner
                ));
            }
            if attack
                && !task.reservation.as_ref().is_some_and(|reservation| {
                    task.holds.contains(reservation) && reservations.insert(reservation)
                })
            {
                blockers.push(format!("{} needs a drain reservation", task.id));
            }
        }
        if let Some(old) = previous {
            if old.admission_fence != self.admission_fence {
                return Err(refuse("keep the original admission fence"));
            }
            for prior in &old.tasks {
                let Some(current) = self.tasks.iter().find(|item| item.id == prior.id) else {
                    return Err(refuse("a previously held task is missing"));
                };
                if current.owner != prior.owner
                    || current.worktree != prior.worktree
                    || prior.candidate.as_ref().is_some_and(|previous_candidate| {
                        current.candidate.as_ref().is_none_or(|candidate| {
                            candidate.branch != previous_candidate.branch
                                || candidate.head != previous_candidate.head
                        })
                    })
                    || !prior.holds.is_subset(&current.holds)
                {
                    return Err(refuse(
                        "preserve each original owner, worktree, branch, head and hold",
                    ));
                }
            }
        }
        Ok(blockers)
    }

    /// Keep identifiers intact for subsequent reconciliation and redact the receipt text
    /// before either checkpoint storage or publication into a squad retirement summary.
    fn redact_text(&mut self, env: &crate::Env) {
        self.attention_watch = persisted(env, &self.attention_watch);
        self.ci_watch = persisted(env, &self.ci_watch);
        for result in self.helper_results.values_mut() {
            *result = persisted(env, result);
        }
        for task in &mut self.tasks {
            if let Some(handoff) = &mut task.handoff {
                *handoff = persisted(env, handoff);
            }
            if let Some(candidate) = &mut task.candidate {
                candidate.checks = persisted(env, &candidate.checks);
                candidate.next_action = persisted(env, &candidate.next_action);
            }
        }
    }
}

fn refuse(message: &str) -> Error {
    Failure::Refused("mode_handoff", message.to_owned()).into()
}

fn empty(value: &str) -> bool {
    value.trim().is_empty()
}

fn generation(group: &GroupTx<'_>, seat: &str) -> Result<Option<u64>, Error> {
    Ok(group
        .seats()
        .get(seat)?
        .filter(|current| current.retired_at.is_none() && current.session_id.is_some())
        .map(|current| current.generation))
}

pub(in crate::app::roster) fn pending(raw: &str) -> Result<bool, Error> {
    let state =
        serde_json::from_str::<ModeState>(raw).map_err(|_| refuse("corrupt mode checkpoint"))?;
    Ok(state.accepted_by.is_none())
}

pub(in crate::app) fn requested_mode(raw: &str) -> Result<Option<PlatoonMode>, Error> {
    let state =
        serde_json::from_str::<ModeState>(raw).map_err(|_| refuse("corrupt mode checkpoint"))?;
    Ok(state.accepted_by.is_none().then_some(state.requested))
}

fn checkpoint(group: &GroupTx<'_>, unit: &str) -> Result<Option<ModeState>, Error> {
    group
        .mode_checkpoint(unit)?
        .map(|raw| serde_json::from_str(&raw))
        .transpose()
        .map_err(|_| refuse("corrupt mode checkpoint"))
}

pub(super) fn guard_pending(group: &GroupTx<'_>, unit: &str) -> Result<(), Error> {
    if checkpoint(group, unit)?.is_some_and(|state| state.accepted_by.is_none()) {
        return Err(refuse("resolve the pending mode handoff first"));
    }
    Ok(())
}

pub(in crate::app::roster) fn update(
    ctx: &Ctx<'_>,
    request: ModeRequest,
) -> Result<ModeState, Error> {
    let (store, id) = composition::resolve_home_group(ctx.env, HOME_GROUP)?;
    let session = composition::known_session(ctx.env)?;
    let now = (ctx.clock)();
    let at = now.unix_timestamp();
    let start = Instant::now();
    store.write(|tx| {
        let record = tx
            .groups()
            .get(&id)?
            .ok_or_else(|| Failure::GroupNotFound(id.to_string()))?;
        check_assignable(&record, AssignableKind::Unit)?;
        let group = tx.group(&id)?;
        let roster = group.roster().seats()?;
        seed_units_from_plan_tx(&group, at)?;
        let units = group.units()?;
        let target = find_unit(&units, &request.id, id.as_str())?;
        check_unit_kind(target, UnitManageKind::Platoon)?;
        if target.retired_at.is_some() {
            return Err(refuse("platoon retired"));
        }
        let effective = target
            .mode
            .ok_or_else(|| refuse("missing effective mode"))?;
        let lieutenant = target
            .commander_seat
            .clone()
            .ok_or_else(|| refuse("missing lieutenant"))?;
        let prior = checkpoint(&group, &request.id)?.filter(|checkpoint| {
            checkpoint.effective == effective || checkpoint.accepted_by.is_none()
        });
        let bound = session
            .as_ref()
            .map(|session_id| tx.session_route(session_id))
            .transpose()?
            .flatten()
            .filter(|seat| seat.group_id == id);
        let accepting = request.accept.is_some();
        let receiver = prior
            .as_ref()
            .and_then(|checkpoint| checkpoint.inventory.as_ref())
            .map(|inventory| inventory.receiver.as_str());
        let actor = if bound
            .as_ref()
            .is_some_and(|seat| Some(seat.name.as_str()) == receiver)
            && request.receipt_revision.is_none()
            && (accepting
                || prior
                    .as_ref()
                    .is_some_and(|checkpoint| checkpoint.requested == request.mode))
        {
            bound
                .map(|seat| seat.name)
                .ok_or_else(|| refuse("missing receiver"))?
        } else {
            if accepting {
                return Err(refuse("only the bound receiving seat may accept"));
            }
            authorize_structural(
                session.as_ref(),
                |session_id| tx.session_route(session_id),
                &id,
                &roster,
                STRUCTURAL_RULE,
            )?
        };
        let pending = prior
            .as_ref()
            .is_some_and(|checkpoint| checkpoint.accepted_by.is_none());
        if pending
            && prior.as_ref().is_some_and(|checkpoint| {
                checkpoint.requested != request.mode
                    || checkpoint.effective != effective
                    || checkpoint.lieutenant != lieutenant
            })
        {
            return Err(refuse(
                "resume the existing handoff with its original lieutenant",
            ));
        }
        if request.receipt_revision.is_none()
            && !accepting
            && (pending || request.mode == effective)
        {
            if let Some(mut state) = prior {
                state.revision = record.revision;
                return Ok(state);
            }
            return Err(refuse("mode already effective"));
        }
        if !pending && (accepting || request.receipt_revision.is_some()) {
            return Err(refuse("request a mode change first"));
        }
        let mut state = prior.filter(|_| pending).unwrap_or(ModeState {
            group: id.to_string(),
            unit: request.id.clone(),
            revision: record.revision,
            requested: request.mode,
            effective,
            lieutenant,
            inventory: None,
            blockers: vec!["stop pickups and supply owner receipts".into()],
            release_holds: Vec::new(),
            accepted_by: None,
            receiver_generation: None,
            lieutenant_generation: None,
        });
        let squads: Vec<_> = units
            .iter()
            .filter(|squad| {
                squad.parent_id.as_ref() == Some(&request.id) && squad.retired_at.is_none()
            })
            .collect();
        if let Some(revision) = request.receipt_revision {
            if revision != record.revision {
                return Err(refuse("stale group revision"));
            }
            let inventory: Inventory = serde_json::from_slice(&request.receipt)
                .map_err(|error| refuse(&format!("invalid receipt: {error}")))?;
            state.blockers = inventory.reconcile(state.inventory.as_ref(), &state, &squads)?;
            state.receiver_generation = generation(&group, &inventory.receiver)?;
            state.lieutenant_generation = generation(&group, &state.lieutenant)?;
            if state.receiver_generation.is_none() || state.lieutenant_generation.is_none() {
                state
                    .blockers
                    .push("bind both receiver and lieutenant before pickup".into());
            }
            state.inventory = Some(inventory);
        }
        if let Some(inventory) = &mut state.inventory {
            inventory.redact_text(ctx.env);
        }
        if let Some(revision) = request.accept {
            if revision != record.revision
                || state.revision != revision
                || !state.blockers.is_empty()
            {
                return Err(refuse(
                    "refresh stale or blocked inventory before acceptance",
                ));
            }
            let inventory = state
                .inventory
                .as_ref()
                .ok_or_else(|| refuse("missing inventory"))?;
            if generation(&group, &inventory.receiver)? != state.receiver_generation
                || generation(&group, &state.lieutenant)? != state.lieutenant_generation
            {
                return Err(refuse("refresh inventory after occupant change"));
            }
            let watches = group.watch().list()?;
            if watches.iter().any(|watch| {
                watch.recipient == state.lieutenant
                    && matches!(watch.name.as_str(), "attention" | "ci")
                    && watch.state != WatchState::On
            }) {
                return Err(refuse("resolve paused local watches before acceptance"));
            }
            state.release_holds.push(inventory.admission_fence.clone());
            state.effective = request.mode;
            state.accepted_by = Some(actor.clone());
        }
        let updated = tx.groups().update(
            &id,
            &GroupUpdate {
                expected_revision: record.revision,
                kind: GroupChangeKind::Update,
                title: None,
                actor: Some(&actor),
                reason: if accepting {
                    "unit mode accepted"
                } else {
                    "unit mode requested"
                },
                at,
                affected_ids: std::slice::from_ref(&request.id),
                evidence_refs: &state.release_holds,
            },
        )?;
        state.revision = updated.revision;
        let group = tx.group(&id)?;
        if accepting {
            publish(&store, &group, target, &squads, &state, at)?;
        }
        for blocker in &mut state.blockers {
            *blocker = persisted(ctx.env, blocker);
        }
        group.save_mode_checkpoint(
            &request.id,
            &serde_json::to_string(&state).map_err(|_| refuse("cannot encode checkpoint"))?,
        )?;
        runtime::record_group_transaction(
            ctx,
            &group,
            runtime::AuditAction::new("unit update", []),
            runtime::AuditCaller {
                seat: &actor,
                terminal: session.is_none(),
            },
            &request.id,
            now,
            start,
        )?;
        Ok(state)
    })
}

fn publish(
    store: &HomeStore,
    group: &GroupTx<'_>,
    target: &GroupUnitRecord,
    squads: &[&GroupUnitRecord],
    state: &ModeState,
    at: i64,
) -> Result<(), Error> {
    let stored = group.plan()?.ok_or_else(|| refuse("missing group plan"))?;
    let mut plan =
        plan::decode_plan(stored.plan.as_bytes()).map_err(|_| refuse("unreadable plan"))?;
    let entry = plan
        .units
        .iter_mut()
        .find(|unit| unit.id == state.unit)
        .ok_or_else(|| refuse("platoon missing from plan"))?;
    entry.mode = Some(state.effective);
    let inventory = state
        .inventory
        .as_ref()
        .ok_or_else(|| refuse("missing inventory"))?;
    if state.effective == PlatoonMode::Attack {
        let squad = squads
            .iter()
            .find(|squad| squad.commander_seat.as_ref() == Some(&inventory.receiver))
            .ok_or_else(|| refuse("missing receiver squad"))?;
        group.activate_squad(&squad.unit_id)?;
    } else {
        let roster = group.roster().seats()?;
        let retired = retired_set_tx(group)?;
        let retiring: HashSet<_> = squads
            .iter()
            .filter_map(|squad| squad.commander_seat.as_deref())
            .collect();
        for squad in squads {
            let seat = squad
                .commander_seat
                .as_deref()
                .ok_or_else(|| refuse("missing sergeant"))?;
            guard_start_in_flight(store, group, seat)?;
            if !occupied_obligations(group, &roster, seat, &retiring, &retired, at)?.is_empty() {
                return Err(refuse("resolve squad obligations first"));
            }
            let mut results = Vec::new();
            for helper in group.unit_privates(Some(&squad.unit_id))? {
                if helper.status == PrivateStatus::Active {
                    let result = super::validate_pickup_text(
                        inventory
                            .helper_results
                            .get(&helper.private_id)
                            .map(String::as_str),
                        "helper-results",
                        true,
                    )?;
                    results.push(format!("{}: {result}", helper.private_id));
                }
            }
            let summary = if results.is_empty() {
                "none outstanding".to_owned()
            } else {
                results.join("; ")
            };
            group.retire_unit(&RetireGroupUnit {
                unit_id: &squad.unit_id,
                retired_at: at,
                retired_by: &state.lieutenant,
                retire_reason: Some("mode handoff"),
                pickup_claims: "accepted in mode checkpoint",
                pickup_evidence: &state.release_holds,
                pickup_worktree: "accepted in mode checkpoint",
                pickup_helper_results: &summary,
                pickup_owner: &state.lieutenant,
            })?;
            if let Some(existing) = group.seats().get(seat)? {
                group.seats().retire(seat, existing.generation, at)?;
            } else {
                group.seats().retire_planned(seat, at)?;
            }
            group.drop_planned_starts(&[seat.to_owned()])?;
            group.invalidate_start_assignments(&[seat.to_owned()])?;
            plan.units.retain(|unit| unit.id != squad.unit_id);
        }
    }
    group.update_unit(&UpdateGroupUnit {
        unit_id: &target.unit_id,
        kind: target.kind,
        parent_id: target.parent_id.as_deref(),
        commander_seat: target.commander_seat.as_deref(),
        repo: target.repo.as_deref(),
        provider: target.provider.as_deref(),
        mode: Some(state.effective),
    })?;
    commit_plan_tx(group, &plan, state.revision)
}
