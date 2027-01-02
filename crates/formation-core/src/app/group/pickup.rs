//! Host pickup: starting planned seats through a host adapter, reconciling uncertain starts by
//! session identity, replacing an occupant with an authenticated handoff and keeping chat titles.
//!
//! Every host request is persisted on the seat's start, with a fresh token and the occupant
//! generation it expects, before the host runs. The host runs outside any store transaction.
//! Only a reply that names a valid session with the planned provider, model and effort binds the
//! seat, and the binding, indexed session route, occupant generation and start's verified
//! identity commit together. A seat in `starting` is reconciled with the host by its token before
//! any new launch; a host that cannot answer leaves it pending instead of starting a duplicate.
//! A hand-joined seat is checked by its session ID, again if that check was interrupted.
//! One run at a time sends a seat's host requests, holding the seat's start lock from its first
//! read to its last recorded reply; an overlapping run reports the seat in flight and leaves the
//! request alone. A new request supersedes a `starting` one only by naming its token. Retirement
//! probes the same lock, so no host start follows a seat's retirement.

use cw_base::Error;
use formation_store::contract::roster::Rank;
use formation_store::contract::{
    BeginSeatStart, ConfirmSeatStart, GroupId, GroupLifecycle, GroupPlanRecord, GroupRecord,
    GroupSeatState, SeatBindResult, SeatStart, SeatStartState, TitleState,
};
use formation_store::{GroupTx, HomeStore, RosterSeat, SessionId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::staffing;
use crate::app::platoon::plan::ExpandedSeat;
use crate::app::roster::seat;
use crate::app::roster::start::{
    Checked, indefinite_article, join_command, start_action, start_holds_seat,
};
use crate::app::roster::{AssignableKind, Failure, check_assignable};
use crate::composition;
use crate::runtime::{Ctx, holds_session};

/// Longest a host may take to start one session.
const START_TIMEOUT: Duration = Duration::from_secs(120);

/// Longest a host may take to answer a status query or a rename.
const QUERY_TIMEOUT: Duration = Duration::from_secs(20);

/// Prefix of the host adapter program resolved on `PATH`, followed by the provider family.
pub const HOST_PROGRAM_PREFIX: &str = "formation-host-";

/// Longest stored host reason code, in bytes.
const MAX_REASON_LEN: usize = 64;

/// Error code, and reported reason, of a seat whose host requests another live run is sending.
const START_IN_FLIGHT: &str = "start_in_flight";

/// Error code of a target seat that is already retired.
const SEAT_RETIRED: &str = "seat_retired";

/// Reported reason of an uncertain start that cannot be reconciled because its host adapter is
/// missing from `PATH`.
const HOST_ADAPTER_MISSING: &str = "host_adapter_missing";

/// Stored reason marking a tokenized pre-v10 `starting` row with `expected_generation > 0`
/// whose replacement intent cannot be determined after upgrade.
const REPLACEMENT_INTENT_UNKNOWN: &str = "replacement_intent_unknown";

/// What a host adapter process produced.
pub enum HostOutput {
    /// The adapter exited 0 with this standard output.
    Success(Vec<u8>),
    /// The adapter could not run, exited non-zero, timed out or was cancelled.
    Failed(String),
}

/// Port that runs one host adapter request; it never runs inside a store transaction.
pub trait HostPort {
    /// Run `program` with `args` under `timeout` and a cleared, allowlisted environment.
    fn run(&self, program: &Path, args: &[String], timeout: Duration) -> HostOutput;
}

/// Start, reconcile or replace seats of a staffed group.
pub struct StartRequest {
    /// Target group ID.
    pub group: String,
    /// Seats to start, in any order; empty selects every non-retired planned seat.
    pub seats: Vec<String>,
    /// Occupant generation to replace, with exactly one seat named.
    pub replace: Option<u64>,
    /// Host adapter port.
    pub host: Box<dyn HostPort>,
}

/// How one seat ended this run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PickupOutcome {
    /// The host started a session this run, and its verified identity holds the seat.
    Launched,
    /// An uncertain start or a joined session was verified by session identity, with no launch.
    Reconciled,
    /// The seat was already online with its verified session.
    Online,
    /// A session holds the seat, but no host could verify its identity.
    Joined,
    /// No host adapter can start the seat; the action names the manual start.
    Manual,
    /// The host refused or reported an unverified identity; the action names the remedy.
    Failed,
    /// The host's outcome is unknown; a rerun reconciles the start before any new launch.
    Uncertain,
}

impl PickupOutcome {
    /// Stable wire token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Launched => "launched",
            Self::Reconciled => "reconciled",
            Self::Online => "online",
            Self::Joined => "joined",
            Self::Manual => "manual",
            Self::Failed => "failed",
            Self::Uncertain => "uncertain",
        }
    }

    const fn is_online(self) -> bool {
        matches!(self, Self::Launched | Self::Reconciled | Self::Online)
    }
}

/// One seat's pickup.
#[derive(Clone, Debug, Serialize)]
pub struct SeatPickup {
    /// Seat ID.
    pub seat: String,
    /// Full rank name.
    pub rank: &'static str,
    /// Planned provider family.
    pub provider: Option<String>,
    /// Requested model.
    pub model: Option<String>,
    /// Requested effort.
    pub effort: Option<String>,
    /// What this run did for the seat.
    pub outcome: PickupOutcome,
    /// Stored start state after this run.
    pub start: &'static str,
    /// Operator action still needed, if any.
    pub action: Option<String>,
    /// Stable reason code of a failure or unverified identity.
    pub reason: Option<String>,
    /// Verified host session holding the seat.
    pub session_id: Option<String>,
    /// Session this run's replacement or pickup displaced, if any.
    pub replaced_session: Option<String>,
    /// Actual provider family the host reported.
    pub host_provider: Option<String>,
    /// Actual model the host reported.
    pub host_model: Option<String>,
    /// Actual effort the host reported.
    pub host_effort: Option<String>,
    /// Occupant generation of the verified session.
    pub generation: Option<u64>,
    /// Whether the session is headless and has no visible chat title.
    pub headless: bool,
    /// Chat title recorded for the verified session.
    pub title: Option<String>,
    /// `renamed` or `unavailable` once the host answered a rename.
    pub title_state: Option<&'static str>,
}

/// What `group start` reports.
#[derive(Clone, Debug, Serialize)]
pub struct StartReport {
    /// Group ID.
    pub group: String,
    /// Planned agent seats in the group.
    pub agent_seats: usize,
    /// Seats online with a verified session after this run.
    pub online: usize,
    /// Seats awaiting a manual start or an unverified join.
    pub pending_manual: usize,
    /// Seats whose start failed and needs the named action.
    pub failed: usize,
    /// Seats whose start is uncertain until a rerun reconciles it.
    pub uncertain: usize,
    /// Seats this run handled, in hierarchy order.
    pub seats: Vec<SeatPickup>,
    /// Notices reported once, such as a host that cannot rename a chat.
    pub notices: Vec<String>,
    /// Always `false`: a pickup grants no authority.
    pub grants_authority: bool,
    /// Always `false`: a pickup grants no routes.
    pub grants_routes: bool,
}

/// A host session identity as the adapter reported it.
struct Identity {
    session: String,
    provider: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    headless: bool,
}

/// A decoded adapter reply.
enum Reply {
    /// The adapter names a session.
    Session(Identity),
    /// The adapter knows no session for the request.
    NoSession,
    /// The adapter refused the request with a reason.
    Refused(String, String),
    /// The adapter cannot perform the request on this host.
    Unsupported,
    /// The adapter renamed the chat.
    Renamed,
    /// The adapter failed or answered something unreadable; the outcome is unknown.
    Unknown(String),
}

