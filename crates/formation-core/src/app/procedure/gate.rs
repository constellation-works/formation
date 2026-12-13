//! Join and close share the caller's room transaction.

use cw_base::Error;
use formation_store::contract::{
    CloseProcedurePhase, NewProcedureHandoff, ProcedureHandoffItem, ProcedurePhase as Phase,
    ProcedurePhaseState as State,
};
use formation_store::{SessionId, Tx};
use time::OffsetDateTime;

use super::{Summary, refused, resolve};

/// Explicit exception to clean close. Each pending obligation must appear exactly once.
pub struct Handoff {
    /// Named successor.
    pub owner: String,
    /// Reason for incomplete close.
    pub reason: String,
    /// Exact pending identities and a next action for each.
    pub items: Vec<ProcedureHandoffItem>,
}

impl Summary {
    /// Template for an incomplete close. The caller must fill every next action.
    pub fn pending(&self) -> Vec<ProcedureHandoffItem> {
        self.close
            .obligations
            .iter()
            .filter(|item| !item.satisfied())
            .map(|item| {
                let status = if self.incarnation.is_none() {
                    "absent"
                } else {
                    item.status.map_or("pending", |status| status.as_str())
                };
                ProcedureHandoffItem {
                    seat: self.seat.clone(),
                    incarnation: self.incarnation,
                    phase: Phase::Close,
                    workspace: item.workspace.clone(),
                    step_id: item.step_id.clone(),
                    step_revision: Some(item.step_revision.clone()),
                    status: status.to_owned(),
                    next_action: String::new(),
                }
            })
            .collect()
    }
}

pub(crate) fn join(
    tx: &Tx<'_>,
    name: &str,
    session: Option<&SessionId>,
    now: i64,
) -> Result<(), Error> {
    if tx.closure()?.is_some() {
        return Ok(());
    }
    let procedures = tx.procedures();
    if let Some(session) = session
        && let Some(old) = tx.seats().by_session(session)?
        && old != name
    {
        // Moving the binding must also invalidate the old seat's checks.
        procedures.replace_incarnation(&old, None, None, now)?;
    }
    let binding = session.map(SessionId::as_str);
    let current = if procedures
        .current_incarnation(name)?
        .is_some_and(|row| row.opened_by.is_none())
    {
        procedures.replace_incarnation(name, binding, Some(name), now)?
    } else {
        procedures.open_incarnation(name, binding, Some(name), now)?
    };
    procedures.open_phase_run(name, current.incarnation, Phase::Start, Some(name), now)?;
    Ok(())
}

/// Return a business refusal as data so opening shutdown survives a refused close.
/// Store errors still roll the whole transaction back.
pub(crate) fn close(
    tx: &Tx<'_>,
    actor: &str,
    authenticated: bool,
    now: OffsetDateTime,
    handoff: Option<&Handoff>,
) -> Result<Result<(), Error>, Error> {
    let at = now.unix_timestamp();
    let roster = tx.roster().seats()?;
    let procedures = tx.procedures();
    if !authenticated
        && (handoff.is_some()
            || procedures.active_bindings()?.iter().any(|binding| {
                binding.phase == Phase::Close
                    && roster.iter().any(|seat| seat.role == binding.role.as_str())
            }))
    {
        return Err(refused("closing procedures require a bound session"));
    }
    let mut plans = Vec::new();
    let mut pending = Vec::new();
    for seat in &roster {
        if tx.seats().seen(&seat.name)?.is_some() {
            let current = match procedures.current_incarnation(&seat.name)? {
                Some(row) => row,
                None => procedures.open_incarnation(&seat.name, None, Some(&seat.name), at)?,
            };
            procedures.open_phase_run(
                &seat.name,
                current.incarnation,
                Phase::Close,
                Some(actor),
                at,
            )?;
        }
        let plan = resolve(&procedures.read(), seat)?;
        pending.extend(plan.pending());
        plans.push(plan);
    }
    if !pending.is_empty() {
        let Some(handoff) = handoff.filter(|value| covers(value, pending)) else {
            return Ok(Err(refused(
                "closing duties remain: supply evidence or a complete handoff",
            )));
        };
        let actions = handoff
            .items
            .iter()
            .map(|item| item.next_action.clone())
            .collect::<Vec<_>>();
        procedures.record_handoff(&NewProcedureHandoff {
            owner: &handoff.owner,
            reason: &handoff.reason,
            unresolved_items: &handoff.items,
            next_actions: &actions,
            recorded_by: actor,
            recorded_at: at,
            recorded_at_ns: i64::from(now.nanosecond()),
        })?;
    } else if handoff.is_some() {
        return Ok(Err(refused("no unresolved closing duties to hand off")));
    }
    for (seat, plan) in roster.iter().zip(plans) {
        // An unclaimed history row pins absent seats without manufacturing a join.
        let id = match plan.incarnation {
            Some(id) => id,
            None => {
                procedures
                    .open_incarnation(&seat.name, None, None, at)?
                    .incarnation
            }
        };
        for (phase, progress) in [(Phase::Start, plan.start), (Phase::Close, plan.close)] {
            if progress.pinned {
                continue;
            }
            procedures.open_phase_run(&seat.name, id, phase, Some(actor), at)?;
            let state = if progress.state == State::Open {
                State::Incomplete
            } else {
                progress.state
            };
            procedures.close_phase_run(&CloseProcedurePhase {
                seat: &seat.name,
                incarnation: id,
                phase,
                state,
                pinned_catalog_revision: progress.revision,
                pinned_workspaces: &seat.assigned_workspaces(),
                closed_by: Some(actor),
                closed_at: at,
            })?;
        }
    }
    tx.close_room(at, actor)?;
    Ok(Ok(()))
}

fn covers(handoff: &Handoff, mut pending: Vec<ProcedureHandoffItem>) -> bool {
    if handoff.owner.trim().is_empty()
        || handoff.reason.trim().is_empty()
        || handoff.items.len() != pending.len()
    {
        return false;
    }
    for item in &handoff.items {
        if item.next_action.trim().is_empty() {
            return false;
        }
        let mut key = item.clone();
        key.next_action.clear();
        let Some(index) = pending.iter().position(|row| row == &key) else {
            return false;
        };
        pending.swap_remove(index);
    }
    true
}
