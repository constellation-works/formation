//! Compare resolved obligations inside the catalog or roster replacement transaction.

use cw_base::Error;
use formation_store::contract::{
    NewProcedureAttempt, ProcedureAttemptStatus as Status, ProcedurePhase as Phase,
};
use formation_store::{RosterSeat, Tx};
use std::collections::HashMap;

use super::{Summary, resolve};

pub(crate) fn plans(tx: &Tx<'_>, roster: &[RosterSeat]) -> Result<Vec<Summary>, Error> {
    let procedures = tx.procedures();
    roster
        .iter()
        .map(|seat| resolve(&procedures.read(), seat))
        .collect()
}

pub(crate) fn changes(
    tx: &Tx<'_>,
    before: &[Summary],
    roster: &[RosterSeat],
    actor: &str,
    now: i64,
) -> Result<HashMap<String, String>, Error> {
    let after = plans(tx, roster)?;
    let mut notices = HashMap::new();
    for plan in &after {
        let prior = before.iter().find(|old| old.seat == plan.seat);
        let mut changed = Vec::new();
        for (phase, current, old) in [
            (Phase::Start, &plan.start, prior.map(|row| &row.start)),
            (Phase::Close, &plan.close, prior.map(|row| &row.close)),
        ] {
            let previous = old.map_or(&[][..], |progress| progress.obligations.as_slice());
            if current.pinned || current.obligations == previous {
                continue;
            }
            changed.push(phase.as_str());
            // Reintroducing an identical retired key must not resurrect its old success.
            for item in &current.obligations {
                if item.missing_assignment || item.status.is_none() || previous.contains(item) {
                    continue;
                }
                if let Some(id) = plan.incarnation {
                    tx.procedures().append_attempt(&NewProcedureAttempt {
                        seat: &plan.seat,
                        incarnation: id,
                        phase,
                        workspace: item.workspace.as_deref(),
                        step_id: &item.step_id,
                        step_revision: &item.step_revision,
                        status: Status::Stale,
                        actor,
                        reader: None,
                        reviewer: None,
                        observed_target: None,
                        observed_revision: None,
                        evidence_ref: None,
                        reason: Some("obligation reintroduced"),
                        recorded_at: now,
                        recorded_at_ns: 0,
                    })?;
                }
            }
        }
        if !changed.is_empty() {
            let revision = tx
                .procedures()
                .latest_catalog()?
                .map_or(0, |row| row.revision);
            notices.insert(plan.seat.clone(),format!(
                "Procedure revision {revision} changed {} duties for {}. Check status for steps.",
                changed.join(" and "),plan.seat));
        }
    }
    Ok(notices)
}