#[derive(Deserialize)]
struct WireReply {
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    headless: bool,
    #[serde(default)]
    refused: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    unsupported: bool,
    #[serde(default)]
    renamed: bool,
}

/// Caller authority required to admit a host pickup or replacement operation.
#[derive(Clone, Copy)]
enum Authority<'a> {
    /// Routine pickup or reconciliation: colonel or general.
    Start,
    /// Authenticated handoff of `seat` at `generation`: seat's own session, colonel or general.
    Replace { seat: &'a str, generation: u64 },
}

/// The run-wide inputs shared by every seat.
struct Run<'a> {
    ctx: &'a Ctx<'a>,
    store: &'a HomeStore,
    id: &'a GroupId,
    session: Option<&'a SessionId>,
    colonel: &'a str,
    host: &'a dyn HostPort,
    notices: Vec<String>,
}

impl Run<'_> {
    fn check_admission(&self, authority: Authority<'_>) -> Result<(), Error> {
        let snapshot = self.store.read()?;
        let group = snapshot.group(self.id)?;
        admit(
            self.session,
            |session| snapshot.session_route(session),
            group.record(),
            self.colonel,
            authority,
        )
    }

    fn read_admitted(
        &self,
        seat: &ExpandedSeat,
        authority: Authority<'_>,
    ) -> Result<(Option<SeatStart>, Option<GroupSeatState>), Error> {
        let snapshot = self.store.read()?;
        let group = snapshot.group(self.id)?;
        admit(
            self.session,
            |session| snapshot.session_route(session),
            group.record(),
            self.colonel,
            authority,
        )?;
        let start = group
            .seat_starts()?
            .into_iter()
            .find(|start| start.seat == seat.name);
        Ok((start, group.seats().get(&seat.name)?))
    }

    fn read_target(
        &self,
        seat: &ExpandedSeat,
        authority: Authority<'_>,
    ) -> Result<(ExpandedSeat, Option<SeatStart>, Option<GroupSeatState>), Error> {
        let snapshot = self.store.read()?;
        let group = snapshot.group(self.id)?;
        admit(
            self.session,
            |session| snapshot.session_route(session),
            group.record(),
            self.colonel,
            authority,
        )?;
        let state = group.seats().get(&seat.name)?;
        if state.as_ref().is_some_and(|seat| seat.retired_at.is_some()) {
            return Err(seat_retired(self.id, &seat.name));
        }
        let current = effective_seat(self.id, group.plan()?, &group.roster().seats()?, &seat.name)?;
        let start = group
            .seat_starts()?
            .into_iter()
            .find(|start| start.seat == seat.name);
        Ok((current, start, state))
    }

    fn write_admitted<T>(
        &self,
        authority: Authority<'_>,
        apply: impl FnOnce(&GroupTx<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.store.write(|tx| {
            let group = tx.group(self.id)?;
            admit(
                self.session,
                |session| tx.session_route(session),
                group.record(),
                self.colonel,
                authority,
            )?;
            apply(&group)
        })
    }

    fn status(
        &self,
        program: &Path,
        seat: &ExpandedSeat,
        token: &str,
        session: Option<&str>,
    ) -> Reply {
        let mut args = vec![
            "status".to_owned(),
            "--group".to_owned(),
            self.id.to_string(),
            "--seat".to_owned(),
            seat.name.clone(),
            "--token".to_owned(),
            token.to_owned(),
        ];
        if let Some(session) = session {
            args.push("--session".to_owned());
            args.push(session.to_owned());
        }
        decode(self.host.run(program, &args, QUERY_TIMEOUT))
    }

    fn begin(
        &self,
        seat: &ExpandedSeat,
        token: &str,
        expected_generation: u64,
        replace: bool,
        supersedes: Option<&str>,
        authority: Authority<'_>,
    ) -> Result<ExpandedSeat, Error> {
        self.write_admitted(authority, |tx| {
            let state = tx.seats().get(&seat.name)?;
            if state.as_ref().is_some_and(|seat| seat.retired_at.is_some()) {
                return Err(seat_retired(self.id, &seat.name));
            }
            if let Authority::Replace { generation, .. } = authority {
                let current = state.map_or(0, |state| state.generation);
                if current != generation {
                    return Err(stale_generation(&seat.name, generation, current));
                }
            }
            let current_seat =
                effective_seat(self.id, tx.plan()?, &tx.roster().seats()?, &seat.name)?;
            if current_seat.provider != seat.provider {
                return Err(Failure::Refused(
                    "invalid_seat_assignment",
                    format!(
                        "seat {} in group {} changed provider from `{}` to `{}` before launch; \
                         rerun `formation group start {} --seat {}`",
                        seat.name,
                        self.id,
                        provider_name(seat),
                        provider_name(&current_seat),
                        self.id,
                        seat.name
                    ),
                )
                .into());
            }
            tx.begin_start(&BeginSeatStart {
                seat: &seat.name,
                token,
                expected_generation,
                replace,
                supersedes,
                at: self.now(),
            })?;
            Ok(current_seat)
        })
    }

    fn read(
        &self,
        seat: &ExpandedSeat,
    ) -> Result<(Option<SeatStart>, Option<GroupSeatState>), Error> {
        let snapshot = self.store.read()?;
        let group = snapshot.group(self.id)?;
        let start = group
            .seat_starts()?
            .into_iter()
            .find(|start| start.seat == seat.name);
        Ok((start, group.seats().get(&seat.name)?))
    }

    fn title(&self, seat: &ExpandedSeat) -> Result<String, Error> {
        let snapshot = self.store.read()?;
        let group = snapshot.group(self.id)?;
        seat::live_title(&group, &seat.name)
    }

    fn program(&self, seat: &ExpandedSeat) -> Option<PathBuf> {
        let provider = seat.provider.as_deref()?;
        composition::find_program(self.ctx.env, &format!("{HOST_PROGRAM_PREFIX}{provider}"))
    }

    fn token(&self, seat: &ExpandedSeat) -> String {
        let now = (self.ctx.clock)();
        format!(
            "{}-{}-{}",
            seat.name,
            now.unix_timestamp_nanos(),
            std::process::id()
        )
    }

    fn now(&self) -> i64 {
        (self.ctx.clock)().unix_timestamp()
    }

    fn report(
        &self,
        seat: &ExpandedSeat,
        outcome: PickupOutcome,
        start: Option<&SeatStart>,
        state: Option<&GroupSeatState>,
    ) -> SeatPickup {
        let online = start.is_some_and(|start| verified(start, state));
        let verified_start = start.filter(|_| online);
        SeatPickup {
            seat: seat.name.clone(),
            rank: seat.rank.as_str(),
            provider: seat.provider.clone(),
            model: seat.model.clone(),
            effort: seat.effort.clone(),
            outcome,
            start: start.map_or("planned", |start| start.state.as_str()),
            action: if online {
                None
            } else if outcome == PickupOutcome::Joined {
                Some(String::from(
                    "already joined (unverified by a host adapter); no join command needed",
                ))
            } else {
                Some(start.map_or_else(
                    || start_action(self.id, &seat.name, seat.rank, seat.provider.as_deref()),
                    |start| start.action.clone(),
                ))
            },
            reason: start.and_then(|start| start.reason.clone()),
            session_id: verified_start
                .and_then(|start| start.session_id.as_ref())
                .map(|session| session.as_str().to_owned()),
            replaced_session: None,
            host_provider: verified_start.and_then(|start| start.host_provider.clone()),
            host_model: verified_start.and_then(|start| start.host_model.clone()),
            host_effort: verified_start.and_then(|start| start.host_effort.clone()),
            generation: verified_start.and_then(|start| start.generation),
            headless: verified_start.is_some_and(|start| start.headless),
            title: verified_start.and_then(|start| start.title.clone()),
            title_state: verified_start
                .and_then(|start| start.title_state)
                .map(|state| state.as_str()),
        }
    }

    /// Report a seat whose host requests another live run is sending, leaving its start as that
    /// run recorded it.
    fn in_flight(
        &self,
        seat: &ExpandedSeat,
        error: &Error,
        authority: Authority<'_>,
    ) -> Result<SeatPickup, Error> {
        let replacing = matches!(authority, Authority::Replace { .. });
        let (start, state) = self.read_admitted(seat, authority)?;
        let bound = state.as_ref().filter(|state| holds_session(state));
        if !replacing && start.as_ref().is_some_and(|start| verified(start, bound)) {
            return Ok(self.report(seat, PickupOutcome::Online, start.as_ref(), bound));
        }
        let mut report = self.report(seat, PickupOutcome::Uncertain, start.as_ref(), bound);
        report.reason = Some(START_IN_FLIGHT.to_owned());
        let command = format!("formation group start {} --seat {}", self.id, seat.name);
        report.action = Some(if replacing {
            format!(
                "{error}; once it finishes, recheck the occupant generation and retry the handoff with `{command} --replace --generation <n>` using that generation"
            )
        } else {
            format!("{error}; rerun `{command}` once it finishes")
        });
        Ok(report)
    }

    /// Report an uncertain start that cannot be reconciled because its host adapter is absent,
    /// leaving the persisted `starting` state and token untouched.
    fn missing_adapter_uncertain(
        &self,
        seat: &ExpandedSeat,
        start: &SeatStart,
        state: Option<&GroupSeatState>,
        replace_generation: Option<u64>,
    ) -> SeatPickup {
        let mut report = self.report(seat, PickupOutcome::Uncertain, Some(start), state);
        let rerun = match replace_generation {
            Some(generation) => format!(
                "formation group start {} --seat {} --replace --generation \
                 {generation}",
                self.id, seat.name
            ),
            None => format!("formation group start {} --seat {}", self.id, seat.name),
        };
        let remedy = match seat.provider.as_deref() {
            Some(provider) => format!(
                "host adapter `{HOST_PROGRAM_PREFIX}{provider}` was not found on PATH; restore \
                 the adapter and reconcile with `{rerun}`"
            ),
            None => format!(
                "no host provider is configured; restore the adapter and reconcile with `{rerun}`"
            ),
        };
        report.reason = Some(HOST_ADAPTER_MISSING.to_owned());
        report.action = Some(format!(
            "a host start is pending for seat {}; {remedy}",
            seat.name
        ));
        report
    }

    /// Report a failed host request over the current occupant when no adapter can recheck it,
    /// with the handoff that needs none.
    fn failed_without_adapter(
        &self,
        seat: &ExpandedSeat,
        start: &SeatStart,
        occupant: &GroupSeatState,
    ) -> SeatPickup {
        let mut report = self.report(seat, PickupOutcome::Failed, Some(start), Some(occupant));
        let reason = start
            .reason
            .as_deref()
            .map_or_else(String::new, |reason| format!(" ({reason})"));
        let rerun = format!("formation group start {} --seat {}", self.id, seat.name);
        report.action = Some(format!(
            "the last host request for seat {} failed{reason} and host adapter \
             `{HOST_PROGRAM_PREFIX}{}` was not found on PATH; hand the seat off with `{rerun} \
             --replace --generation {}` and run the join command it prints from the replacement \
             session, or restore the adapter and rerun `{rerun}`",
            seat.name,
            provider_name(seat),
            occupant.generation
        ));
        report
    }

    /// Start or reconcile one seat while holding its start lock, so an overlapping run never
    /// launches it a second time.
    fn pick_up(&mut self, seat: &ExpandedSeat) -> Result<SeatPickup, Error> {
        self.check_admission(Authority::Start)?;
        let (store, id) = (self.store, self.id);
        match store.hold_seat_start(id, &seat.name, || self.pick_up_held(seat)) {
            Err(error) if error.code() == START_IN_FLIGHT => {
                self.in_flight(seat, &error, Authority::Start)
            }
            result => result,
        }
    }

    /// Replace the occupant at `generation` while holding the seat's start lock.
    fn replace(&mut self, seat: &ExpandedSeat, generation: u64) -> Result<SeatPickup, Error> {
        let authority = Authority::Replace {
            seat: &seat.name,
            generation,
        };
        self.check_admission(authority)?;
        let (store, id) = (self.store, self.id);
        match store.hold_seat_start(id, &seat.name, || self.replace_held(seat, generation)) {
            Err(error) if error.code() == START_IN_FLIGHT => {
                self.in_flight(seat, &error, authority)
            }
            result => result,
        }
    }

    /// Start or reconcile one seat, retrying only a start that is missing.
    fn pick_up_held(&mut self, seat: &ExpandedSeat) -> Result<SeatPickup, Error> {
        let (refreshed, start, state) = self.read_target(seat, Authority::Start)?;
        let seat = &refreshed;
        let bound = state.as_ref().filter(|state| holds_session(state));
        let Some(start) = start else {
            return Ok(self.report(seat, PickupOutcome::Manual, None, bound));
        };
        if verified(&start, bound) {
            self.refresh_title(seat, &start)?;
            let (start, state) = self.read(seat)?;
            return Ok(self.report(seat, PickupOutcome::Online, start.as_ref(), state.as_ref()));
        }
        let (program, supersedes) = if start.state == SeatStartState::Starting {
            // A start without a token cannot be matched to a host session; never relaunch it.
            let Some(token) = start.token.clone() else {
                return Ok(self.report(seat, PickupOutcome::Uncertain, Some(&start), bound));
            };
            let Some(program) = self.program(seat) else {
                return Ok(self.missing_adapter_uncertain(seat, &start, bound, None));
            };
            match self.status(&program, seat, &token, None) {
                Reply::Session(identity) => {
                    return self.confirm(
                        seat,
                        &program,
                        &token,
                        &identity,
                        PickupOutcome::Reconciled,
                        Authority::Start,
                    );
                }
                // An ambiguous pre-v10 pending start with no session reported by the host stays
                // uncertain instead of downgrading to a plain launch or claiming it was definitely
                // a replacement.
                Reply::NoSession
                    if start.replacing
                        && start.reason.as_deref() == Some(REPLACEMENT_INTENT_UNKNOWN) =>
                {
                    let generation = state
                        .as_ref()
                        .map_or(start.expected_generation.unwrap_or(0), |state| {
                            state.generation
                        });
                    let mut report =
                        self.report(seat, PickupOutcome::Uncertain, Some(&start), bound);
                    report.reason = Some(REPLACEMENT_INTENT_UNKNOWN.to_owned());
                    report.action = Some(format!(
                        "pending start for seat {} predates replacement-intent tracking \
                         (ambiguous legacy state) and the {} host reported no session for it; \
                         the pending request was preserved; rerun `formation \
                         group start {} --seat {} --replace --generation {generation}` to \
                         supersede it with a replacement",
                        seat.name,
                        provider_name(seat),
                        self.id,
                        seat.name,
                    ));
                    return Ok(report);
                }
                // A saved replacement that never started on the host fails closed instead of
                // downgrading to a plain start against an occupied seat.
                Reply::NoSession if start.replacing => {
                    let generation = state
                        .as_ref()
                        .map_or(start.expected_generation.unwrap_or(0), |state| {
                            state.generation
                        });
                    let rejection = Rejection {
                        reason: "replacement_not_started".to_owned(),
                        action: format!(
                            "no replacement session was started for seat {}; rerun `formation \
                             group start {} --seat {} --replace --generation \
                             {generation}` to start one",
                            seat.name, self.id, seat.name
                        ),
                    };
                    return self.fail(seat, &token, &rejection, Authority::Start);
                }
                // This run holds the seat's start lock, so the run that sent the request has
                // ended, and the host started no session for it: this run supersedes it.
                Reply::NoSession => {
                    // Over a bound occupant, a request without replacement intent only checked
                    // the hand-joined session: check it again and start nothing.
                    if let Some(state) = bound
                        && let Some(session) = state.session_id.clone()
                    {
                        return self.reconcile_joined(
                            seat,
                            &program,
                            state,
                            &session,
                            Some(&token),
                        );
                    }
                    (program, Some(token))
                }
                Reply::Refused(..) | Reply::Unsupported | Reply::Renamed | Reply::Unknown(_) => {
                    let (start, state) = self.read_admitted(seat, Authority::Start)?;
                    let bound = state.as_ref().filter(|state| holds_session(state));
                    return Ok(self.report(seat, PickupOutcome::Uncertain, start.as_ref(), bound));
                }
            }
        } else {
            let Some(program) = self.program(seat) else {
                let outcome = match bound {
                    // A failure recorded against this occupant stands until an adapter rechecks
                    // it; one from before the session joined says nothing about the session.
                    Some(occupant)
                        if start.state == SeatStartState::Failed
                            && start.expected_generation == Some(occupant.generation) =>
                    {
                        return Ok(self.failed_without_adapter(seat, &start, occupant));
                    }
                    Some(_) => PickupOutcome::Joined,
                    None => PickupOutcome::Manual,
                };
                return Ok(self.report(seat, outcome, Some(&start), bound));
            };
            if let Some(state) = bound
                && let Some(session) = state.session_id.clone()
            {
                return self.reconcile_joined(seat, &program, state, &session, None);
            }
            (program, None)
        };
        let expected = state.as_ref().map_or(0, |state| state.generation);
        self.launch(
            seat,
            &program,
            expected,
            Launch::Start,
            supersedes.as_deref(),
        )
    }

    /// Replace the occupant at `generation` with a session the host starts.
    fn replace_held(&mut self, seat: &ExpandedSeat, generation: u64) -> Result<SeatPickup, Error> {
        let authority = Authority::Replace {
            seat: &seat.name,
            generation,
        };
        let (refreshed, start, state) = self.read_target(seat, authority)?;
        let seat = &refreshed;
        let current = state.as_ref().map_or(0, |state| state.generation);
        if current != generation {
            return Err(stale_generation(&seat.name, generation, current));
        }
        let mut supersedes = None;
        if let Some(start) = start
            .as_ref()
            .filter(|start| start.state == SeatStartState::Starting)
            && let Some(token) = start.token.clone()
        {
            let Some(program) = self.program(seat) else {
                return Ok(self.missing_adapter_uncertain(
                    seat,
                    start,
                    state.as_ref(),
                    Some(generation),
                ));
            };
            match self.status(&program, seat, &token, None) {
                Reply::Session(identity) => {
                    return self.confirm(
                        seat,
                        &program,
                        &token,
                        &identity,
                        PickupOutcome::Reconciled,
                        authority,
                    );
                }
                Reply::NoSession => supersedes = Some(token),
                Reply::Refused(..) | Reply::Unsupported | Reply::Renamed | Reply::Unknown(_) => {
                    let (start, state) = self.read_admitted(seat, authority)?;
                    return Ok(self.report(
                        seat,
                        PickupOutcome::Uncertain,
                        start.as_ref(),
                        state.as_ref(),
                    ));
                }
            }
        }
        let token = self.token(seat);
        let Some(program) = self.program(seat) else {
            let action = format!(
                "join from the replacement session: {}",
                join_command(self.id, &seat.name)
            );
            let (current_seat, start) = self.write_admitted(authority, |tx| {
                let current = tx
                    .seats()
                    .get(&seat.name)?
                    .map_or(0, |state| state.generation);
                if current != generation {
                    return Err(stale_generation(&seat.name, generation, current));
                }
                let current_seat =
                    effective_seat(self.id, tx.plan()?, &tx.roster().seats()?, &seat.name)?;
                tx.begin_start(&BeginSeatStart {
                    seat: &seat.name,
                    token: &token,
                    expected_generation: generation,
                    replace: true,
                    supersedes: supersedes.as_deref(),
                    at: self.now(),
                })?;
                tx.release_start(&seat.name, &token, &action, self.now())?;
                Ok((current_seat, tx.seat_start(&seat.name)?))
            })?;
            let (_, state) = self.read(&current_seat)?;
            return Ok(self.report(
                &current_seat,
                PickupOutcome::Manual,
                start.as_ref(),
                state.as_ref(),
            ));
        };
        self.launch(
            seat,
            &program,
            generation,
            Launch::Replace,
            supersedes.as_deref(),
        )
    }

    /// Ask the host which session a joined seat holds before trusting it, superseding the
    /// `starting` request of an interrupted check.
    fn reconcile_joined(
        &mut self,
        seat: &ExpandedSeat,
        program: &Path,
        state: &GroupSeatState,
        session: &SessionId,
        supersedes: Option<&str>,
    ) -> Result<SeatPickup, Error> {
        let token = self.token(seat);
        let refreshed = self.begin(
            seat,
            &token,
            state.generation,
            false,
            supersedes,
            Authority::Start,
        )?;
        let seat = &refreshed;
        match self.status(program, seat, &token, Some(session.as_str())) {
            Reply::Session(identity) if identity.session == session.as_str() => self.confirm(
                seat,
                program,
                &token,
                &identity,
                PickupOutcome::Reconciled,
                Authority::Start,
            ),
            Reply::Session(_) | Reply::NoSession => {
                let rejection = Rejection {
                    reason: "unverified_session".to_owned(),
                    action: format!(
                        "the {} host does not recognize session {} on seat {}; start the seat \
                         through the host or replace it with `formation group \
                         start {} --seat {} --replace --generation {}`",
                        provider_name(seat),
                        session.as_str(),
                        seat.name,
                        self.id,
                        seat.name,
                        state.generation
                    ),
                };
                self.fail(seat, &token, &rejection, Authority::Start)
            }
            Reply::Refused(..) | Reply::Unsupported | Reply::Renamed | Reply::Unknown(_) => {
                let action = start_action(self.id, &seat.name, seat.rank, seat.provider.as_deref());
                self.write_admitted(Authority::Start, |tx| {
                    tx.release_start(&seat.name, &token, &action, self.now())
                })?;
                let (start, state) = self.read(seat)?;
                Ok(self.report(seat, PickupOutcome::Joined, start.as_ref(), state.as_ref()))
            }
        }
    }

    /// Persist a fresh host request, superseding the reconciled `starting` request when there is
    /// one, run the host outside the store, then verify its reply.
    fn launch(
        &mut self,
        seat: &ExpandedSeat,
        program: &Path,
        expected_generation: u64,
        launch: Launch,
        supersedes: Option<&str>,
    ) -> Result<SeatPickup, Error> {
        let token = self.token(seat);
        let replace = matches!(launch, Launch::Replace);
        let authority = if replace {
            Authority::Replace {
                seat: &seat.name,
                generation: expected_generation,
            }
        } else {
            Authority::Start
        };
        let refreshed = self.begin(
            seat,
            &token,
            expected_generation,
            replace,
            supersedes,
            authority,
        )?;
        let seat = &refreshed;
        let title = self.title(seat).ok();
        let mut args = vec![
            "start".to_owned(),
            "--group".to_owned(),
            self.id.to_string(),
            "--seat".to_owned(),
            seat.name.clone(),
            "--rank".to_owned(),
            seat.rank.as_str().to_owned(),
            "--provider".to_owned(),
            provider_name(seat).to_owned(),
            "--token".to_owned(),
            token.clone(),
        ];
        for (flag, value) in [
            ("--model", seat.model.as_deref()),
            ("--effort", seat.effort.as_deref()),
            ("--workspace", seat.repo.as_deref()),
            ("--title", title.as_deref()),
        ] {
            if let Some(value) = value {
                args.push(flag.to_owned());
                args.push(value.to_owned());
            }
        }
        if replace {
            args.push("--replaces-generation".to_owned());
            args.push(expected_generation.to_string());
        }
        match decode(self.host.run(program, &args, START_TIMEOUT)) {
            Reply::Session(identity) => self.confirm(
                seat,
                program,
                &token,
                &identity,
                PickupOutcome::Launched,
                authority,
            ),
            Reply::Refused(reason, message) => {
                let rejection = refusal(self.id, seat, &reason, &message);
                self.fail(seat, &token, &rejection, authority)
            }
            Reply::Unsupported => {
                let action = start_action(self.id, &seat.name, seat.rank, seat.provider.as_deref());
                self.write_admitted(authority, |tx| {
                    tx.release_start(&seat.name, &token, &action, self.now())
                })?;
                let (start, state) = self.read(seat)?;
                Ok(self.report(seat, PickupOutcome::Manual, start.as_ref(), state.as_ref()))
            }
            Reply::NoSession | Reply::Renamed | Reply::Unknown(_) => {
                let (start, state) = self.read_admitted(seat, authority)?;
                Ok(self.report(
                    seat,
                    PickupOutcome::Uncertain,
                    start.as_ref(),
                    state.as_ref(),
                ))
            }
        }
    }

    /// Verify a reported identity and bind it, or record why it cannot hold the seat.
    fn confirm(
        &mut self,
        seat: &ExpandedSeat,
        program: &Path,
        token: &str,
        identity: &Identity,
        outcome: PickupOutcome,
        authority: Authority<'_>,
    ) -> Result<SeatPickup, Error> {
        let session = match verify(self.id, seat, identity) {
            Ok(session) => session,
            Err(rejection) => return self.fail(seat, token, &rejection, authority),
        };
        let provider = identity.provider.as_deref().unwrap_or_default();
        let now = self.now();
        let step = self.write_admitted(authority, |tx| {
            let Some(current_start) = tx.seat_start(&seat.name)? else {
                return Ok(ConfirmStep::Stale(format!(
                    "stale seat start for `{}`: the seat has no planned start",
                    seat.name
                )));
            };
            if current_start.state != SeatStartState::Starting
                || current_start.token.as_deref() != Some(token)
            {
                return Ok(ConfirmStep::Stale(format!(
                    "stale seat start for `{}`: a newer host request or confirmation superseded \
                     this one",
                    seat.name
                )));
            }
            let current_plan = staffing::decode_staffed_plan(self.id, tx.plan()?)?;
            let current_roster = tx.roster().seats()?;
            let roster_seat = current_roster.iter().find(|entry| entry.name == seat.name);
            match current_plan
                .expanded
                .seats
                .iter()
                .find(|entry| entry.name == seat.name)
            {
                None => {
                    let rejection = seat_removed(self.id, seat);
                    return fail_or_stale(tx, &seat.name, token, rejection, now);
                }
                Some(plan_seat) => {
                    let current_seat = match overlay_roster(self.id, plan_seat, roster_seat) {
                        Ok(current_seat) => current_seat,
                        Err(error) => {
                            let rejection = assignment_changed(self.id, seat, &error.to_string());
                            return fail_or_stale(tx, &seat.name, token, rejection, now);
                        }
                    };
                    if !staffing::same_launch_assignment(seat, &current_seat) {
                        let fields = assignment_diff(seat, &current_seat).join(", ");
                        let rejection =
                            assignment_changed(self.id, seat, &format!("changed {fields}"));
                        return fail_or_stale(tx, &seat.name, token, rejection, now);
                    }
                }
            }
            if !tx.seat_start_assignment_current(&seat.name)? {
                let rejection =
                    assignment_changed(self.id, seat, "assignment changed during the request");
                return fail_or_stale(tx, &seat.name, token, rejection, now);
            }
            if (matches!(authority, Authority::Replace { .. }) || current_start.replacing)
                && let Some(current) = tx
                    .seats()
                    .get(&seat.name)?
                    .filter(|current| current.session_id.as_ref() == Some(&session))
            {
                if !matches!(authority, Authority::Replace { .. })
                    && current_start.reason.as_deref() == Some(REPLACEMENT_INTENT_UNKNOWN)
                {
                    let generation = current.generation;
                    return Ok(ConfirmStep::Uncertain(Rejection {
                        reason: REPLACEMENT_INTENT_UNKNOWN.to_owned(),
                        action: format!(
                            "pending start for seat {} predates replacement-intent tracking \
                             (ambiguous legacy state) and the {} host reported incumbent session \
                             {}; the pending request and incumbent at generation {generation} \
                             were preserved; run `formation group start {} \
                             --seat {} --replace --generation {generation}` to reconcile it as a \
                             replacement (or clear the ambiguous pending request if rejected as \
                             `replacement_not_distinct`, after which plain `group start` can \
                             reconcile the incumbent)",
                            seat.name,
                            provider_name(seat),
                            session.as_str(),
                            self.id,
                            seat.name,
                        ),
                    }));
                }
                let rejection = Rejection {
                    reason: "replacement_not_distinct".to_owned(),
                    action: format!(
                        "the {} host reported the session already bound to this seat; a \
                         replacement requires a distinct verified successor session",
                        provider_name(seat)
                    ),
                };
                return fail_or_stale(tx, &seat.name, token, rejection, now);
            }
            match tx.confirm_start(&ConfirmSeatStart {
                seat: &seat.name,
                token,
                session: &session,
                provider,
                model: identity.model.as_deref(),
                effort: identity.effort.as_deref(),
                headless: identity.headless,
                at: now,
            }) {
                Ok(bound) => Ok(ConfirmStep::Bound(bound)),
                Err(error) if error.code() == "session_conflict" => {
                    let rejection = Rejection {
                        reason: "session_conflict".to_owned(),
                        action: format!(
                            "the {} host reported session {}, which already holds another \
                             seat; rerun `formation group start {} --seat {}` once \
                             the host reports this seat's own session",
                            provider_name(seat),
                            session.as_str(),
                            self.id,
                            seat.name
                        ),
                    };
                    tx.fail_start(&seat.name, token, &rejection.action, &rejection.reason, now)?;
                    Ok(ConfirmStep::Failed(rejection))
                }
                Err(error) if error.code() == "stale_seat_start" => {
                    Ok(ConfirmStep::Stale(error.to_string()))
                }
                Err(error) => Err(error),
            }
        })?;
        let bound = match step {
            ConfirmStep::Bound(bound) => bound,
            ConfirmStep::Uncertain(rejection) => {
                let (start, state) = self.read(seat)?;
                let mut report = self.report(
                    seat,
                    PickupOutcome::Uncertain,
                    start.as_ref(),
                    state.as_ref(),
                );
                report.reason = Some(rejection.reason);
                report.action = Some(rejection.action);
                return Ok(report);
            }
            ConfirmStep::Failed(rejection) => {
                let (start, state) = self.read(seat)?;
                let mut report =
                    self.report(seat, PickupOutcome::Failed, start.as_ref(), state.as_ref());
                report.reason = Some(rejection.reason);
                report.action = Some(rejection.action);
                return Ok(report);
            }
            ConfirmStep::Stale(message) => {
                let (start, state) = self.read(seat)?;
                let mut report =
                    self.report(seat, PickupOutcome::Failed, start.as_ref(), state.as_ref());
                report.reason = Some("stale_seat_start".to_owned());
                report.action = Some(message);
                return Ok(report);
            }
        };
        let (start, _) = self.read(seat)?;
        if let Some(start) = start.as_ref() {
            self.rename(seat, program, start, None)?;
        }
        let (start, state) = self.read(seat)?;
        let mut report = self.report(seat, outcome, start.as_ref(), state.as_ref());
        report.replaced_session = bound.replaced_session;
        Ok(report)
    }

    /// Mark the request failed with its action, unless a newer request superseded it.
    fn fail(
        &mut self,
        seat: &ExpandedSeat,
        token: &str,
        rejection: &Rejection,
        authority: Authority<'_>,
    ) -> Result<SeatPickup, Error> {
        self.write_admitted(authority, |tx| {
            tx.fail_start(
                &seat.name,
                token,
                &rejection.action,
                &rejection.reason,
                self.now(),
            )
        })?;
        let (start, state) = self.read(seat)?;
        let mut report = self.report(seat, PickupOutcome::Failed, start.as_ref(), state.as_ref());
        report.reason = Some(rejection.reason.clone());
        report.action = Some(rejection.action.clone());
        Ok(report)
    }

    /// Rename the online seat's chat once per title; report an unavailable rename once.
    fn refresh_title(&mut self, seat: &ExpandedSeat, start: &SeatStart) -> Result<(), Error> {
        if start.headless || start.title_state == Some(TitleState::Unavailable) {
            return Ok(());
        }
        match self.program(seat) {
            Some(program) => self.rename(seat, &program, start, Some(Authority::Start)),
            None => {
                let title = self.title(seat)?;
                self.record_rename(
                    seat,
                    start,
                    &title,
                    Reply::Unsupported,
                    Some(Authority::Start),
                )
            }
        }
    }

    fn rename(
        &mut self,
        seat: &ExpandedSeat,
        program: &Path,
        start: &SeatStart,
        authority: Option<Authority<'_>>,
    ) -> Result<(), Error> {
        if start.headless || start.title_state == Some(TitleState::Unavailable) {
            return Ok(());
        }
        let Some(session) = start.session_id.as_ref() else {
            return Ok(());
        };
        let title = self.title(seat)?;
        if start.title_state == Some(TitleState::Renamed) && start.title.as_deref() == Some(&title)
        {
            return Ok(());
        }
        let args = [
            "rename".to_owned(),
            "--group".to_owned(),
            self.id.to_string(),
            "--seat".to_owned(),
            seat.name.clone(),
            "--session".to_owned(),
            session.as_str().to_owned(),
            "--title".to_owned(),
            title.clone(),
        ];
        let reply = decode(self.host.run(program, &args, QUERY_TIMEOUT));
        self.record_rename(seat, start, &title, reply, authority)
    }

    fn record_rename(
        &mut self,
        seat: &ExpandedSeat,
        start: &SeatStart,
        title: &str,
        reply: Reply,
        authority: Option<Authority<'_>>,
    ) -> Result<(), Error> {
        if start.headless || start.title_state == Some(TitleState::Unavailable) {
            return Ok(());
        }
        let Some(generation) = start.generation else {
            return Ok(());
        };
        let (state, detail) = match reply {
            Reply::Renamed => (TitleState::Renamed, String::new()),
            Reply::Unsupported => (TitleState::Unavailable, "cannot rename chats".to_owned()),
            Reply::Refused(_, message) | Reply::Unknown(message) => (
                TitleState::Unavailable,
                format!("could not rename the chat: {message}"),
            ),
            Reply::Session(_) | Reply::NoSession => (
                TitleState::Unavailable,
                "answered a rename without confirming it".to_owned(),
            ),
        };
        // Only an acknowledgement refers to the title sent before the host call.
        let current;
        let title = if state == TitleState::Unavailable {
            current = self.title(seat)?;
            current.as_str()
        } else {
            title
        };
        let first_notice = match authority {
            Some(authority) => self.write_admitted(authority, |tx| {
                tx.record_title(&seat.name, generation, title, state, self.now())
            })?,
            None => self.store.write_group(self.id, |tx| {
                tx.record_title(&seat.name, generation, title, state, self.now())
            })?,
        };
        if first_notice {
            self.notices.push(format!(
                "the {} host {detail}; set the chat title of seat {} by hand to {title:?}",
                start
                    .host_provider
                    .as_deref()
                    .unwrap_or(provider_name(seat)),
                seat.name
            ));
        }
        Ok(())
    }
}

