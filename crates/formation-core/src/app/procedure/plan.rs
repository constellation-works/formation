//! Resolve from declared assignments only, even when a workspace cannot be read.

use cw_base::Error;
use formation_store::contract::{
    ProcedureAttemptStatus as Status, ProcedureEvidenceMode as Mode, ProcedurePhase as Phase,
    ProcedurePhaseState as State, ProcedureScope as Scope,
};
use formation_store::{ProcedureRead, RosterSeat};
use serde::Serialize;

use super::refused;

/// A scoped requirement with the latest applicable result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Obligation {
    /// Seat scope has no workspace.
    pub workspace: Option<String>,
    /// A missing assignment cannot be fulfilled by a seat-scoped attempt.
    pub missing_assignment: bool,
    /// Stable catalog name.
    pub step_id: String,
    /// Immutable definition hash.
    pub step_revision: String,
    /// Human directions.
    pub instructions: String,
    /// Required trust boundary.
    pub evidence: Mode,
    /// Configured independent reader.
    pub reader: Option<String>,
    /// Latest attempt, if any, or a missing assignment block.
    pub status: Option<Status>,
    /// Explanation for an exception.
    pub reason: Option<String>,
}

impl Obligation {
    /// Only the outcome appropriate to this requirement contributes to progress.
    pub fn satisfied(&self) -> bool {
        !self.missing_assignment
            && self.status
                == Some(match self.evidence {
                    Mode::SelfReport => Status::Reported,
                    Mode::IndependentReader | Mode::PeerReview => Status::Verified,
                })
    }
}

/// One phase of a seat's current incarnation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Progress {
    /// Active or historically pinned catalog.
    pub revision: Option<i64>,
    /// Whether this phase has opened.
    pub started: bool,
    /// Whether the phase is immutable.
    pub pinned: bool,
    /// No steps, pending, satisfied or closed incomplete.
    pub state: State,
    /// Satisfied steps, including reports only where reports are required.
    pub satisfied: usize,
    /// Full denominator.
    pub total: usize,
    /// All expected steps in catalog and assignment order.
    pub obligations: Vec<Obligation>,
}

/// Room status for one roster entry.
#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    /// Roster name.
    pub seat: String,
    /// Absent seats have no claimant.
    pub incarnation: Option<i64>,
    /// Declared assignments in roster order; each one is in assigned-workspace denominators.
    pub workspaces: Vec<String>,
    /// Startup progress.
    pub start: Progress,
    /// Closing progress.
    pub close: Progress,
    /// Startup gate only. Mail remains accessible.
    pub readiness: &'static str,
}

impl Summary {
    /// Compact card and status text.
    pub fn description(&self) -> String {
        let phase = |progress: &Progress| {
            format!(
                "{} {}/{}",
                progress.state.as_str(),
                progress.satisfied,
                progress.total
            )
        };
        format!(
            "{}, start {}, close {}",
            self.readiness,
            phase(&self.start),
            phase(&self.close)
        )
    }
}

pub(crate) fn resolve(read: &ProcedureRead<'_>, seat: &RosterSeat) -> Result<Summary, Error> {
    let current = read.current_incarnation(&seat.name)?;
    let incarnation = current.as_ref().map(|row| row.incarnation);
    let mut start = progress(read, seat, incarnation, Phase::Start)?;
    let mut close = progress(read, seat, incarnation, Phase::Close)?;
    let incarnation = incarnation.filter(|_| current.is_some_and(|row| row.opened_by.is_some()));
    let readiness = if incarnation.is_none() {
        start.started = false;
        close.started = false;
        "absent"
    } else if matches!(start.state, State::Complete | State::NoSteps) {
        "ready"
    } else {
        "not_ready"
    };
    Ok(Summary {
        seat: seat.name.clone(),
        incarnation,
        workspaces: seat.assigned_workspaces(),
        start,
        close,
        readiness,
    })
}

fn progress(
    read: &ProcedureRead<'_>,
    seat: &RosterSeat,
    incarnation: Option<i64>,
    phase: Phase,
) -> Result<Progress, Error> {
    let (run, attempts) = match incarnation {
        Some(id) => (
            read.phase_run(&seat.name, id, phase)?,
            read.attempts(&seat.name, id, phase)?,
        ),
        None => (None, Vec::new()),
    };
    let pinned = run.as_ref().filter(|row| row.state != State::Open);
    // A closed legacy room has no phase runs to pin. Its missing history is
    // empty, not a view of catalogs loaded after the room closed.
    let legacy_closed = run.is_none() && read.room_closed()?;
    let (revision, workspaces) = match pinned {
        Some(row) => (row.pinned_catalog_revision, row.pinned_workspaces.clone()),
        None if legacy_closed => (None, Vec::new()),
        None => (
            read.latest_catalog()?.map(|row| row.revision),
            seat.assigned_workspaces(),
        ),
    };
    let mut obligations = Vec::new();
    if let Some(version) = revision {
        let steps = read.steps_for_catalog(version)?;
        for binding in read
            .bindings_for_catalog(version)?
            .into_iter()
            .filter(|row| row.role.as_str() == seat.role && row.phase == phase)
        {
            let missing_assignment =
                binding.scope == Scope::AssignedWorkspaces && workspaces.is_empty();
            let scopes = if binding.scope == Scope::Seat || missing_assignment {
                vec![None]
            } else {
                workspaces.iter().map(Some).collect()
            };
            for workspace in scopes {
                for key in &binding.steps {
                    let step = steps
                        .iter()
                        .find(|step| step.id == key.step_id && step.revision == key.step_revision)
                        .ok_or_else(|| refused("missing step revision"))?;
                    let latest = attempts.iter().rev().find(|row| {
                        row.workspace.as_ref() == workspace
                            && row.step_id == step.id
                            && row.step_revision == step.revision
                    });
                    let (status, reason) = if missing_assignment {
                        (
                            Some(Status::Blocked),
                            Some("missing workspace assignment".to_owned()),
                        )
                    } else {
                        (
                            latest.map(|row| row.status),
                            latest.and_then(|row| row.reason.clone()),
                        )
                    };
                    obligations.push(Obligation {
                        workspace: workspace.cloned(),
                        missing_assignment,
                        step_id: step.id.clone(),
                        step_revision: step.revision.clone(),
                        instructions: step.instructions.clone(),
                        evidence: step.evidence,
                        reader: step.reader.clone(),
                        status,
                        reason,
                    });
                }
            }
        }
    }
    let total = obligations.len();
    let satisfied = obligations.iter().filter(|item| item.satisfied()).count();
    let state = if let Some(row) = pinned {
        row.state
    } else if total == 0 {
        State::NoSteps
    } else if satisfied == total {
        State::Complete
    } else {
        State::Open
    };
    Ok(Progress {
        revision,
        started: run.is_some(),
        pinned: pinned.is_some() || legacy_closed,
        state,
        satisfied,
        total,
        obligations,
    })
}
