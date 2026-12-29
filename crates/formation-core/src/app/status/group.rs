//! A scoped, read-only status projection of one versioned group revision.

use cw_base::{Error, Kind};
use formation_store::contract::duty::Action;
use formation_store::contract::roster::{GENERAL, PlatoonMode, UnitKind};
use formation_store::contract::{
    ArtifactAccess, ArtifactId, GroupId, GroupLifecycleState, LogMessage, Message, Request,
    RequestState, SeatStartState, WatchState,
};
use formation_store::{GroupSnapshot, HomeSnapshot, RosterSeat};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

use super::Options;
use crate::app::{duty, mail, roster, watch};
use crate::composition::{Caller, HomeGroupContext};
use crate::runtime::Ctx;

const HISTORY_PAGE: usize = 100;

const FOLLOW_UP_AFTER_SECONDS: i64 = 3600;

/// Read-only group status and a bounded revision page.
#[derive(Serialize)]
pub struct GroupView {
    /// A current Codex seat warrants a local hook check.
    #[serde(skip)]
    pub codex: bool,
    /// Stable group identity and revision read together.
    pub group: String,
    /// Current revision.
    pub revision: u64,
    /// Group lifecycle.
    pub lifecycle: GroupLifecycleState,
    /// Current caller.
    pub caller: String,
    /// Current platoons in unit order.
    pub platoons: Vec<Platoon>,
    /// Unacknowledged visible mail.
    pub inbox: Option<Vec<Message>>,
    /// Visible recent mail.
    pub recent: Option<Vec<LogMessage>>,
    /// Current watch reader and standbys.
    pub reader: Option<watch::set::Reader>,
    /// Number of enabled watches.
    pub watches_on: Option<usize>,
    /// Visible open requests, grouped by holder with their oldest age in seconds.
    pub requests: Option<BTreeMap<String, (usize, i64)>>,
    /// Visible open requests with no holder or state update in the past hour.
    pub missed_follow_ups: Option<Vec<FollowUp>>,
    /// Duty digest pinned at opening.
    pub duty_digest: Option<String>,
    /// Unavailable or degraded inputs and verification gaps.
    pub gaps: Vec<String>,
    /// Revisions after the requested cursor, capped at one page.
    pub changes: Vec<Change>,
    /// Send this cursor as --after-revision to resume.
    pub next_after: u64,
}

/// Current and requested state for one platoon.
#[derive(Serialize)]
pub struct Platoon {
    /// Unit identifier.
    pub id: String,
    /// Current parent unit.
    pub parent: Option<String>,
    /// Commander seat.
    pub commander: Option<String>,
    /// Actual reporting parent seat.
    pub reports_to: Option<String>,
    /// Current authoritative mode.
    pub mode: Option<PlatoonMode>,
    /// A requested mode still awaiting acceptance.
    pub requested_mode: Option<PlatoonMode>,
    /// Whether the deployed unit has been retired.
    pub retired: bool,
    /// Assigned seats and their pickup state.
    pub seats: Vec<Seat>,
}

/// Presence and command load of one seat.
#[derive(Serialize)]
pub struct Seat {
    /// Exact seat identifier.
    pub seat: String,
    /// Last computed pickup state.
    pub pickup: &'static str,
    /// A successor pickup is pending while the incumbent stays bound.
    pub replacement_pending: bool,
    /// Number of direct reports.
    pub reports: usize,
}

/// One visible overdue request.
#[derive(Serialize)]
pub struct FollowUp {
    /// Stable request identifier.
    pub request: String,
    /// Seat currently responsible for the request.
    pub holder: String,
    /// Seconds since the request holder or state last changed.
    pub idle_seconds: i64,
}