/// Why a host is asked to start a session.
#[derive(Clone, Copy)]
enum Launch {
    /// Start a missing session.
    Start,
    /// Replace the current occupant through an authenticated handoff.
    Replace,
}

/// A failed verification: the stored reason code and the operator action.
struct Rejection {
    reason: String,
    action: String,
}

/// Outcome of the transactional confirmation check.
enum ConfirmStep {
    Bound(SeatBindResult),
    Uncertain(Rejection),
    Failed(Rejection),
    Stale(String),
}

fn fail_or_stale(
    tx: &GroupTx<'_>,
    seat: &str,
    token: &str,
    rejection: Rejection,
    at: i64,
) -> Result<ConfirmStep, Error> {
    if tx.fail_start(seat, token, &rejection.action, &rejection.reason, at)? {
        Ok(ConfirmStep::Failed(rejection))
    } else {
        Ok(ConfirmStep::Stale(format!(
            "stale seat start for `{seat}`: a newer host request or confirmation superseded this \
             one"
        )))
    }
}

fn assignment_diff(expected: &ExpandedSeat, current: &ExpandedSeat) -> Vec<&'static str> {
    let mut changed = Vec::new();
    if expected.rank != current.rank {
        changed.push("rank");
    }
    if expected.provider != current.provider {
        changed.push("provider");
    }
    if expected.model != current.model {
        changed.push("model");
    }
    if expected.effort != current.effort {
        changed.push("effort");
    }
    if expected.repo != current.repo {
        changed.push("repo");
    }
    changed
}

