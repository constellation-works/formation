//! Seat procedure catalog, incarnation, phase run, attempt and handoff queries.

use cw_base::Error;
use cw_sqlite::rusqlite::types::Type;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::HashMap;

use crate::contract::roster::Role;
use crate::contract::{
    CloseProcedurePhase, NewProcedureAttempt, NewProcedureHandoff, ProcedureAttemptRecord,
    ProcedureAttemptStatus, ProcedureBindingRecord, ProcedureCatalogReplaceResult,
    ProcedureCatalogRevision, ProcedureCatalogUpdate, ProcedureEvidenceMode, ProcedureHandoffItem,
    ProcedureHandoffRecord, ProcedurePhase, ProcedurePhaseRun, ProcedurePhaseState, ProcedureScope,
    ProcedureStepDef, ProcedureStepRecord, ProcedureStepRef, SeatIncarnation, catalog_content_hash,
};
use crate::error;

const STEP_SELECT: &str = "ps.seq, ps.catalog_revision, ps.position, ps.step_id, \
    ps.step_revision, sd.instructions, sd.evidence, sd.reader, sd.entered_by, sd.entered_at, \
    ps.retired_at, ps.retired_by";

const BINDING_SELECT: &str = "seq, catalog_revision, position, role, phase, scope, steps, \
    entered_by, entered_at, retired_at, retired_by";

const INCARNATION_SELECT: &str = "seat, incarnation, session_id, opened_by, opened_at, \
    replaced_at, replaced_by";

const PHASE_RUN_SELECT: &str = "seat, incarnation, phase, state, opened_at, opened_by, \
    closed_at, closed_by, pinned_catalog_revision, pinned_workspaces";

const ATTEMPT_SELECT: &str = "seq, seat, incarnation, phase, workspace, step_id, step_revision, \
    attempt, status, actor, reader, reviewer, observed_target, observed_revision, evidence_ref, \
    reason, recorded_at, recorded_at_ns";

const HANDOFF_SELECT: &str = "seq, owner, reason, unresolved_items, next_actions, recorded_by, \
    recorded_at, recorded_at_ns";

/// Read procedure catalog definitions, incarnations, phase runs, attempts and handoffs.
pub struct ProcedureRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) available: bool,
}