/// A committed intervention or state change with original attribution.
#[derive(Serialize)]
pub struct Change {
    /// Group revision written by the change.
    pub revision: u64,
    /// Durable event kind.
    pub kind: String,
    /// Original author, when recorded.
    pub actor: Option<String>,
    /// Event timestamp in Unix seconds.
    pub at: i64,
    /// Stable affected IDs.
    pub affected: Vec<String>,
    /// Reason visible to the author and local operator.
    pub reason: Option<String>,
    /// References visible under the caller's artifact access.
    pub evidence_refs: Vec<String>,
}

struct Coordination<'a> {
    available: bool,
    gaps: &'a mut Vec<String>,
}

impl Coordination<'_> {
    fn source<T>(&mut self, name: &str, read: impl FnOnce() -> Result<T, Error>) -> Option<T> {
        if self.available {
            return available(read(), name, self.gaps);
        }
        self.gaps.push(format!("{name} unavailable"));
        None
    }
}

pub(super) fn run(
    ctx: &Ctx<'_>,
    home: &HomeGroupContext,
    options: Options,
) -> Result<GroupView, Error> {
    let snapshot = home.home.read_compat()?;
    let group = snapshot.group(&home.group)?;
    let seat = match &home.caller {
        Caller::Admiral => mail::SeatRef::Admiral,
        Caller::Explicit(name) => mail::SeatRef::Name(name),
        Caller::Session(session) => mail::SeatRef::Session(session),
        Caller::None => {
            return Err(Error::new(
                Kind::Refused,
                "seat_required",
                std::io::Error::other("join the group or pass --as"),
            ));
        }
    };
    let visible = mail::log::group_caller(&group, seat)?;
    let caller = visible.as_deref().unwrap_or(GENERAL);
    let seat = visible
        .as_deref()
        .map(|name| group.seats().get(name))
        .transpose()?
        .flatten();
    let access = match (visible.as_deref(), seat.as_ref()) {
        (None, _) => ArtifactAccess::Operator,
        (Some(_), Some(seat)) => ArtifactAccess::VerifiedSeat {
            group_id: group.group_id(),
            seat_id: &seat.name,
            occupant_generation: seat.generation,
            session_id: seat.session_id.as_ref(),
        },
        (Some(_), None) => {
            return Err(Error::new(
                Kind::Refused,
                "unknown_seat",
                std::io::Error::other("seat is unavailable in the group snapshot"),
            ));
        }
    };
    let now = (ctx.clock)().unix_timestamp();
    let mut gaps = Vec::new();
    let (platoons, codex) = platoons(&group, now, &mut gaps)?;
    let coordinated = group.coordination_available();
    let mut read = Coordination {
        available: coordinated,
        gaps: &mut gaps,
    };
    let inbox = read.source("inbox", || group.messages().unread(caller));
    let recent = read.source("recent mail", || {
        group.messages().log(&formation_store::LogQuery {
            caller: visible.as_deref(),
            seat: None,
            with: None,
            since: None,
            no_watch: false,
            limit: i64::try_from(options.recent).unwrap_or(i64::MAX),
            receipts: None,
        })
    });
    let reader = read
        .source("watch reader", || group.watch().readers(now))
        .map(|state| watch::set::reader(state, now));
    let watches_on = read
        .source("watches", || group.watch().list())
        .map(|watches| {
            watches
                .iter()
                .filter(|watch| watch.state == WatchState::On)
                .count()
        });
    let (requests, missed_follow_ups) = read
        .source("requests", || group.requests().list())
        .map(|all| open_requests(all, visible.as_deref(), now))
        .map_or((None, None), |(open, overdue)| (Some(open), Some(overdue)));
    match crate::app::roster::duty_gaps(
        &group,
        crate::app::roster::DutyParticipants::StartingCurrentSeats,
    ) {
        Ok(duty_gaps) => gaps.extend(
            duty_gaps
                .into_iter()
                .filter(|gap| gap.contains("/starting ")),
        ),
        Err(_) => gaps.push("starting duty gaps unavailable".into()),
    }
    let duty_digest = check_duties(&group, home, visible.as_deref(), access, &mut gaps)?;
    let changes = group
        .history_page(options.after_revision, HISTORY_PAGE)?
        .into_iter()
        .map(|change| {
            let show_reason = visible.is_none() || visible == change.actor;
            Change {
                revision: change.revision,
                kind: change.kind.as_str().to_owned(),
                actor: change.actor,
                at: change.at,
                affected: change.affected_ids,
                reason: show_reason.then_some(change.reason),
                evidence_refs: change
                    .evidence_refs
                    .into_iter()
                    .filter(|key| {
                        visible.is_none() || readable_reference(&snapshot, &home.group, key, access)
                    })
                    .collect(),
            }
        })
        .collect::<Vec<_>>();
    let next_after = changes
        .last()
        .map_or(options.after_revision.unwrap_or(0), |item| item.revision);
    Ok(GroupView {
        codex,
        group: home.group.to_string(),
        revision: group.record().revision,
        lifecycle: group.record().lifecycle.state(),
        caller: caller.to_owned(),
        platoons,
        inbox,
        recent,
        reader,
        watches_on,
        requests,
        missed_follow_ups,
        duty_digest,
        gaps,
        changes,
        next_after,
    })
}

