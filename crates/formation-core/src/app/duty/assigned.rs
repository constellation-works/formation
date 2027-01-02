//! Resolve assignments from pinned instructions and admit evidence against the live binding.

use cw_base::{Error, Kind};
use formation_store::contract::duty::{Event, Occupant};
use formation_store::contract::{
    ArtifactAccess, ArtifactId, ArtifactSource, ArtifactVisibility, GroupLifecycle, GroupSeatState,
};
use serde::Serialize;
use std::path::PathBuf;

use super::{Action, PhaseDuty, Scope, digest, parse};
use crate::app::artifact;
use crate::app::redact::persisted;
use crate::composition;
use crate::runtime::{Ctx, holds_session};

/// How these commands name themselves when they refuse a group target.
const HOME_GROUP: &str = "duty commands";

/// A requested phase transition.
pub struct Change {
    /// Target seat.
    pub seat: String,
    /// Expected binding.
    pub generation: u64,
    /// Phase name.
    pub phase: String,
    /// Intent.
    pub action: Action,
    /// Explanation.
    pub reason: String,
    /// Stored immutable evidence for report or handoff.
    pub artifact: Option<String>,
    /// Local file to save as evidence for this action.
    pub evidence_file: Option<PathBuf>,
    /// Seat accepting a handoff.
    pub recipient: Option<String>,
}

/// One current seat and its history across generations.
#[derive(Serialize)]
pub struct Assignment {
    /// Owning group.
    pub group: String,
    /// Seat name.
    pub seat: String,
    /// Current occupant, if active.
    pub generation: Option<u64>,
    /// Scope in the pinned duties.
    pub rank: String,
    /// Exact file digest.
    pub digest: String,
    /// Frozen instructions by phase.
    pub phases: Vec<PhaseDuty>,
    /// Only current, independently verified phases.
    pub verified: Vec<String>,
    /// Prior generations retained with original attribution.
    pub history: Vec<Event>,
}

fn refused(message: &str) -> Error {
    Error::new(
        Kind::Refused,
        "duty_refused",
        std::io::Error::other(message.to_owned()),
    )
}

fn active(state: Option<GroupSeatState>) -> Result<Occupant, Error> {
    let state = state
        .filter(holds_session)
        .ok_or_else(|| refused("a current joined seat is required"))?;
    Ok(Occupant {
        seat: state.name,
        generation: state.generation,
    })
}

pub(super) fn read(ctx: &Ctx<'_>, seat: Option<&str>) -> Result<Vec<Assignment>, Error> {
    let (store, id) = composition::resolve_home_group(ctx.env, HOME_GROUP)?;
    let snapshot = store.read_compat()?;
    let group = snapshot.group(&id)?;
    if let Some(session) = composition::known_session(ctx.env)?
        && group.seats().by_session(&session)?.is_none()
    {
        return Err(refused("join the selected group first"));
    }
    assignments(&group, seat)
}

fn assignments(
    group: &formation_store::GroupSnapshot<'_>,
    seat: Option<&str>,
) -> Result<Vec<Assignment>, Error> {
    let pin = group
        .pinned_duty()?
        .ok_or_else(|| refused("group has no pinned duties"))?;
    if digest(pin.text.as_bytes()) != pin.digest {
        return Err(refused("duty digest mismatch"));
    }
    let duties = parse(&pin.text).map_err(|_| refused("invalid pinned duties"))?;
    let mut result = Vec::new();
    for member in group.roster().seats()? {
        if seat.is_some_and(|candidate| candidate != member.name) {
            continue;
        }
        let generation = group
            .seats()
            .get(&member.name)?
            .filter(|candidate| candidate.retired_at.is_none())
            .map(|candidate| candidate.generation);
        let scope = Scope::parse(&member.role).ok_or_else(|| refused("unknown assignment rank"))?;
        let history = group.duty_history(&member.name)?;
        let phases = duties.assigned(scope);
        let verified = phases
            .iter()
            .filter_map(|phase| {
                let name = phase.phase.name();
                let latest = history.iter().rev().find(|entry| {
                    Some(entry.generation) == generation
                        && entry.rank == member.role
                        && entry.phase == name
                        && entry.digest == pin.digest
                })?;
                (latest.action == Action::Verify).then(|| name.to_owned())
            })
            .collect();
        result.push(Assignment {
            group: group.group_id().to_string(),
            seat: member.name,
            generation,
            rank: member.role,
            digest: pin.digest.clone(),
            phases,
            verified,
            history,
        });
    }
    if result.is_empty() && seat.is_some() {
        return Err(refused("unknown assigned seat"));
    }
    Ok(result)
}