impl ProcedureRead<'_> {
    /// Whether the room has a recorded close, including before procedures existed.
    pub fn room_closed(&self) -> Result<bool, Error> {
        if !self.available {
            return Ok(false);
        }
        Ok(super::room::closure(self.conn)?.is_some())
    }

    /// Most recent loaded procedure catalog revision, if any.
    pub fn latest_catalog(&self) -> Result<Option<ProcedureCatalogRevision>, Error> {
        if !self.available {
            return Ok(None);
        }
        self.conn
            .query_row(
                "SELECT revision, catalog_version, content_hash, loaded_by, loaded_at, \
                 loaded_at_ns FROM procedure_catalog ORDER BY revision DESC LIMIT 1",
                [],
                map_catalog_row,
            )
            .optional()
            .map_err(error::sql)
    }

    /// Look up one historical or current procedure catalog revision by revision number.
    pub fn catalog(&self, revision: i64) -> Result<Option<ProcedureCatalogRevision>, Error> {
        if !self.available {
            return Ok(None);
        }
        self.conn
            .query_row(
                "SELECT revision, catalog_version, content_hash, loaded_by, loaded_at, \
                 loaded_at_ns FROM procedure_catalog WHERE revision = ?1",
                [revision],
                map_catalog_row,
            )
            .optional()
            .map_err(error::sql)
    }

    /// Active procedure step definitions in catalog order.
    pub fn active_steps(&self) -> Result<Vec<ProcedureStepRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        select_steps(
            self.conn,
            &format!(
                "SELECT {STEP_SELECT} FROM procedure_step ps \
                 JOIN procedure_step_def sd \
                   ON sd.id = ps.step_id AND sd.revision = ps.step_revision \
                 WHERE ps.retired_at IS NULL ORDER BY ps.position ASC"
            ),
        )
    }

    /// Retired procedure step placements ordered by sequence ascending.
    pub fn retired_steps(&self) -> Result<Vec<ProcedureStepRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        select_steps(
            self.conn,
            &format!(
                "SELECT {STEP_SELECT} FROM procedure_step ps \
                 JOIN procedure_step_def sd \
                   ON sd.id = ps.step_id AND sd.revision = ps.step_revision \
                 WHERE ps.retired_at IS NOT NULL ORDER BY ps.seq ASC"
            ),
        )
    }

    /// Procedure steps belonging to one historical or active catalog revision, in catalog order.
    pub fn steps_for_catalog(
        &self,
        catalog_revision: i64,
    ) -> Result<Vec<ProcedureStepRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {STEP_SELECT} FROM procedure_step ps \
                 JOIN procedure_step_def sd \
                   ON sd.id = ps.step_id AND sd.revision = ps.step_revision \
                 WHERE ps.catalog_revision = ?1 ORDER BY ps.position ASC"
            ))
            .map_err(error::sql)?;
        stmt.query_map([catalog_revision], map_step_row)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Look up the immutable normalized step definition behind `(id, revision)`.
    pub fn step_definition(
        &self,
        id: &str,
        revision: &str,
    ) -> Result<Option<ProcedureStepDef>, Error> {
        if !self.available {
            return Ok(None);
        }
        self.conn
            .query_row(
                "SELECT id, revision, instructions, evidence, reader, entered_by, entered_at \
                 FROM procedure_step_def WHERE id = ?1 AND revision = ?2",
                params![id, revision],
                map_step_def_row,
            )
            .optional()
            .map_err(error::sql)
    }

    /// Active procedure bindings in catalog order.
    pub fn active_bindings(&self) -> Result<Vec<ProcedureBindingRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        select_bindings(
            self.conn,
            &format!(
                "SELECT {BINDING_SELECT} FROM procedure_binding \
                 WHERE retired_at IS NULL ORDER BY position ASC"
            ),
        )
    }

    /// Retired procedure bindings ordered by sequence ascending.
    pub fn retired_bindings(&self) -> Result<Vec<ProcedureBindingRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        select_bindings(
            self.conn,
            &format!(
                "SELECT {BINDING_SELECT} FROM procedure_binding \
                 WHERE retired_at IS NOT NULL ORDER BY seq ASC"
            ),
        )
    }

    /// Procedure bindings belonging to one historical or active catalog revision, in catalog order.
    pub fn bindings_for_catalog(
        &self,
        catalog_revision: i64,
    ) -> Result<Vec<ProcedureBindingRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {BINDING_SELECT} FROM procedure_binding \
                 WHERE catalog_revision = ?1 ORDER BY position ASC"
            ))
            .map_err(error::sql)?;
        stmt.query_map([catalog_revision], map_binding_row)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Active (unreplaced) incarnation for `seat`, if any.
    pub fn current_incarnation(&self, seat: &str) -> Result<Option<SeatIncarnation>, Error> {
        if !self.available {
            return Ok(None);
        }
        self.conn
            .query_row(
                &format!(
                    "SELECT {INCARNATION_SELECT} FROM seat_incarnation \
                     WHERE seat = ?1 AND replaced_at IS NULL"
                ),
                [seat],
                map_incarnation_row,
            )
            .optional()
            .map_err(error::sql)
    }

    /// All incarnations for `seat` (active and replaced), ordered by incarnation ascending.
    pub fn incarnations(&self, seat: &str) -> Result<Vec<SeatIncarnation>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {INCARNATION_SELECT} FROM seat_incarnation \
                 WHERE seat = ?1 ORDER BY incarnation ASC"
            ))
            .map_err(error::sql)?;
        stmt.query_map([seat], map_incarnation_row)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Active (unreplaced) incarnations across all seats, ordered by seat name.
    pub fn all_current_incarnations(&self) -> Result<Vec<SeatIncarnation>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {INCARNATION_SELECT} FROM seat_incarnation \
                 WHERE replaced_at IS NULL ORDER BY seat ASC"
            ))
            .map_err(error::sql)?;
        stmt.query_map([], map_incarnation_row)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// One phase run for `(seat, incarnation, phase)`, if recorded.
    pub fn phase_run(
        &self,
        seat: &str,
        incarnation: i64,
        phase: ProcedurePhase,
    ) -> Result<Option<ProcedurePhaseRun>, Error> {
        if !self.available {
            return Ok(None);
        }
        self.conn
            .query_row(
                &format!(
                    "SELECT {PHASE_RUN_SELECT} FROM procedure_phase_run \
                     WHERE seat = ?1 AND incarnation = ?2 AND phase = ?3"
                ),
                params![seat, incarnation, phase.as_str()],
                map_phase_run_row,
            )
            .optional()
            .map_err(error::sql)
    }

    /// All phase runs recorded for one `(seat, incarnation)`, ordered by phase name.
    pub fn phase_runs_for_incarnation(
        &self,
        seat: &str,
        incarnation: i64,
    ) -> Result<Vec<ProcedurePhaseRun>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {PHASE_RUN_SELECT} FROM procedure_phase_run \
                 WHERE seat = ?1 AND incarnation = ?2 ORDER BY phase ASC"
            ))
            .map_err(error::sql)?;
        stmt.query_map(params![seat, incarnation], map_phase_run_row)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Append-only evidence attempts for `(seat, incarnation, phase)` ordered by sequence.
    pub fn attempts(
        &self,
        seat: &str,
        incarnation: i64,
        phase: ProcedurePhase,
    ) -> Result<Vec<ProcedureAttemptRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {ATTEMPT_SELECT} FROM procedure_attempt \
                 WHERE seat = ?1 AND incarnation = ?2 AND phase = ?3 ORDER BY seq ASC"
            ))
            .map_err(error::sql)?;
        stmt.query_map(params![seat, incarnation, phase.as_str()], map_attempt_row)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// All evidence attempts across every incarnation and phase of `seat`, ordered by sequence.
    pub fn all_attempts_for_seat(&self, seat: &str) -> Result<Vec<ProcedureAttemptRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {ATTEMPT_SELECT} FROM procedure_attempt \
                 WHERE seat = ?1 ORDER BY seq ASC"
            ))
            .map_err(error::sql)?;
        stmt.query_map([seat], map_attempt_row)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Recorded incomplete-close handoffs ordered by sequence ascending.
    pub fn handoffs(&self) -> Result<Vec<ProcedureHandoffRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {HANDOFF_SELECT} FROM procedure_handoff ORDER BY seq ASC"
            ))
            .map_err(error::sql)?;
        stmt.query_map([], map_handoff_row)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Most recent recorded incomplete-close handoff, if any.
    pub fn latest_handoff(&self) -> Result<Option<ProcedureHandoffRecord>, Error> {
        if !self.available {
            return Ok(None);
        }
        self.conn
            .query_row(
                &format!(
                    "SELECT {HANDOFF_SELECT} FROM procedure_handoff ORDER BY seq DESC LIMIT 1"
                ),
                [],
                map_handoff_row,
            )
            .optional()
            .map_err(error::sql)
    }
}