fn readable_reference(
    snapshot: &HomeSnapshot,
    default_group: &GroupId,
    reference: &str,
    access: ArtifactAccess<'_>,
) -> bool {
    let (group, key) = reference.split_once('/').map_or_else(
        || (Ok(default_group.clone()), reference),
        |(group, key)| (GroupId::try_new(group), key),
    );
    let (Ok(group), Ok(id)) = (group, ArtifactId::try_new(key)) else {
        return false;
    };
    snapshot
        .artifacts()
        .get(&group, &id, access)
        .is_ok_and(|record| record.is_some())
}

fn open_requests(
    requests: Vec<Request>,
    caller: Option<&str>,
    now: i64,
) -> (BTreeMap<String, (usize, i64)>, Vec<FollowUp>) {
    let mut open = BTreeMap::<String, (usize, i64)>::new();
    let mut overdue = Vec::new();
    for request in requests {
        let RequestState::Open { holder } = request.state else {
            continue;
        };
        let holder = holder.unwrap_or_else(|| GENERAL.to_owned());
        if caller.is_some_and(|name| name != holder && name != request.asker) {
            continue;
        }
        let age = now
            .saturating_sub(request.opened_at.unix_timestamp())
            .max(0);
        let entry = open.entry(holder.clone()).or_default();
        entry.0 += 1;
        entry.1 = entry.1.max(age);
        let idle_seconds = now.saturating_sub(request.updated_at.unix_timestamp());
        if idle_seconds >= FOLLOW_UP_AFTER_SECONDS {
            overdue.push(FollowUp {
                request: request.id,
                holder,
                idle_seconds,
            });
        }
    }
    (open, overdue)
}

fn available<T>(value: Result<T, Error>, source: &str, gaps: &mut Vec<String>) -> Option<T> {
    match value {
        Ok(value) => Some(value),
        Err(_) => {
            gaps.push(format!("{source} unavailable"));
            None
        }
    }
}