pub(super) fn record(ctx: &Ctx<'_>, change: Change) -> Result<Event, Error> {
    let session = composition::known_session(ctx.env)?
        .ok_or_else(|| refused("a bound session is required"))?;
    let (store, id) = composition::resolve_home_group(ctx.env, HOME_GROUP)?;
    let snapshot = store.read_compat()?;
    let group = snapshot.group(&id)?;
    let seat = snapshot
        .session_route(&session)?
        .filter(|candidate| candidate.group_id == id)
        .ok_or_else(|| refused("a current joined seat is required"))?;
    let actor = active(Some(seat.clone()))?;
    let assignment = assignments(&group, Some(&change.seat))?
        .pop()
        .ok_or_else(|| refused("unknown assigned seat"))?;
    if assignment.generation != Some(change.generation) {
        return Err(refused("stale assignment generation"));
    }
    if !assignment
        .phases
        .iter()
        .any(|phase| phase.phase.name() == change.phase && !phase.instructions.is_empty())
        || change.reason.trim().is_empty()
    {
        return Err(refused("supply an assigned phase and a reason"));
    }
    let recipient = match change.recipient.as_deref() {
        Some(name) if name != change.seat => Some(active(group.seats().get(name)?)?),
        None => None,
        _ => return Err(refused("name a different recipient")),
    };
    if recipient.is_some() != (change.action == Action::Handoff) {
        return Err(refused("only a handoff requires a recipient"));
    }
    let group_revision = group.record().revision;
    let evidence_file = change.evidence_file;
    if evidence_file.is_some()
        && (change.artifact.is_some()
            || !matches!(change.action, Action::Report | Action::Handoff)
            || !matches!(group.record().lifecycle, GroupLifecycle::Active)
            || actor.seat != change.seat)
    {
        return Err(refused(
            "file evidence from the assigned seat in an active group",
        ));
    }
    drop(snapshot);
    let artifact = match change.action {
        Action::Verify => {
            if actor.seat == change.seat {
                return Err(refused("verification requires another seat"));
            }
            let latest = assignment.history.iter().rev().find(|entry| {
                entry.generation == change.generation
                    && entry.phase == change.phase
                    && entry.rank == assignment.rank
                    && entry.digest == assignment.digest
            });
            Some(
                latest
                    .filter(|entry| entry.action == Action::Report)
                    .and_then(|entry| entry.artifact.clone())
                    .ok_or_else(|| refused("a current report is required"))?,
            )
        }
        Action::Report | Action::Handoff => match evidence_file.as_ref() {
            Some(path) => {
                let path = artifact::local_path(ctx, path)?;
                let record = artifact::save(
                    ctx,
                    &store,
                    &seat,
                    group_revision,
                    ArtifactVisibility::GroupPrivate,
                    ArtifactSource::File {
                        path: &path,
                        file_name: None,
                        max_bytes: None,
                    },
                )?;
                Some(record.artifact_id.to_string())
            }
            None => Some(
                change
                    .artifact
                    .ok_or_else(|| refused("artifact required"))?,
            ),
        },
        Action::Waive | Action::Block => None,
    };
    if let Some(raw) = &artifact {
        let key = ArtifactId::try_new(raw.clone()).map_err(|_| refused("invalid artifact ID"))?;
        let access = ArtifactAccess::VerifiedSeat {
            group_id: &id,
            seat_id: &actor.seat,
            occupant_generation: actor.generation,
            session_id: Some(&session),
        };
        if store
            .verify_artifact(&id, &key, access)?
            .verified_sha256
            .is_none()
        {
            return Err(refused("stored artifact bytes required"));
        }
    }
    let event = Event {
        group: id.to_string(),
        seat: change.seat.clone(),
        digest: assignment.digest,
        rank: assignment.rank,
        generation: change.generation,
        phase: change.phase,
        reason: persisted(ctx.env, &change.reason),
        action: change.action,
        actor,
        artifact,
        recipient,
        at: (ctx.clock)().unix_timestamp(),
    };
    store.write(|tx| {
        let group = tx.group(&id)?;
        if !matches!(group.record().lifecycle, GroupLifecycle::Active)
            || (evidence_file.is_some() && group.record().revision != group_revision)
            || !tx.verify_session_route(&id, &event.actor.seat, event.actor.generation, &session)?
            || active(group.seats().get(&change.seat)?)?.generation != event.generation
            || group
                .pinned_duty()?
                .is_none_or(|pin| pin.digest != event.digest)
        {
            return Err(refused("group or occupant changed"));
        }
        if let Some(to) = &event.recipient
            && active(group.seats().get(&to.seat)?)? != *to
        {
            return Err(refused("recipient changed"));
        }
        let roster = group.roster().seats()?;
        let target = roster
            .iter()
            .find(|candidate| candidate.name == change.seat && candidate.role == event.rank)
            .ok_or_else(|| refused("assignment changed"))?;
        let allowed = match event.action {
            Action::Verify => roster
                .iter()
                .any(|candidate| candidate.name == event.actor.seat),
            Action::Waive => target.reports_to.as_ref() == Some(&event.actor.seat),
            Action::Report | Action::Block | Action::Handoff => event.actor.seat == change.seat,
        };
        if !allowed {
            return Err(refused("duty action outside seat authority"));
        }
        if !group.append_duty(&change.seat, &assignment.history, &event)? {
            return Err(refused("duty history changed, review and retry"));
        }
        Ok(event)
    })
}