/// Mutate procedure catalog, incarnations, phase runs, attempts and handoffs in a transaction.
pub struct ProcedureMut<'a> {
    pub(crate) conn: &'a Connection,
}

impl ProcedureMut<'_> {
    /// Most recent loaded procedure catalog revision inside this write transaction.
    pub fn latest_catalog(&self) -> Result<Option<ProcedureCatalogRevision>, Error> {
        self.read().latest_catalog()
    }

    /// Active procedure steps inside this write transaction.
    pub fn active_steps(&self) -> Result<Vec<ProcedureStepRecord>, Error> {
        self.read().active_steps()
    }

    /// Active procedure bindings inside this write transaction.
    pub fn active_bindings(&self) -> Result<Vec<ProcedureBindingRecord>, Error> {
        self.read().active_bindings()
    }

    /// Active incarnation for `seat` inside this write transaction.
    pub fn current_incarnation(&self, seat: &str) -> Result<Option<SeatIncarnation>, Error> {
        self.read().current_incarnation(seat)
    }

    /// Phase run for `(seat, incarnation, phase)` inside this write transaction.
    pub fn phase_run(
        &self,
        seat: &str,
        incarnation: i64,
        phase: ProcedurePhase,
    ) -> Result<Option<ProcedurePhaseRun>, Error> {
        self.read().phase_run(seat, incarnation, phase)
    }

    /// Evidence attempts for `(seat, incarnation, phase)` inside this write transaction.
    pub fn attempts(
        &self,
        seat: &str,
        incarnation: i64,
        phase: ProcedurePhase,
    ) -> Result<Vec<ProcedureAttemptRecord>, Error> {
        self.read().attempts(seat, incarnation, phase)
    }

    /// Recorded incomplete-close handoffs inside this write transaction.
    pub fn handoffs(&self) -> Result<Vec<ProcedureHandoffRecord>, Error> {
        self.read().handoffs()
    }

    /// Replace the active procedure catalog atomically while preserving retired step history,
    /// prior catalog revisions and all existing attempts.
    pub fn replace_catalog(
        &self,
        update: &ProcedureCatalogUpdate<'_>,
    ) -> Result<ProcedureCatalogReplaceResult, Error> {
        let steps_replaced = self.active_steps()?.len();
        let bindings_replaced = self.active_bindings()?.len();
        let content_hash = catalog_content_hash(update.steps, update.bindings);

        let mut step_revisions = HashMap::with_capacity(update.steps.len());
        for step in update.steps {
            let revision = step.revision();
            if step_revisions.insert(step.id.as_str(), revision).is_some() {
                return Err(error::procedure_state(
                    "duplicate step id in procedure catalog update",
                ));
            }
        }
        let mut resolved_bindings = Vec::with_capacity(update.bindings.len());
        for binding in update.bindings {
            let mut refs = Vec::with_capacity(binding.steps.len());
            for step_id in &binding.steps {
                let revision = step_revisions
                    .get(step_id.as_str())
                    .ok_or_else(|| error::procedure_state("binding references unknown step id"))?;
                refs.push(ProcedureStepRef {
                    step_id: step_id.clone(),
                    step_revision: revision.clone(),
                });
            }
            resolved_bindings.push((binding, refs));
        }

        let catalog_revision: i64 = self
            .conn
            .query_row(
                "INSERT INTO procedure_catalog \
                 (catalog_version, content_hash, loaded_by, loaded_at, loaded_at_ns) \
                 VALUES (?1, ?2, ?3, ?4, ?5) RETURNING revision",
                params![
                    update.catalog_version,
                    content_hash,
                    update.loaded_by,
                    update.loaded_at,
                    update.loaded_at_ns,
                ],
                |row| row.get(0),
            )
            .map_err(error::sql)?;

        self.conn
            .execute(
                "UPDATE procedure_step SET retired_at = ?1, retired_by = ?2 \
                 WHERE retired_at IS NULL",
                params![update.loaded_at, update.loaded_by],
            )
            .map_err(error::sql)?;
        self.conn
            .execute(
                "UPDATE procedure_binding SET retired_at = ?1, retired_by = ?2 \
                 WHERE retired_at IS NULL",
                params![update.loaded_at, update.loaded_by],
            )
            .map_err(error::sql)?;

        for (index, step) in update.steps.iter().enumerate() {
            let position = i64::try_from(index)
                .map_err(|_| error::procedure_state("step position overflow"))?;
            let revision = step.revision();
            self.conn
                .execute(
                    "INSERT OR IGNORE INTO procedure_step_def \
                     (id, revision, instructions, evidence, reader, entered_by, entered_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        step.id,
                        revision,
                        step.instructions,
                        step.evidence.as_str(),
                        step.reader,
                        update.loaded_by,
                        update.loaded_at,
                    ],
                )
                .map_err(error::sql)?;
            self.conn
                .execute(
                    "INSERT INTO procedure_step \
                     (catalog_revision, position, step_id, step_revision) \
                     VALUES (?1, ?2, ?3, ?4)",
                    params![catalog_revision, position, step.id, revision],
                )
                .map_err(error::sql)?;
        }

        for (index, (binding, refs)) in resolved_bindings.into_iter().enumerate() {
            let position = i64::try_from(index)
                .map_err(|_| error::procedure_state("binding position overflow"))?;
            let encoded_steps = serde_json::to_string(&refs).map_err(error::procedure_encode)?;
            self.conn
                .execute(
                    "INSERT INTO procedure_binding \
                     (catalog_revision, position, role, phase, scope, steps, entered_by, \
                      entered_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        catalog_revision,
                        position,
                        binding.role.as_str(),
                        binding.phase.as_str(),
                        binding.scope.as_str(),
                        encoded_steps,
                        update.loaded_by,
                        update.loaded_at,
                    ],
                )
                .map_err(error::sql)?;
        }

        Ok(ProcedureCatalogReplaceResult {
            catalog_revision,
            content_hash,
            steps_replaced,
            bindings_replaced,
        })
    }

    /// Open a seat incarnation or resume the active incarnation when bound to the same session.
    ///
    /// If an active incarnation exists for a different session, it is retired and replaced by a
    /// fresh incarnation so prior attempts cannot satisfy the new occupant's checks.
    pub fn open_incarnation(
        &self,
        seat: &str,
        session_id: Option<&str>,
        actor: Option<&str>,
        now: i64,
    ) -> Result<SeatIncarnation, Error> {
        if let Some(active) = self.current_incarnation(seat)?
            && active.session_id.as_deref() == session_id
        {
            return Ok(active);
        }
        self.replace_incarnation(seat, session_id, actor, now)
    }

    /// Retire any active incarnation for `seat` and open a fresh monotonic incarnation.
    pub fn replace_incarnation(
        &self,
        seat: &str,
        session_id: Option<&str>,
        actor: Option<&str>,
        now: i64,
    ) -> Result<SeatIncarnation, Error> {
        self.conn
            .execute(
                "UPDATE seat_incarnation SET replaced_at = ?1, replaced_by = ?2 \
                 WHERE seat = ?3 AND replaced_at IS NULL",
                params![now, actor, seat],
            )
            .map_err(error::sql)?;
        let next: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(incarnation), 0) + 1 FROM seat_incarnation WHERE seat = ?1",
                [seat],
                |row| row.get(0),
            )
            .map_err(error::sql)?;
        self.conn
            .execute(
                "INSERT INTO seat_incarnation \
                 (seat, incarnation, session_id, opened_by, opened_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![seat, next, session_id, actor, now],
            )
            .map_err(error::sql)?;
        Ok(SeatIncarnation {
            seat: seat.to_owned(),
            incarnation: next,
            session_id: session_id.map(str::to_owned),
            opened_by: actor.map(str::to_owned),
            opened_at: now,
            replaced_at: None,
            replaced_by: None,
        })
    }

    /// Open a phase run for the current `(seat, incarnation, phase)` or return it unchanged.
    pub fn open_phase_run(
        &self,
        seat: &str,
        incarnation: i64,
        phase: ProcedurePhase,
        actor: Option<&str>,
        now: i64,
    ) -> Result<ProcedurePhaseRun, Error> {
        ensure_current_incarnation(self.conn, seat, incarnation)?;
        if let Some(existing) = self.phase_run(seat, incarnation, phase)? {
            return Ok(existing);
        }
        self.conn
            .execute(
                "INSERT INTO procedure_phase_run \
                 (seat, incarnation, phase, state, opened_at, opened_by) \
                 VALUES (?1, ?2, ?3, 'open', ?4, ?5)",
                params![seat, incarnation, phase.as_str(), now, actor],
            )
            .map_err(error::sql)?;
        Ok(ProcedurePhaseRun {
            seat: seat.to_owned(),
            incarnation,
            phase,
            state: ProcedurePhaseState::Open,
            opened_at: now,
            opened_by: actor.map(str::to_owned),
            closed_at: None,
            closed_by: None,
            pinned_catalog_revision: None,
            pinned_workspaces: Vec::new(),
        })
    }

    /// Close and pin an open phase run for the current incarnation to its terminal outcome.
    ///
    /// Once closed, a phase run stays immutable so subsequent catalog or roster reloads never
    /// rewrite historical closed phases.
    pub fn close_phase_run(
        &self,
        close: &CloseProcedurePhase<'_>,
    ) -> Result<ProcedurePhaseRun, Error> {
        if close.state == ProcedurePhaseState::Open {
            return Err(error::procedure_state(
                "cannot close a procedure phase run with state `open`",
            ));
        }
        ensure_current_incarnation(self.conn, close.seat, close.incarnation)?;
        let encoded_workspaces =
            serde_json::to_string(close.pinned_workspaces).map_err(error::procedure_encode)?;
        let Some(existing) = self.phase_run(close.seat, close.incarnation, close.phase)? else {
            return Err(error::procedure_state(
                "procedure phase run must be opened before it can be closed",
            ));
        };
        if existing.state != ProcedurePhaseState::Open {
            return Err(error::procedure_state(
                "procedure phase run is already closed and pinned",
            ));
        }
        self.conn
            .execute(
                "UPDATE procedure_phase_run \
                 SET state = ?1, closed_at = ?2, closed_by = ?3, \
                     pinned_catalog_revision = ?4, pinned_workspaces = ?5 \
                 WHERE seat = ?6 AND incarnation = ?7 AND phase = ?8",
                params![
                    close.state.as_str(),
                    close.closed_at,
                    close.closed_by,
                    close.pinned_catalog_revision,
                    encoded_workspaces,
                    close.seat,
                    close.incarnation,
                    close.phase.as_str(),
                ],
            )
            .map_err(error::sql)?;
        Ok(ProcedurePhaseRun {
            seat: existing.seat,
            incarnation: existing.incarnation,
            phase: existing.phase,
            state: close.state,
            opened_at: existing.opened_at,
            opened_by: existing.opened_by,
            closed_at: Some(close.closed_at),
            closed_by: close.closed_by.map(str::to_owned),
            pinned_catalog_revision: close.pinned_catalog_revision,
            pinned_workspaces: close.pinned_workspaces.to_vec(),
        })
    }

    /// Append one attempt to an open phase run and assign its next 1-based retry counter.
    pub fn append_attempt(
        &self,
        entry: &NewProcedureAttempt<'_>,
    ) -> Result<ProcedureAttemptRecord, Error> {
        ensure_current_incarnation(self.conn, entry.seat, entry.incarnation)?;
        let Some(phase_run) = self.phase_run(entry.seat, entry.incarnation, entry.phase)? else {
            return Err(error::procedure_state(
                "evidence attempts require an open procedure phase run",
            ));
        };
        if phase_run.state != ProcedurePhaseState::Open {
            return Err(error::procedure_state(
                "evidence attempts cannot be appended to a closed procedure phase run",
            ));
        }
        let workspace_key = entry.workspace.unwrap_or("");
        let attempt: i64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(attempt), 0) + 1 FROM procedure_attempt \
                 WHERE seat = ?1 AND incarnation = ?2 AND phase = ?3 \
                   AND COALESCE(workspace, '') = ?4 AND step_id = ?5 AND step_revision = ?6",
                params![
                    entry.seat,
                    entry.incarnation,
                    entry.phase.as_str(),
                    workspace_key,
                    entry.step_id,
                    entry.step_revision,
                ],
                |row| row.get(0),
            )
            .map_err(error::sql)?;

        let seq: i64 = self
            .conn
            .query_row(
                "INSERT INTO procedure_attempt \
                 (seat, incarnation, phase, workspace, step_id, step_revision, attempt, status, \
                  actor, reader, reviewer, observed_target, observed_revision, evidence_ref, \
                  reason, recorded_at, recorded_at_ns) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, \
                         ?16, ?17) \
                 RETURNING seq",
                params![
                    entry.seat,
                    entry.incarnation,
                    entry.phase.as_str(),
                    entry.workspace,
                    entry.step_id,
                    entry.step_revision,
                    attempt,
                    entry.status.as_str(),
                    entry.actor,
                    entry.reader,
                    entry.reviewer,
                    entry.observed_target,
                    entry.observed_revision,
                    entry.evidence_ref,
                    entry.reason,
                    entry.recorded_at,
                    entry.recorded_at_ns,
                ],
                |row| row.get(0),
            )
            .map_err(error::sql)?;

        Ok(ProcedureAttemptRecord {
            seq,
            seat: entry.seat.to_owned(),
            incarnation: entry.incarnation,
            phase: entry.phase,
            workspace: entry.workspace.map(str::to_owned),
            step_id: entry.step_id.to_owned(),
            step_revision: entry.step_revision.to_owned(),
            attempt,
            status: entry.status,
            actor: entry.actor.to_owned(),
            reader: entry.reader.map(str::to_owned),
            reviewer: entry.reviewer.map(str::to_owned),
            observed_target: entry.observed_target.map(str::to_owned),
            observed_revision: entry.observed_revision.map(str::to_owned),
            evidence_ref: entry.evidence_ref.map(str::to_owned),
            reason: entry.reason.map(str::to_owned),
            recorded_at: entry.recorded_at,
            recorded_at_ns: entry.recorded_at_ns,
        })
    }

    /// Record an explicit incomplete-close handoff atomically inside the write transaction.
    pub fn record_handoff(
        &self,
        handoff: &NewProcedureHandoff<'_>,
    ) -> Result<ProcedureHandoffRecord, Error> {
        let unresolved =
            serde_json::to_string(handoff.unresolved_items).map_err(error::procedure_encode)?;
        let actions =
            serde_json::to_string(handoff.next_actions).map_err(error::procedure_encode)?;
        let seq: i64 = self
            .conn
            .query_row(
                "INSERT INTO procedure_handoff \
                 (owner, reason, unresolved_items, next_actions, recorded_by, recorded_at, \
                  recorded_at_ns) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) RETURNING seq",
                params![
                    handoff.owner,
                    handoff.reason,
                    unresolved,
                    actions,
                    handoff.recorded_by,
                    handoff.recorded_at,
                    handoff.recorded_at_ns,
                ],
                |row| row.get(0),
            )
            .map_err(error::sql)?;
        Ok(ProcedureHandoffRecord {
            seq,
            owner: handoff.owner.to_owned(),
            reason: handoff.reason.to_owned(),
            unresolved_items: handoff.unresolved_items.to_vec(),
            next_actions: handoff.next_actions.to_vec(),
            recorded_by: handoff.recorded_by.to_owned(),
            recorded_at: handoff.recorded_at,
            recorded_at_ns: handoff.recorded_at_ns,
        })
    }

    /// Read plans and history within the current write transaction.
    pub fn read(&self) -> ProcedureRead<'_> {
        ProcedureRead {
            conn: self.conn,
            available: true,
        }
    }
}