fn platoons(
    group: &GroupSnapshot<'_>,
    now: i64,
    gaps: &mut Vec<String>,
) -> Result<(Vec<Platoon>, bool), Error> {
    let units = group.units()?;
    let roster = group.roster().seats()?;
    let starts = group.seat_starts()?;
    let starting = starts.iter().any(|start| {
        start.state == SeatStartState::Starting && start.host_provider.as_deref() == Some("codex")
    });
    let starts = starts
        .into_iter()
        .map(|start| (start.seat, (start.state, start.replacing)))
        .collect::<BTreeMap<_, _>>();
    let states = group
        .seats()
        .list()?
        .into_iter()
        .map(|state| (state.name.clone(), state))
        .collect::<BTreeMap<_, _>>();
    let mut result = Vec::new();
    for unit in units
        .into_iter()
        .filter(|unit| unit.kind == UnitKind::Platoon)
    {
        let command = unit.commander_seat.as_ref();
        let reports_to = roster
            .iter()
            .find(|seat| Some(&seat.name) == command)
            .and_then(|seat| seat.reports_to.clone());
        let requested_mode = group
            .mode_checkpoint(&unit.unit_id)?
            .as_deref()
            .map(roster::requested_mode)
            .transpose();
        let requested_mode = available(requested_mode, &format!("{} mode", unit.unit_id), gaps)
            .flatten()
            .flatten();
        let seats = roster
            .iter()
            .filter(|seat| reports_through(&roster, seat, command))
            .map(|seat| {
                let state = states.get(&seat.name);
                let start = starts.get(&seat.name);
                let pickup = if state.is_some_and(|state| state.retired_at.is_some()) {
                    "retired"
                } else if start.is_some_and(|(state, _)| *state == SeatStartState::Failed) {
                    "failed"
                } else if state.is_some_and(|state| state.session_id.is_some()) {
                    if state.is_some_and(|state| crate::runtime::held(state.seen, now)) {
                        "online"
                    } else {
                        "offline"
                    }
                } else if start.is_some_and(|(state, _)| *state == SeatStartState::Starting) {
                    "starting"
                } else {
                    "pending"
                };
                let reports = roster
                    .iter()
                    .filter(|report| report.reports_to.as_deref() == Some(&seat.name))
                    .count();
                Seat {
                    seat: seat.name.clone(),
                    pickup,
                    replacement_pending: start == Some(&(SeatStartState::Starting, true)),
                    reports,
                }
            })
            .collect();
        result.push(Platoon {
            id: unit.unit_id,
            parent: unit.parent_id,
            commander: unit.commander_seat,
            reports_to,
            mode: unit.mode,
            requested_mode,
            retired: unit.retired_at.is_some(),
            seats,
        });
    }
    Ok((
        result,
        starting || states.values().any(mail::codex::observed),
    ))
}

fn reports_through(roster: &[RosterSeat], seat: &RosterSeat, command: Option<&String>) -> bool {
    let mut current = Some(&seat.name);
    let mut seen = BTreeSet::new();
    while let Some(name) = current {
        if current == command {
            return true;
        }
        if !seen.insert(name) {
            return false;
        }
        current = roster
            .iter()
            .find(|entry| entry.name == *name)
            .and_then(|entry| entry.reports_to.as_ref());
    }
    false
}

fn check_duties(
    group: &GroupSnapshot<'_>,
    home: &HomeGroupContext,
    visible: Option<&str>,
    access: ArtifactAccess<'_>,
    gaps: &mut Vec<String>,
) -> Result<Option<String>, Error> {
    let Some(pin) = group.pinned_duty()? else {
        gaps.push("pinned duties unavailable".into());
        return Ok(None);
    };
    if duty::digest(pin.text.as_bytes()) != pin.digest {
        gaps.push("pinned duties failed integrity check".into());
        return Ok(None);
    }
    for seat in group.seats().list()? {
        if visible.is_some_and(|name| seat.name != name) {
            continue;
        }
        let mut phases = BTreeSet::new();
        for event in group.duty_history(&seat.name)?.into_iter().rev() {
            if event.digest != pin.digest || !phases.insert((event.generation, event.phase)) {
                continue;
            }
            if matches!(
                event.action,
                Action::Report | Action::Verify | Action::Handoff
            ) && event.artifact.as_deref().is_none_or(|key| {
                ArtifactId::try_new(key).ok().is_none_or(|id| {
                    !home
                        .home
                        .verify_artifact(&home.group, &id, access)
                        .is_ok_and(|result| result.verified_sha256.is_some())
                })
            }) {
                gaps.push(format!("{} required duty evidence unavailable", seat.name));
            }
        }
    }
    Ok(Some(pin.digest))
}