fn assignment_changed(id: &GroupId, seat: &ExpandedSeat, detail: &str) -> Rejection {
    Rejection {
        reason: "assignment_changed".to_owned(),
        action: format!(
            "seat {}'s launch assignment changed while the host request was in flight ({detail}); \
             the host reply was not bound; rerun `formation group start {id} \
             --seat {}`",
            seat.name, seat.name
        ),
    }
}

fn seat_removed(id: &GroupId, seat: &ExpandedSeat) -> Rejection {
    Rejection {
        reason: "assignment_changed".to_owned(),
        action: format!(
            "seat {} was removed from group {id} while the host request was in flight; the host \
             reply was not bound",
            seat.name
        ),
    }
}

/// Start, reconcile or replace the selected seats of a staffed group.
pub(super) fn start(ctx: &Ctx<'_>, request: StartRequest) -> Result<StartReport, Error> {
    let id = staffing::group_id(&request.group)?;
    if request.replace.is_some() && request.seats.len() != 1 {
        return Err(Failure::Usage(
            "replace_requires_seat",
            "--replace takes exactly one --seat".to_owned(),
        )
        .into());
    }
    let store = staffing::existing_group(ctx.env, &id)?;
    let session = composition::known_session(ctx.env)?;
    let (checked, colonel, targets) = {
        let snapshot = store.read()?;
        let group = snapshot.group(&id)?;
        if matches!(group.record().lifecycle, GroupLifecycle::Closed(_)) {
            check_assignable(group.record(), AssignableKind::Staffing)?;
        }
        let checked = staffing::staffed_plan(&group)?;
        let roster_seats: BTreeMap<String, RosterSeat> = group
            .roster()
            .seats()?
            .into_iter()
            .map(|seat| (seat.name.clone(), seat))
            .collect();
        let colonel = checked.colonel().to_owned();
        let retired: Vec<String> = group
            .seats()
            .list()?
            .into_iter()
            .filter(|seat| seat.retired_at.is_some())
            .map(|seat| seat.name)
            .collect();
        let mut targets = select(&checked, &request.seats)?;
        let authority = match request.replace {
            Some(generation) => Authority::Replace {
                seat: &targets[0].name,
                generation,
            },
            None => Authority::Start,
        };
        admit(
            session.as_ref(),
            |session| snapshot.session_route(session),
            group.record(),
            &colonel,
            authority,
        )?;
        if !request.seats.is_empty()
            && let Some(seat) = targets.iter().find(|seat| retired.contains(&seat.name))
        {
            return Err(seat_retired(&id, &seat.name));
        }
        if request.replace.is_none() {
            targets.retain(|seat| !retired.contains(&seat.name));
        }
        for target in &mut targets {
            *target = overlay_roster(&id, target, roster_seats.get(&target.name))?;
        }
        (checked, colonel, targets)
    };
    let mut run = Run {
        ctx,
        store: &store,
        id: &id,
        session: session.as_ref(),
        colonel: &colonel,
        host: request.host.as_ref(),
        notices: Vec::new(),
    };
    let mut seats = Vec::with_capacity(targets.len());
    for seat in &targets {
        let pickup = match request.replace {
            Some(generation) => run.replace(seat, generation)?,
            None => match run.pick_up(seat) {
                Err(error) if request.seats.is_empty() && error.code() == SEAT_RETIRED => {
                    run.notices.push(format!(
                        "seat {} retired during this run and was skipped",
                        seat.name
                    ));
                    continue;
                }
                result => result?,
            },
        };
        seats.push(pickup);
    }
    let count = |wanted: fn(PickupOutcome) -> bool| {
        seats.iter().filter(|seat| wanted(seat.outcome)).count()
    };
    Ok(StartReport {
        group: id.to_string(),
        agent_seats: checked.expanded.seats.len(),
        online: count(PickupOutcome::is_online),
        pending_manual: count(|outcome| {
            matches!(outcome, PickupOutcome::Manual | PickupOutcome::Joined)
        }),
        failed: count(|outcome| outcome == PickupOutcome::Failed),
        uncertain: count(|outcome| outcome == PickupOutcome::Uncertain),
        seats,
        notices: run.notices,
        grants_authority: false,
        grants_routes: false,
    })
}