fn ensure_current_incarnation(
    conn: &Connection,
    seat: &str,
    incarnation: i64,
) -> Result<(), Error> {
    let current: bool = conn
        .query_row(
            "SELECT EXISTS(
                 SELECT 1 FROM seat_incarnation
                  WHERE seat = ?1 AND incarnation = ?2 AND replaced_at IS NULL
             )",
            params![seat, incarnation],
            |row| row.get(0),
        )
        .map_err(error::sql)?;
    if !current {
        return Err(error::procedure_state(
            "procedure operation requires the current seat incarnation",
        ));
    }
    Ok(())
}

fn select_steps(conn: &Connection, sql: &str) -> Result<Vec<ProcedureStepRecord>, Error> {
    let mut stmt = conn.prepare(sql).map_err(error::sql)?;
    stmt.query_map([], map_step_row)
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
}

fn select_bindings(conn: &Connection, sql: &str) -> Result<Vec<ProcedureBindingRecord>, Error> {
    let mut stmt = conn.prepare(sql).map_err(error::sql)?;
    stmt.query_map([], map_binding_row)
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
}

fn map_catalog_row(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<ProcedureCatalogRevision> {
    Ok(ProcedureCatalogRevision {
        revision: row.get(0)?,
        catalog_version: row.get(1)?,
        content_hash: row.get(2)?,
        loaded_by: row.get(3)?,
        loaded_at: row.get(4)?,
        loaded_at_ns: row.get(5)?,
    })
}

fn map_step_def_row(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<ProcedureStepDef> {
    let evidence_raw: String = row.get(3)?;
    let evidence = ProcedureEvidenceMode::from_wire(&evidence_raw)
        .ok_or_else(|| bad_enum(3, "procedure evidence mode", &evidence_raw))?;
    Ok(ProcedureStepDef {
        id: row.get(0)?,
        revision: row.get(1)?,
        instructions: row.get(2)?,
        evidence,
        reader: row.get(4)?,
        entered_by: row.get(5)?,
        entered_at: row.get(6)?,
    })
}

fn map_step_row(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<ProcedureStepRecord> {
    let position_raw: i64 = row.get(2)?;
    let position = usize::try_from(position_raw).map_err(|source| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(2, Type::Integer, Box::new(source))
    })?;
    let evidence_raw: String = row.get(6)?;
    let evidence = ProcedureEvidenceMode::from_wire(&evidence_raw)
        .ok_or_else(|| bad_enum(6, "procedure evidence mode", &evidence_raw))?;
    Ok(ProcedureStepRecord {
        seq: row.get(0)?,
        catalog_revision: row.get(1)?,
        position,
        id: row.get(3)?,
        revision: row.get(4)?,
        instructions: row.get(5)?,
        evidence,
        reader: row.get(7)?,
        entered_by: row.get(8)?,
        entered_at: row.get(9)?,
        retired_at: row.get(10)?,
        retired_by: row.get(11)?,
    })
}

fn map_binding_row(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<ProcedureBindingRecord> {
    let position_raw: i64 = row.get(2)?;
    let position = usize::try_from(position_raw).map_err(|source| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(2, Type::Integer, Box::new(source))
    })?;
    let role_raw: String = row.get(3)?;
    let role = Role::from_wire(&role_raw).ok_or_else(|| bad_enum(3, "roster role", &role_raw))?;
    let phase_raw: String = row.get(4)?;
    let phase = ProcedurePhase::from_wire(&phase_raw)
        .ok_or_else(|| bad_enum(4, "procedure phase", &phase_raw))?;
    let scope_raw: String = row.get(5)?;
    let scope = ProcedureScope::from_wire(&scope_raw)
        .ok_or_else(|| bad_enum(5, "procedure scope", &scope_raw))?;
    let steps: Vec<ProcedureStepRef> = decode_json(row, 6)?;
    Ok(ProcedureBindingRecord {
        seq: row.get(0)?,
        catalog_revision: row.get(1)?,
        position,
        role,
        phase,
        scope,
        steps,
        entered_by: row.get(7)?,
        entered_at: row.get(8)?,
        retired_at: row.get(9)?,
        retired_by: row.get(10)?,
    })
}

fn map_incarnation_row(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<SeatIncarnation> {
    Ok(SeatIncarnation {
        seat: row.get(0)?,
        incarnation: row.get(1)?,
        session_id: row.get(2)?,
        opened_by: row.get(3)?,
        opened_at: row.get(4)?,
        replaced_at: row.get(5)?,
        replaced_by: row.get(6)?,
    })
}

fn map_phase_run_row(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<ProcedurePhaseRun> {
    let phase_raw: String = row.get(2)?;
    let phase = ProcedurePhase::from_wire(&phase_raw)
        .ok_or_else(|| bad_enum(2, "procedure phase", &phase_raw))?;
    let state_raw: String = row.get(3)?;
    let state = ProcedurePhaseState::from_wire(&state_raw)
        .ok_or_else(|| bad_enum(3, "procedure phase state", &state_raw))?;
    let pinned_workspaces: Vec<String> = decode_json(row, 9)?;
    Ok(ProcedurePhaseRun {
        seat: row.get(0)?,
        incarnation: row.get(1)?,
        phase,
        state,
        opened_at: row.get(4)?,
        opened_by: row.get(5)?,
        closed_at: row.get(6)?,
        closed_by: row.get(7)?,
        pinned_catalog_revision: row.get(8)?,
        pinned_workspaces,
    })
}

fn map_attempt_row(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<ProcedureAttemptRecord> {
    let phase_raw: String = row.get(3)?;
    let phase = ProcedurePhase::from_wire(&phase_raw)
        .ok_or_else(|| bad_enum(3, "procedure phase", &phase_raw))?;
    let status_raw: String = row.get(8)?;
    let status = ProcedureAttemptStatus::from_wire(&status_raw)
        .ok_or_else(|| bad_enum(8, "procedure attempt status", &status_raw))?;
    Ok(ProcedureAttemptRecord {
        seq: row.get(0)?,
        seat: row.get(1)?,
        incarnation: row.get(2)?,
        phase,
        workspace: row.get(4)?,
        step_id: row.get(5)?,
        step_revision: row.get(6)?,
        attempt: row.get(7)?,
        status,
        actor: row.get(9)?,
        reader: row.get(10)?,
        reviewer: row.get(11)?,
        observed_target: row.get(12)?,
        observed_revision: row.get(13)?,
        evidence_ref: row.get(14)?,
        reason: row.get(15)?,
        recorded_at: row.get(16)?,
        recorded_at_ns: row.get(17)?,
    })
}

fn map_handoff_row(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<ProcedureHandoffRecord> {
    let unresolved_items: Vec<ProcedureHandoffItem> = decode_json(row, 3)?;
    let next_actions: Vec<String> = decode_json(row, 4)?;
    Ok(ProcedureHandoffRecord {
        seq: row.get(0)?,
        owner: row.get(1)?,
        reason: row.get(2)?,
        unresolved_items,
        next_actions,
        recorded_by: row.get(5)?,
        recorded_at: row.get(6)?,
        recorded_at_ns: row.get(7)?,
    })
}

fn bad_enum(index: usize, label: &str, raw: &str) -> cw_sqlite::rusqlite::Error {
    cw_sqlite::rusqlite::Error::FromSqlConversionFailure(
        index,
        Type::Text,
        format!("invalid {label}: {raw}").into(),
    )
}

fn decode_json<T: serde::de::DeserializeOwned>(
    row: &Row<'_>,
    index: usize,
) -> cw_sqlite::rusqlite::Result<T> {
    let raw: String = row.get(index)?;
    serde_json::from_str(&raw).map_err(|source| {
        cw_sqlite::rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(source))
    })
}
