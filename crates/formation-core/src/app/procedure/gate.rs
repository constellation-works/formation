//! Join and close share the caller's room transaction.

use cw_base::{Error, Kind};
use formation_store::contract::identifier;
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
    pub items: Vec<HandoffItem>,
}

/// One unresolved closing duty named by the closer. Identity, status and revision come
/// from the plan inside the close transaction, never from the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandoffItem {
    /// Seat owning the duty.
    pub seat: String,
    /// Assigned workspace, or none for seat scope.
    pub workspace: Option<String>,
    /// Whether this is an assigned-workspace duty without an assignment.
    pub missing_assignment: bool,
    /// Stable step name.
    pub step_id: String,
    /// What the handoff owner does next.
    pub next_action: String,
}

impl HandoffItem {
    /// Parse `SEAT/STEP`, `SEAT/WORKSPACE/STEP` or `SEAT/@missing-workspace/STEP`, the
    /// forms status and refusals print.
    pub fn parse(text: &str, next_action: String) -> Result<Self, Error> {
        let parts = text.split('/').collect::<Vec<_>>();
        let (seat, workspace, step, missing_assignment) = match parts.as_slice() {
            [seat, step] => (*seat, None, *step, false),
            [seat, "@missing-workspace", step] => (*seat, None, *step, true),
            [seat, workspace, step] => (*seat, Some(*workspace), *step, false),
            _ => ("", None, "", false),
        };
        if !identifier(seat) || !identifier(step) || !workspace.is_none_or(identifier) {
            return Err(Error::new(
                Kind::Usage,
                "invalid_handoff_item",
                std::io::Error::other(format!(
                    "invalid --unresolved `{text}`: use SEAT/STEP, SEAT/WORKSPACE/STEP or \
                     SEAT/@missing-workspace/STEP as `formation procedure list \
                     --phase close` prints them"
                )),
            ));
        }
        Ok(Self {
            seat: seat.to_owned(),
            workspace: workspace.map(str::to_owned),
            missing_assignment,
            step_id: step.to_owned(),
            next_action,
        })
    }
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
                    missing_assignment: item.missing_assignment,
                    step_id: item.step_id.clone(),
                    step_revision: Some(item.step_revision.clone()),
                    status: status.to_owned(),
                    next_action: String::new(),
                }
            })
            .collect()
    }
}

/// The `SEAT/STEP` or `SEAT/WORKSPACE/STEP` name of one obligation.
pub fn item(seat: &str, workspace: Option<&str>, step_id: &str) -> String {
    match workspace {
        Some(workspace) => format!("{seat}/{workspace}/{step_id}"),
        None => format!("{seat}/{step_id}"),
    }
}

/// Name an obligation, including the unassigned workspace scope.
pub fn obligation_item(
    seat: &str,
    workspace: Option<&str>,
    step_id: &str,
    missing: bool,
) -> String {
    if missing {
        format!("{seat}/@missing-workspace/{step_id}")
    } else {
        item(seat, workspace, step_id)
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
        let Some(handoff) = handoff else {
            return Ok(Err(pending_refusal(&pending)));
        };
        let items = match matched(handoff, pending) {
            Ok(items) => items,
            Err(error) => return Ok(Err(error)),
        };
        let actions = items
            .iter()
            .map(|item| item.next_action.clone())
            .collect::<Vec<_>>();
        procedures.record_handoff(&NewProcedureHandoff {
            owner: handoff.owner.trim(),
            reason: handoff.reason.trim(),
            unresolved_items: &items,
            next_actions: &actions,
            recorded_by: actor,
            recorded_at: at,
            recorded_at_ns: i64::from(now.nanosecond()),
        })?;
    } else if handoff.is_some() {
        return Ok(Err(Error::new(
            Kind::Refused,
            "handoff_mismatch",
            std::io::Error::other(
                "no unresolved closing duties to hand off: close without the handoff flags",
            ),
        )));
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

fn names(items: &[ProcedureHandoffItem]) -> String {
    items
        .iter()
        .map(|row| {
            format!(
                "{} ({})",
                obligation_item(
                    &row.seat,
                    row.workspace.as_deref(),
                    &row.step_id,
                    row.missing_assignment
                ),
                row.status
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn pending_refusal(pending: &[ProcedureHandoffItem]) -> Error {
    Error::new(
        Kind::Refused,
        "closing_duties_pending",
        std::io::Error::other(format!(
            "closing duties remain: {}; record evidence with `formation procedure report` \
             or `verify`, or close incomplete with --handoff-owner, --handoff-reason and one \
             --unresolved ITEM --next-action TEXT pair per item",
            names(pending)
        )),
    )
}

fn mismatch(message: String) -> Error {
    Error::new(
        Kind::Refused,
        "handoff_mismatch",
        std::io::Error::other(message),
    )
}

/// Fill each named item from the plan. Every pending duty must appear exactly once.
fn matched(
    handoff: &Handoff,
    mut pending: Vec<ProcedureHandoffItem>,
) -> Result<Vec<ProcedureHandoffItem>, Error> {
    if handoff.owner.trim().is_empty() || handoff.reason.trim().is_empty() {
        return Err(mismatch(
            "an incomplete close needs a nonblank --handoff-owner and --handoff-reason".to_owned(),
        ));
    }
    let mut items = Vec::new();
    for named in &handoff.items {
        let name = obligation_item(
            &named.seat,
            named.workspace.as_deref(),
            &named.step_id,
            named.missing_assignment,
        );
        if named.next_action.trim().is_empty() {
            return Err(mismatch(format!("--next-action for {name} is blank")));
        }
        let Some(index) = pending.iter().position(|row| {
            row.seat == named.seat
                && row.workspace == named.workspace
                && row.missing_assignment == named.missing_assignment
                && row.step_id == named.step_id
        }) else {
            return Err(mismatch(format!(
                "{name} is not an unresolved closing duty (or is named twice); \
                 see `formation procedure list --phase close`"
            )));
        };
        let mut row = pending.remove(index);
        row.next_action = named.next_action.trim().to_owned();
        items.push(row);
    }
    if !pending.is_empty() {
        return Err(mismatch(format!(
            "the handoff omits unresolved closing duties: {}",
            names(&pending)
        )));
    }
    Ok(items)
}