/// The plan's seats to handle, in hierarchy order; an unknown seat is refused before any write.
fn select(checked: &Checked, wanted: &[String]) -> Result<Vec<ExpandedSeat>, Error> {
    let seats: BTreeMap<&str, &ExpandedSeat> = checked
        .expanded
        .seats
        .iter()
        .map(|seat| (seat.name.as_str(), seat))
        .collect();
    if let Some(unknown) = wanted
        .iter()
        .find(|name| !seats.contains_key(name.as_str()))
    {
        return Err(Failure::Refused(
            "unknown_seat",
            format!("seat {unknown} is not a planned seat of this group"),
        )
        .into());
    }
    Ok(checked
        .expanded
        .seats
        .iter()
        .filter(|seat| wanted.is_empty() || wanted.contains(&seat.name))
        .cloned()
        .collect())
}

/// Resolve a planned seat's current effective assignment from the latest stored plan and roster.
fn effective_seat(
    id: &GroupId,
    stored_plan: Option<GroupPlanRecord>,
    roster_seats: &[RosterSeat],
    name: &str,
) -> Result<ExpandedSeat, Error> {
    let current_plan = staffing::decode_staffed_plan(id, stored_plan)?;
    let plan_seat = current_plan
        .expanded
        .seats
        .iter()
        .find(|entry| entry.name == name)
        .ok_or_else(|| {
            Failure::Refused(
                "unknown_seat",
                format!("seat {name} is not a planned seat of this group"),
            )
        })?;
    let roster_seat = roster_seats.iter().find(|entry| entry.name == name);
    overlay_roster(id, plan_seat, roster_seat)
}

/// Overlay the seat's effective roster assignment (`model`, `effort` and primary `workspace`)
/// onto its planned entry, refusing unusable roster state before any host runs.
fn overlay_roster(
    id: &GroupId,
    planned: &ExpandedSeat,
    roster: Option<&RosterSeat>,
) -> Result<ExpandedSeat, Error> {
    let Some(row) = roster else {
        return Err(Failure::Refused(
            "invalid_seat_assignment",
            format!(
                "seat {} in group {id} is missing from the roster; inspect it with \
                 `formation roster show {} --group {id}`",
                planned.name, planned.name
            ),
        )
        .into());
    };
    if Rank::from_wire(&row.role) != Some(planned.rank) {
        return Err(Failure::Refused(
            "invalid_seat_assignment",
            format!(
                "seat {} in group {id} has roster rank `{}` but plan rank `{}`; align the \
                 seat assignment before running `group start`",
                planned.name,
                row.role,
                planned.rank.as_str()
            ),
        )
        .into());
    }
    if let Some(model) = row.model.as_deref() {
        validate_assignment_text(&planned.name, "model", model, id)?;
    }
    if let Some(effort) = row.effort.as_deref() {
        validate_assignment_text(&planned.name, "effort", effort, id)?;
    }
    let repo = row.assigned_workspaces().into_iter().next();
    if let Some(workspace) = repo.as_deref()
        && (workspace.is_empty()
            || workspace.chars().any(char::is_control)
            || workspace.chars().any(char::is_whitespace))
    {
        return Err(Failure::Refused(
            "invalid_seat_assignment",
            format!(
                "seat {} in group {id} has invalid roster workspace {workspace:?}; update it \
                 with `formation roster update {} --group {id} --workspace <name>`",
                planned.name, planned.name
            ),
        )
        .into());
    }
    let mut effective = planned.clone();
    effective.model = row.model.clone();
    effective.effort = row.effort.clone();
    effective.repo = repo;
    Ok(effective)
}

fn validate_assignment_text(
    seat: &str,
    field: &str,
    value: &str,
    id: &GroupId,
) -> Result<(), Error> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(Failure::Refused(
            "invalid_seat_assignment",
            format!(
                "seat {seat} in group {id} has invalid roster {field} {value:?}; update it with \
                 `formation roster update {seat} --group {id} --{field} <value>` \
                 or clear it with `--clear-{field}`"
            ),
        )
        .into());
    }
    Ok(())
}

/// Revalidate active group lifecycle and caller authority against the current store view.
fn admit(
    session: Option<&SessionId>,
    route: impl FnOnce(&SessionId) -> Result<Option<GroupSeatState>, Error>,
    record: &GroupRecord,
    colonel: &str,
    authority: Authority<'_>,
) -> Result<(), Error> {
    if matches!(record.lifecycle, GroupLifecycle::Closed(_)) {
        return check_assignable(record, AssignableKind::Staffing);
    }
    match authority {
        Authority::Start => {
            staffing::authorize(session, route, &record.id, colonel)?;
        }
        Authority::Replace { seat, generation } => {
            authorize_handoff(session, route, &record.id, colonel, seat, generation)?;
        }
    }
    check_assignable(record, AssignableKind::Staffing)
}

/// A replacement is handed off by the seat's own verified session, the colonel or the general,
/// against the occupant generation the caller observed.
fn authorize_handoff(
    session: Option<&SessionId>,
    route: impl FnOnce(&SessionId) -> Result<Option<GroupSeatState>, Error>,
    id: &GroupId,
    colonel: &str,
    seat: &str,
    generation: u64,
) -> Result<(), Error> {
    if let Some(caller) = session {
        let bound = route(caller)?.ok_or_else(|| {
            Failure::Refused(
                "unauthorized_session",
                "session is not bound to an active seat".to_owned(),
            )
        })?;
        let own_seat = bound.group_id == *id && bound.name == seat;
        let is_colonel = bound.group_id == *id && !colonel.is_empty() && bound.name == colonel;
        if !own_seat && !is_colonel {
            return Err(Failure::Refused(
                "handoff_unauthorized",
                format!(
                    "this session holds seat {} in group {}; only seat {seat}'s own session, \
                     the colonel or the general hands it off",
                    bound.name, bound.group_id
                ),
            )
            .into());
        }
        if own_seat && bound.generation != generation {
            return Err(stale_generation(seat, generation, bound.generation));
        }
    }
    Ok(())
}

fn seat_retired(id: &GroupId, seat: &str) -> Error {
    Failure::Refused(
        SEAT_RETIRED,
        format!("seat `{seat}` is retired in group `{id}`"),
    )
    .into()
}

fn stale_generation(seat: &str, expected: u64, actual: u64) -> Error {
    Failure::Refused(
        "stale_seat_generation",
        format!(
            "stale seat generation for {seat}: expected {expected}, current is {actual}; read the \
             roster again and retry"
        ),
    )
    .into()
}

/// Check a reported identity against the planned seat; no model or provider is substituted.
fn verify(id: &GroupId, seat: &ExpandedSeat, identity: &Identity) -> Result<SessionId, Rejection> {
    let retry = format!("rerun `formation group start {id} --seat {}`", seat.name);
    let session = SessionId::try_new(identity.session.clone()).map_err(|_| Rejection {
        reason: "unverified_session".to_owned(),
        action: format!(
            "the {} host reported an invalid session ID for seat {}; {retry} once it reports \
             the session it started",
            provider_name(seat),
            seat.name
        ),
    })?;
    let planned = provider_name(seat);
    if identity.provider.as_deref() != Some(planned) {
        let article = indefinite_article(planned);
        return Err(Rejection {
            reason: "provider_mismatch".to_owned(),
            action: format!(
                "seat {} needs {article} {planned} session but the host reported {}; Formation \
                 never substitutes a provider; {retry} on {article} {planned} host",
                seat.name,
                identity.provider.as_deref().unwrap_or("no provider")
            ),
        });
    }
    for (field, wanted, actual) in [
        ("model", seat.model.as_deref(), identity.model.as_deref()),
        ("effort", seat.effort.as_deref(), identity.effort.as_deref()),
    ] {
        if let Some(wanted) = wanted
            && actual != Some(wanted)
        {
            return Err(Rejection {
                reason: format!("{field}_mismatch"),
                action: format!(
                    "seat {} needs {field} {wanted} but the host reported {}; Formation never \
                     substitutes a {field}; make {wanted} available and {retry}, or change the \
                     seat with `formation roster update {} --group {id} --{field} \
                     <value>` (or `--clear-{field}`) first",
                    seat.name,
                    actual.unwrap_or("none"),
                    seat.name
                ),
            });
        }
    }
    Ok(session)
}

/// A host refusal as a stored reason and the action that completes the start.
fn refusal(id: &GroupId, seat: &ExpandedSeat, reason: &str, message: &str) -> Rejection {
    let detail = if message.is_empty() {
        String::new()
    } else {
        format!(" ({message})")
    };
    let wanted = match (seat.model.as_deref(), seat.effort.as_deref()) {
        (Some(model), Some(effort)) => format!(" {model} at {effort} effort"),
        (Some(model), None) => format!(" {model}"),
        (None, _) => String::new(),
    };
    Rejection {
        reason: reason.to_owned(),
        action: format!(
            "the {} host refused seat {}{wanted}: {reason}{detail}; Formation never substitutes \
             a model; resolve it and rerun `formation group start {id} --seat {}`, \
             or first change the seat's model or effort with `formation roster \
             update {} --group {id}`",
            provider_name(seat),
            seat.name,
            seat.name,
            seat.name
        ),
    }
}

fn decode(output: HostOutput) -> Reply {
    let stdout = match output {
        HostOutput::Success(stdout) => stdout,
        HostOutput::Failed(message) => return Reply::Unknown(message),
    };
    // A missing `session_id` is not the explicit `null` negative: only a reply that
    // carries the field may prove no session started.
    let session_present = match serde_json::from_slice::<serde_json::Value>(&stdout) {
        Ok(value) => value
            .as_object()
            .is_some_and(|object| object.contains_key("session_id")),
        Err(_) => false,
    };
    let wire: WireReply = match serde_json::from_slice(&stdout) {
        Ok(wire) => wire,
        Err(error) => return Reply::Unknown(format!("unreadable host reply: {error}")),
    };
    if let Some(reason) = wire.refused {
        return Reply::Refused(reason_code(&reason), wire.message.unwrap_or_default());
    }
    if wire.unsupported {
        return Reply::Unsupported;
    }
    if wire.renamed {
        return Reply::Renamed;
    }
    match wire.session_id {
        Some(session) => Reply::Session(Identity {
            session,
            provider: wire.provider.filter(|value| !value.is_empty()),
            model: wire.model.filter(|value| !value.is_empty()),
            effort: wire.effort.filter(|value| !value.is_empty()),
            headless: wire.headless,
        }),
        None if session_present => Reply::NoSession,
        None => Reply::Unknown("unrecognized host reply".to_owned()),
    }
}

/// A host reason reduced to a short stored code.
fn reason_code(raw: &str) -> String {
    let valid = !raw.is_empty()
        && raw.len() <= MAX_REASON_LEN
        && raw
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
    if valid {
        raw.to_owned()
    } else {
        "host_refused".to_owned()
    }
}

/// Whether the start is online and its verified session still holds the seat.
fn verified(start: &SeatStart, state: Option<&GroupSeatState>) -> bool {
    start.state == SeatStartState::Online && start_holds_seat(start, state)
}

fn provider_name(seat: &ExpandedSeat) -> &str {
    seat.provider.as_deref().unwrap_or("agent")
}
